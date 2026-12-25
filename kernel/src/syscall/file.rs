//! File system calls with NT semantics: NtCreateFile, NtReadFile,
//! NtWriteFile, NtQueryInformationFile, NtSetInformationFile,
//! NtQueryDirectoryFile and NtFlushBuffersFile.
//!
//! Paths are NT paths: `\??\C:\dir\file` (also `\DosDevices\` and
//! `\GLOBAL??\`), or relative to the directory handle in
//! OBJECT_ATTRIBUTES.RootDirectory. Names are separated by `\` only; empty
//! names, `.` and `..` are invalid, as on NTFS. Reads and writes report
//! their end through `io::Completion` (status block, event, APC, completion
//! port). Disk I/O is done in the call itself; on a file opened for
//! asynchronous I/O the call still returns STATUS_PENDING, as Windows does
//! for disk files, and the completion is already reported by then.

use super::{SysResult, arg, object};
use crate::fs::{self, Access, Disposition, Opened, Scan};
use crate::mm::uaccess::{self, read, write};
use crate::mm::{PAGE_SIZE, pmm};
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::event::Event;
use crate::io::Completion;
use crate::proc::handle::Object;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;
use opos_storage::Error;

// Access rights.
const FILE_READ_DATA: u32 = 0x0001;
const FILE_WRITE_DATA: u32 = 0x0002;
const FILE_APPEND_DATA: u32 = 0x0004;
const FILE_READ_ATTRIBUTES: u32 = 0x0080;
const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
const DELETE: u32 = 0x0001_0000;
const SYNCHRONIZE: u32 = 0x0010_0000;
const GENERIC_ALL: u32 = 0x1000_0000;
const GENERIC_EXECUTE: u32 = 0x2000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const GENERIC_READ: u32 = 0x8000_0000;
const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
const FILE_ALL_ACCESS: u32 = 0x001F_01FF;

// Create options.
const FILE_DIRECTORY_FILE: u32 = 0x0000_0001;
const FILE_NON_DIRECTORY_FILE: u32 = 0x0000_0040;
const FILE_DELETE_ON_CLOSE: u32 = 0x0000_1000;
const FILE_SYNCHRONOUS_IO_ALERT: u32 = 0x0000_0010;
const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x0000_0020;
/// Create options FileModeInformation reports.
const MODE_OPTIONS: u32 = 0x0000_103E;

const FILE_ATTRIBUTE_READONLY: u32 = 0x01;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x20;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

/// Bytes moved per copy between user memory and a file.
const CHUNK: usize = 64 * 1024;
/// Most bytes of directory entries returned by one query.
const DIR_BUF_MAX: usize = 64 * 1024;
/// Longest path accepted (in UTF-16 units).
const MAX_PATH_UNITS: usize = 32_767;
/// Longest directory-query pattern accepted (in characters).
const MAX_PATTERN: usize = 1024;

/// Maps storage errors to the NTSTATUS Windows uses for the same case.
pub fn status_of(e: Error) -> NtStatus {
    match e {
        Error::NotFound => OBJECT_NAME_NOT_FOUND,
        Error::PathNotFound => OBJECT_PATH_NOT_FOUND,
        Error::AlreadyExists => OBJECT_NAME_COLLISION,
        Error::NotADirectory => NOT_A_DIRECTORY,
        Error::IsADirectory => FILE_IS_A_DIRECTORY,
        Error::DirectoryNotEmpty => DIRECTORY_NOT_EMPTY,
        Error::NoSpace => DISK_FULL,
        Error::NameTooLong => NAME_TOO_LONG,
        Error::InvalidName => OBJECT_NAME_INVALID,
        Error::TooLarge => DISK_FULL,
        Error::InvalidArgument => INVALID_PARAMETER,
        Error::Unsupported => NOT_SUPPORTED,
        Error::Io => IO_DEVICE_ERROR,
        Error::Corrupt(_) => FILE_CORRUPT_ERROR,
        Error::AccessDenied => ACCESS_DENIED,
        Error::SharingViolation => SHARING_VIOLATION,
        Error::DeletePending => DELETE_PENDING,
        Error::CannotDelete => CANNOT_DELETE,
        Error::NoMemory => INSUFFICIENT_RESOURCES,
        Error::ReadOnly => MEDIA_WRITE_PROTECTED,
        Error::Mapped => USER_MAPPED_FILE,
    }
}

/// Expands generic rights into file rights.
fn map_access(a: u32) -> u32 {
    let mut m = a & !(GENERIC_ALL | GENERIC_EXECUTE | GENERIC_WRITE | GENERIC_READ | MAXIMUM_ALLOWED);
    if a & (GENERIC_ALL | MAXIMUM_ALLOWED) != 0 {
        m |= FILE_ALL_ACCESS;
    }
    if a & GENERIC_READ != 0 {
        m |= FILE_READ_DATA | FILE_READ_ATTRIBUTES | 0x8 | SYNCHRONIZE;
    }
    if a & GENERIC_WRITE != 0 {
        m |= FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_ATTRIBUTES | 0x10 | SYNCHRONIZE;
    }
    if a & GENERIC_EXECUTE != 0 {
        m |= FILE_READ_ATTRIBUTES | 0x20 | SYNCHRONIZE;
    }
    m
}

/// Reads a UNICODE_STRING from user memory.
pub(super) fn read_unicode(us: u64) -> Result<String, NtStatus> {
    let len = usize::from(read::<u16>(us)?);
    let buf = read::<u64>(us + 8)?;
    if len % 2 != 0 || len / 2 > MAX_PATH_UNITS {
        return Err(OBJECT_NAME_INVALID);
    }
    read_utf16(buf, len / 2)
}

/// Kernel memory for a request: allocated fallibly, and refused when it
/// would eat into the kernel's reserve (checked after allocating, so that
/// callers racing each other cannot all pass the check first).
pub(super) fn buffer(len: usize) -> Result<Vec<u8>, NtStatus> {
    let mut v = Vec::new();
    v.try_reserve_exact(len).map_err(|_| INSUFFICIENT_RESOURCES)?;
    if !pmm::user_headroom(len.div_ceil(PAGE_SIZE as usize) + 1) {
        return Err(INSUFFICIENT_RESOURCES);
    }
    v.resize(len, 0);
    Ok(v)
}

fn read_utf16(ptr: u64, units: usize) -> Result<String, NtStatus> {
    let mut raw = buffer(units * 2)?;
    uaccess::copy_from_user(&mut raw, ptr)?;
    let mut out = String::new();
    out.try_reserve_exact(units * 3).map_err(|_| INSUFFICIENT_RESOURCES)?;
    for c in char::decode_utf16(raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]))) {
        out.push(c.map_err(|_| OBJECT_NAME_INVALID)?);
    }
    Ok(out)
}

/// A directory-query pattern from a UNICODE_STRING, refused before it is
/// decoded when it cannot be MAX_PATTERN characters or fewer.
fn read_pattern(us: u64) -> Result<Vec<char>, NtStatus> {
    let len = usize::from(read::<u16>(us)?);
    if len % 2 != 0 || len / 2 > 2 * MAX_PATTERN {
        return Err(OBJECT_NAME_INVALID);
    }
    let raw = read_utf16(read::<u64>(us + 8)?, len / 2)?;
    prepare_pattern(if raw.is_empty() { "*" } else { &raw })
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// A single name: not empty, not `.` or `..`, at most 255 units, and none
/// of the characters Windows does not allow.
fn check_component(c: &str) -> Result<(), NtStatus> {
    if c.is_empty() || c == "." || c == ".." || c.encode_utf16().count() > 255 {
        return Err(OBJECT_NAME_INVALID);
    }
    if c.chars().any(|ch| (ch as u32) < 0x20 || "<>:\"|?*/\\".contains(ch)) {
        return Err(OBJECT_NAME_INVALID);
    }
    Ok(())
}

/// Joins `base` and the `\`-separated names in `rest` (checking each) into
/// a volume-relative path of at most MAX_PATH_UNITS units. Also says
/// whether `rest` ended in `\`: then the target must be a directory.
fn join_checked(base: &str, rest: &str) -> Result<(String, bool), NtStatus> {
    let (rest, trailing) = match rest.strip_suffix('\\') {
        Some("") => return Err(OBJECT_NAME_INVALID), // an empty name
        Some(r) => (r, true),
        None => (rest, false),
    };
    if !rest.is_empty() {
        for c in rest.split('\\') {
            check_component(c)?;
        }
    }
    let units = base.encode_utf16().count() + 1 + rest.encode_utf16().count();
    if units > MAX_PATH_UNITS {
        return Err(OBJECT_NAME_INVALID);
    }
    let mut out = String::new();
    out.try_reserve_exact(base.len() + 1 + rest.len()).map_err(|_| INSUFFICIENT_RESOURCES)?;
    out.push_str(base);
    if !rest.is_empty() {
        if !out.is_empty() {
            out.push('\\');
        }
        out.push_str(rest);
    }
    Ok((out, trailing))
}

/// What an NT name refers to: a path on a volume, from its root or from an
/// open file (OBJECT_ATTRIBUTES.RootDirectory), and whether it ended in `\`
/// (a directory).
struct Target {
    vol: Arc<fs::Volume>,
    root: Option<Arc<fs::File>>,
    rel: String,
    trailing: bool,
}

impl Target {
    /// The path from the volume's root (for calls that work by path).
    fn full_path(&self) -> Result<String, NtStatus> {
        let Some(r) = &self.root else { return Ok(self.rel.clone()) };
        let base = r.path();
        if base.encode_utf16().count() + 1 + self.rel.encode_utf16().count() > MAX_PATH_UNITS {
            return Err(OBJECT_NAME_INVALID);
        }
        let mut out = String::new();
        out.try_reserve_exact(base.len() + 1 + self.rel.len()).map_err(|_| INSUFFICIENT_RESOURCES)?;
        out.push_str(&base);
        if !out.is_empty() && !self.rel.is_empty() {
            out.push('\\');
        }
        out.push_str(&self.rel);
        Ok(out)
    }
}

/// Opens what `t` names ([`fs::open_with`]): on `C:`, the system's own files
/// come first ([`fs::system`]), as they do for the loader.
fn open(t: &Target, disp: Disposition, want_dir: Option<bool>, create_dir: bool, how: Access, attributes: u32) -> opos_storage::Result<(Arc<fs::File>, Opened)> {
    if t.vol.letter == Some('C') && !t.rel.is_empty() {
        let path = t.full_path().map_err(|_| Error::InvalidName)?;
        if fs::system::holds(&path) {
            return fs::open_with(&fs::system::volume(), None, &path, disp, want_dir, create_dir, how, attributes);
        }
    }
    fs::open_with(&t.vol, t.root.as_deref(), &t.rel, disp, want_dir, create_dir, how, attributes)
}

/// The volume that `rest` starts with, as `C:` or `Volume{GUID}`, and what is
/// behind its name: nothing, or a path from a `\`.
fn volume_of(rest: &str) -> Result<(Arc<fs::Volume>, &str), NtStatus> {
    const VOLUME: &str = "Volume{";
    let by_guid = rest.get(..VOLUME.len()).is_some_and(|s| s.eq_ignore_ascii_case(VOLUME));
    let length = if by_guid { VOLUME.len() + 36 + 1 } else { 2 };
    let (name, after) = rest.split_at_checked(length).ok_or(OBJECT_PATH_SYNTAX_BAD)?;
    if !after.is_empty() && !after.starts_with('\\') {
        return Err(OBJECT_PATH_SYNTAX_BAD);
    }
    let volume = if by_guid {
        name[VOLUME.len()..].strip_suffix('}').and_then(fs::volume_by_guid)
    } else {
        match name.as_bytes() {
            [letter, b':'] if letter.is_ascii_alphabetic() => fs::volume(*letter as char),
            _ => return Err(OBJECT_PATH_SYNTAX_BAD),
        }
    };
    Ok((volume.ok_or(OBJECT_PATH_NOT_FOUND)?, after))
}

/// Resolves an NT path, or one relative to handle `root`. An empty name
/// relative to a handle names that handle's own file, as ReOpenFile uses
/// it.
fn resolve(p: &Arc<Process>, root: u64, name: &str) -> Result<Target, NtStatus> {
    if root != 0 {
        let Object::File(dir) = object(p, root)? else { return Err(OBJECT_TYPE_MISMATCH) };
        if name.is_empty() {
            return Ok(Target { vol: dir.volume.clone(), root: Some(dir), rel: String::new(), trailing: false });
        }
        if !dir.dir {
            return Err(INVALID_PARAMETER);
        }
        if name.starts_with('\\') {
            return Err(OBJECT_PATH_SYNTAX_BAD);
        }
        let (rel, trailing) = join_checked("", name)?;
        return Ok(Target { vol: dir.volume.clone(), root: Some(dir), rel, trailing });
    }
    let rest = ["\\??\\", "\\DosDevices\\", "\\GLOBAL??\\"]
        .iter()
        .find_map(|pre| name.get(..pre.len()).filter(|h| h.eq_ignore_ascii_case(pre)).map(|_| &name[pre.len()..]))
        .ok_or(OBJECT_PATH_SYNTAX_BAD)?;
    let (vol, after) = volume_of(rest)?;
    // Exactly one `\` after the volume is the root; any other is checked.
    let (rel, trailing) = join_checked("", after.strip_prefix('\\').unwrap_or(after))?;
    Ok(Target { vol, root: None, rel, trailing })
}

/// Checks that an IO_STATUS_BLOCK can be written, before anything is done
/// (as ProbeForWrite does), so a call never succeeds with its result lost.
pub(super) fn probe_iosb(iosb: u64) -> Result<(), NtStatus> {
    let (s, i) = (read::<u64>(iosb)?, read::<u64>(iosb + 8)?);
    write(iosb, s)?;
    write(iosb + 8, i)
}

/// Checks that `len` bytes at `buf` can be written, without changing them
/// (as ProbeForWrite does: one byte per page is read and written back).
pub(super) fn probe_write(buf: u64, len: usize) -> Result<(), NtStatus> {
    if len == 0 {
        return Ok(());
    }
    if !uaccess::range_ok(buf, len as u64) {
        return Err(ACCESS_VIOLATION);
    }
    let end = buf + len as u64;
    let mut at = buf;
    while at < end {
        let b = read::<u8>(at)?;
        write::<u8>(at, b)?;
        at = (at & !(PAGE_SIZE - 1)) + PAGE_SIZE;
    }
    Ok(())
}

pub(super) fn io_status(iosb: u64, status: NtStatus, info: u64) -> Result<(), NtStatus> {
    write::<u64>(iosb, u64::from(status as u32))?;
    write::<u64>(iosb + 8, info)
}

/// The device a name stands for: the caller's console (`CONIN$`,
/// `CONOUT$`, and `CON`, which is the input side when opened only for
/// reading), the console devices (see `wincon::open`), the audio devices,
/// the controllers' table, the GPU device, or the null device (`NUL`,
/// opened for synchronous I/O if `synchronous`).
fn device(p: &Arc<Process>, name: &str, access: u32, synchronous: bool) -> Result<Option<Object>, NtStatus> {
    if let Some(e) = crate::wincon::open(p, name, access) {
        return e.map(|e| Some(Object::Console(Arc::new(e))));
    }
    if let Some(a) = crate::audio::open(p, name) {
        return a.map(|a| Some(Object::Audio(a)));
    }
    if name.eq_ignore_ascii_case(opos_winabi::pads::DEVICE) {
        return Ok(Some(Object::Pads(crate::pads::open())));
    }
    if name.eq_ignore_ascii_case(opos_winabi::gpu::GPU) {
        return Ok(Some(Object::Gpu(crate::gpu::open())));
    }
    let Some(dev) = name.strip_prefix("\\??\\").or_else(|| name.strip_prefix("\\DosDevices\\")) else { return Ok(None) };
    Ok(dev.eq_ignore_ascii_case("NUL").then(|| Object::Null(Arc::new(crate::io::FileIo::new(synchronous)))))
}

/// NtWriteFile on a console handle: the bytes go to the console.
#[allow(clippy::too_many_arguments)]
fn console_write(p: &Arc<Process>, c: &crate::wincon::Endpoint, event: u64, apc: u64, apc_context: u64, iosb: u64, buf: u64, len: usize) -> SysResult {
    probe_iosb(iosb)?;
    if !matches!(c.side, crate::wincon::Side::Output(_)) {
        return Err(INVALID_HANDLE);
    }
    if c.access & crate::wincon::WRITE == 0 {
        return Err(ACCESS_DENIED);
    }
    if !uaccess::range_ok(buf, len as u64) {
        return Err(ACCESS_VIOLATION);
    }
    let event = io_event(p, event)?;
    // In pieces of up to 16 KiB (each one a write to the screen buffer).
    let mut chunk = Vec::new();
    chunk.try_reserve_exact(len.min(16 * 1024)).map_err(|_| INSUFFICIENT_RESOURCES)?;
    chunk.resize(len.min(16 * 1024), 0);
    let done = Completion::start(&c.io, event, apc, apc_context, iosb)?;
    let mut n = 0;
    while n < len {
        if crate::proc::current_killed() {
            return Err(THREAD_IS_TERMINATING);
        }
        let k = (len - n).min(chunk.len());
        uaccess::copy_from_user(&mut chunk[..k], buf + n as u64)?;
        c.write_bytes(&chunk[..k])?;
        n += k;
    }
    let _ = done.finish(None, SUCCESS, n as u64, true);
    Ok(SUCCESS)
}

/// NtReadFile on a console handle: console input as bytes in the input
/// code page (a line at a time in line mode).
#[allow(clippy::too_many_arguments)]
fn console_read(p: &Arc<Process>, c: &crate::wincon::Endpoint, event: u64, apc: u64, apc_context: u64, iosb: u64, buf: u64, len: usize) -> SysResult {
    probe_iosb(iosb)?;
    if !c.is_input() {
        return Err(INVALID_HANDLE);
    }
    if !uaccess::range_ok(buf, len as u64) {
        return Err(ACCESS_VIOLATION);
    }
    let event = io_event(p, event)?;
    let done = Completion::start(&c.io, event, apc, apc_context, iosb)?;
    let data = c.console.read_bytes(len, crate::proc::current_killed)?;
    uaccess::copy_to_user(buf, &data)?;
    let _ = done.finish(None, SUCCESS, data.len() as u64, true);
    Ok(SUCCESS)
}

fn file_object(p: &Arc<Process>, h: u64) -> Result<Arc<fs::File>, NtStatus> {
    match object(p, h)? {
        Object::File(f) => Ok(f),
        _ => Err(OBJECT_TYPE_MISMATCH),
    }
}

fn require(f: &fs::File, rights: u32) -> Result<(), NtStatus> {
    if f.access.load(Ordering::Relaxed) & rights == 0 { Err(ACCESS_DENIED) } else { Ok(()) }
}

/// The event of an I/O call (none for 0), reset as the call starts.
pub(super) fn io_event(p: &Arc<Process>, h: u64) -> Result<Option<Arc<Event>>, NtStatus> {
    if h == 0 {
        return Ok(None);
    }
    match object(p, h)? {
        Object::Event(e) => {
            e.reset();
            Ok(Some(e))
        }
        _ => Err(OBJECT_TYPE_MISMATCH),
    }
}

pub(super) fn signal(e: &Option<Arc<Event>>) {
    if let Some(e) = e {
        e.set();
    }
}

/// Puts a new handle for `o` in the table. The object is released outside
/// the table's lock if that fails.
pub(super) fn insert_handle(p: &Arc<Process>, o: Object) -> Result<u64, NtStatus> {
    insert_handle_with(p, o, false)
}

/// [`insert_handle`], inheritable by child processes if `inherit`.
pub(super) fn insert_handle_with(p: &Arc<Process>, o: Object, inherit: bool) -> Result<u64, NtStatus> {
    let r = p.handles.lock().insert_with(o, inherit);
    r.map_err(|(s, o)| {
        drop(o);
        s
    })
}

/// NtCreateFile(FileHandle, DesiredAccess, ObjectAttributes, IoStatusBlock,
/// AllocationSize, FileAttributes, ShareAccess, CreateDisposition,
/// CreateOptions, EaBuffer, EaLength)
pub fn create(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (out, access, oa, iosb) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)?);
    let (attributes, share, disposition, options) = (arg(f, 5)? as u32, arg(f, 6)? as u32, arg(f, 7)? as u32, arg(f, 8)? as u32);
    write::<u64>(out, 0)?;
    probe_iosb(iosb)?;
    if read::<u32>(oa)? < 48 {
        return Err(INVALID_PARAMETER);
    }
    if share & !fs::SHARE_ALL != 0 {
        return Err(INVALID_PARAMETER);
    }
    let root = read::<u64>(oa + 8)?;
    let name_ptr = read::<u64>(oa + 16)?;
    // OBJ_INHERIT: child processes created with inheritance get the handle.
    let inherit = read::<u32>(oa + 24)? & 2 != 0;
    if name_ptr == 0 {
        return Err(OBJECT_NAME_INVALID);
    }
    let name = read_unicode(name_ptr)?;
    if root == 0 {
        let synchronous = options & (FILE_SYNCHRONOUS_IO_ALERT | FILE_SYNCHRONOUS_IO_NONALERT) != 0;
        let pipe = match crate::npfs::pipe_name(&name) {
            Some(pipe) => Some(super::pipe::open(pipe, access, options)?),
            None if name.eq_ignore_ascii_case(opos_winabi::afd::ENDPOINT) => Some(super::socket::create(p, arg(f, 9)?, arg(f, 10)? as u32 as usize, synchronous)?),
            None => device(p, &name, access, options & (FILE_SYNCHRONOUS_IO_ALERT | FILE_SYNCHRONOUS_IO_NONALERT) != 0)?,
        };
        if let Some(o) = pipe {
            let h = insert_handle_with(p, o, inherit)?;
            if let Err(e) = write(out, h) {
                let o = p.handles.lock().remove(h);
                drop(o);
                return Err(e);
            }
            let _ = io_status(iosb, SUCCESS, 1); // FILE_OPENED
            return Ok(SUCCESS);
        }
    }
    let disp = match disposition {
        0 => Disposition::Supersede,
        1 => Disposition::Open,
        2 => Disposition::Create,
        3 => Disposition::OpenIf,
        4 => Disposition::Overwrite,
        5 => Disposition::OverwriteIf,
        _ => return Err(INVALID_PARAMETER),
    };
    if options & FILE_DIRECTORY_FILE != 0 && options & FILE_NON_DIRECTORY_FILE != 0 {
        return Err(INVALID_PARAMETER);
    }
    let want_dir = if options & FILE_DIRECTORY_FILE != 0 {
        if !matches!(disp, Disposition::Open | Disposition::Create | Disposition::OpenIf) {
            return Err(INVALID_PARAMETER);
        }
        Some(true)
    } else if options & FILE_NON_DIRECTORY_FILE != 0 {
        Some(false)
    } else {
        None
    };
    let rights = map_access(access);
    let delete_on_close = options & FILE_DELETE_ON_CLOSE != 0;
    if delete_on_close && rights & DELETE == 0 {
        return Err(INVALID_PARAMETER);
    }
    if delete_on_close && attributes & FILE_ATTRIBUTE_READONLY != 0 {
        return Err(CANNOT_DELETE);
    }
    let t = resolve(p, root, &name)?;
    let trailing = t.trailing;
    // A name ending in `\` must be a directory.
    let want_dir = match (trailing, want_dir) {
        (true, Some(false)) => return Err(OBJECT_NAME_INVALID),
        (true, _) => Some(true),
        (false, w) => w,
    };
    let how = Access { rights, share, nt: true, max_allowed: access & MAXIMUM_ALLOWED != 0 };
    // (The path the open file keeps is checked against the user budget
    // inside, once its real length is known.)
    let (file, opened) = open(&t, disp, want_dir, options & FILE_DIRECTORY_FILE != 0, how, attributes).map_err(|e| match e {
        // A trailing `\` on something that is not a directory.
        Error::NotADirectory if trailing => OBJECT_NAME_INVALID,
        e => status_of(e),
    })?;
    file.mode.store(options & MODE_OPTIONS, Ordering::Relaxed);
    file.fio.set_synchronous(options & (FILE_SYNCHRONOUS_IO_ALERT | FILE_SYNCHRONOUS_IO_NONALERT) != 0);
    if opened == Opened::Created && attributes & 0x27 != 0 {
        // A new file is also marked for archiving, as NTFS does
        // (FILE_ATTRIBUTE_READONLY gives 0x21). A directory is not.
        let archive = if file.dir { 0 } else { FILE_ATTRIBUTE_ARCHIVE };
        let _ = file.set_basic(Some((attributes & 0x27) | archive), [None; 4]);
    } else if opened == Opened::Overwritten && attributes & 0x27 != 0 {
        // An overwritten file keeps its attributes and takes those given,
        // and is marked for archiving (CREATE_ALWAYS, as NTFS does).
        if let Ok(i) = file.info() {
            let _ = file.set_basic(Some(i.attributes | (attributes & 0x27) | FILE_ATTRIBUTE_ARCHIVE), [None; 4]);
        }
    }
    if delete_on_close {
        // The checks FileDispositionInformation makes (root, read-only,
        // a directory that is not empty), as Windows makes them here.
        file.check_deletable(false).map_err(status_of)?;
        file.delete_on_close.store(true, Ordering::Release);
    }
    let h = insert_handle_with(p, Object::File(file), inherit)?;
    if let Err(e) = write(out, h) {
        let o = p.handles.lock().remove(h);
        drop(o);
        return Err(e);
    }
    let info = match opened {
        Opened::Superseded => 0,
        Opened::Opened => 1,
        Opened::Created => 2,
        Opened::Overwritten => 3,
    };
    // The block was probed; if the caller unmapped it since, the handle
    // stays valid, as on Windows.
    let _ = io_status(iosb, SUCCESS, info);
    Ok(SUCCESS)
}

/// The byte offset for a read or write: the given one, or the file
/// position when it is NULL or FILE_USE_FILE_POINTER_POSITION. u64::MAX is
/// FILE_WRITE_TO_END_OF_FILE.
fn offset(ptr: u64) -> Result<Option<u64>, NtStatus> {
    if ptr == 0 {
        return Ok(None);
    }
    match read::<i64>(ptr)? {
        -2 => Ok(None),
        -1 => Ok(Some(u64::MAX)),
        v if v < 0 => Err(INVALID_PARAMETER),
        v => Ok(Some(v as u64)),
    }
}

/// Whose the locks are that do not hold up a read or write: the caller's,
/// with the key at `ptr` (0 for none).
fn lock_holder(p: &Process, ptr: u64) -> Result<(u64, u32), NtStatus> {
    Ok((p.pid, if ptr == 0 { 0 } else { read::<u32>(ptr)? }))
}

/// Reports the end of a disk read or write done in the call: a file
/// opened for asynchronous I/O gets STATUS_PENDING back (its completion is
/// already reported), as Windows reports disk I/O on such files.
fn complete_disk(c: &Completion, synchronous: bool, status: NtStatus, info: u64) -> SysResult {
    let _ = c.finish(None, status, info, synchronous);
    if !synchronous {
        Ok(PENDING)
    } else if status < 0 {
        Err(status)
    } else {
        Ok(status)
    }
}

/// NtReadFile(FileHandle, Event, ApcRoutine, ApcContext, IoStatusBlock,
/// Buffer, Length, ByteOffset, Key)
pub fn read_file(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, event, apc, apc_context, iosb, buf, len, off_ptr) =
        (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?, arg(f, 5)?, arg(f, 6)? as u32 as usize, arg(f, 7)?);
    let file = match object(p, h)? {
        Object::Pipe(end) => return super::pipe::read_pipe(p, &end, event, apc, apc_context, iosb, buf, len),
        Object::Socket(s) => return super::socket::read_file(p, &s, event, apc, apc_context, iosb, buf, len, off_ptr),
        Object::Console(c) => return console_read(p, &c, event, apc, apc_context, iosb, buf, len),
        // The null device is always at its end.
        Object::Null(io) => {
            probe_iosb(iosb)?;
            let event = io_event(p, event)?;
            let _ = Completion::start(&io, event, apc, apc_context, iosb)?.finish(None, END_OF_FILE, 0, true);
            return Err(END_OF_FILE);
        }
        Object::File(file) => file,
        _ => return Err(OBJECT_TYPE_MISMATCH),
    };
    probe_iosb(iosb)?;
    if file.dir {
        return Err(INVALID_DEVICE_REQUEST);
    }
    require(&file, FILE_READ_DATA)?;
    if !uaccess::range_ok(buf, len as u64) {
        return Err(ACCESS_VIOLATION);
    }
    let synchronous = file.fio.is_synchronous();
    let explicit = match offset(off_ptr)? {
        Some(u64::MAX) => return Err(INVALID_PARAMETER),
        o => o,
    };
    // A file opened for asynchronous I/O has no position to read at.
    if !synchronous && explicit.is_none() {
        return Err(INVALID_PARAMETER);
    }
    let holder = lock_holder(p, arg(f, 8)?)?;
    let event = io_event(p, event)?;
    let done = Completion::start(&file.fio, event, apc, apc_context, iosb)?;
    let _io = file.io.lock();
    let start = explicit.unwrap_or_else(|| file.position.load(Ordering::Acquire));
    if let Err(e) = file.check_locks(holder, start, len, false) {
        let _ = done.finish(None, e, 0, true);
        return Err(e);
    }
    let size = file.info().map_err(status_of)?.size;
    if start >= size && len > 0 {
        return complete_disk(&done, synchronous, END_OF_FILE, 0);
    }
    let mut chunk = buffer(CHUNK.min(len.max(1)))?;
    let mut n = 0usize;
    while n < len {
        if crate::proc::current_killed() {
            return Err(THREAD_IS_TERMINATING);
        }
        let want = (len - n).min(chunk.len());
        let got = file.read(start + n as u64, &mut chunk[..want]).map_err(status_of)?;
        if got == 0 {
            break;
        }
        uaccess::copy_to_user(buf + n as u64, &chunk[..got])?;
        n += got;
        if got < want {
            break;
        }
    }
    if synchronous {
        file.position.store(start + n as u64, Ordering::Release);
    }
    // Done: a status block unmapped since the probe does not undo it.
    complete_disk(&done, synchronous, SUCCESS, n as u64)
}

/// NtWriteFile(FileHandle, Event, ApcRoutine, ApcContext, IoStatusBlock,
/// Buffer, Length, ByteOffset, Key)
pub fn write_file(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, event, apc, apc_context, iosb, buf, len, off_ptr) =
        (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?, arg(f, 5)?, arg(f, 6)? as u32 as usize, arg(f, 7)?);
    let file = match object(p, h)? {
        Object::Console(c) => return console_write(p, &c, event, apc, apc_context, iosb, buf, len),
        Object::Pipe(end) => return super::pipe::write_pipe(p, &end, event, apc, apc_context, iosb, buf, len),
        Object::Socket(s) => return super::socket::write_file(p, &s, event, apc, apc_context, iosb, buf, len, off_ptr),
        Object::Null(io) => {
            probe_iosb(iosb)?;
            let event = io_event(p, event)?;
            let _ = Completion::start(&io, event, apc, apc_context, iosb)?.finish(None, SUCCESS, len as u64, true);
            return Ok(SUCCESS);
        }
        Object::File(file) => file,
        _ => return Err(OBJECT_TYPE_MISMATCH),
    };
    probe_iosb(iosb)?;
    if file.dir {
        return Err(INVALID_DEVICE_REQUEST);
    }
    let access = file.access.load(Ordering::Relaxed);
    if access & (FILE_WRITE_DATA | FILE_APPEND_DATA) == 0 {
        return Err(ACCESS_DENIED);
    }
    if !uaccess::range_ok(buf, len as u64) {
        return Err(ACCESS_VIOLATION);
    }
    let synchronous = file.fio.is_synchronous();
    let explicit = offset(off_ptr)?;
    if !synchronous && explicit.is_none() {
        return Err(INVALID_PARAMETER);
    }
    let holder = lock_holder(p, arg(f, 8)?)?;
    let event = io_event(p, event)?;
    let done = Completion::start(&file.fio, event, apc, apc_context, iosb)?;
    let _io = file.io.lock();
    let check = |start| {
        file.check_locks(holder, start, len, true).inspect_err(|&e| {
            let _ = done.finish(None, e, 0, true);
        })
    };
    let mut chunk = buffer(CHUNK.min(len.max(1)))?;
    let fill = |c: &mut [u8], at: usize| {
        if crate::proc::current_killed() {
            return Err(THREAD_IS_TERMINATING);
        }
        uaccess::copy_from_user(c, buf + at as u64)
    };
    // Append-only handles always write at the end, as does
    // FILE_WRITE_TO_END_OF_FILE; appends to one file never overlap.
    let start = if access & FILE_WRITE_DATA == 0 || explicit == Some(u64::MAX) {
        // The position moves to the end even if a lock then refuses it.
        let check = |start| {
            if synchronous {
                file.position.store(start, Ordering::Release);
            }
            check(start)
        };
        file.append(len, &mut chunk, check, fill, status_of)?
    } else {
        let start = explicit.unwrap_or_else(|| file.position.load(Ordering::Acquire));
        check(start)?;
        let mut n = 0usize;
        while n < len {
            if crate::proc::current_killed() {
                return Err(THREAD_IS_TERMINATING);
            }
            let k = (len - n).min(chunk.len());
            uaccess::copy_from_user(&mut chunk[..k], buf + n as u64)?;
            file.write(start + n as u64, &chunk[..k]).map_err(status_of)?;
            n += k;
        }
        start
    };
    if synchronous {
        file.position.store(start + len as u64, Ordering::Release);
    }
    complete_disk(&done, synchronous, SUCCESS, len as u64)
}

fn put_u32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn put_u64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

fn attributes(i: &fs::Info) -> u32 {
    let a = i.attributes | if i.dir { FILE_ATTRIBUTE_DIRECTORY } else { 0 };
    if a == 0 { FILE_ATTRIBUTE_NORMAL } else { a }
}

/// FileBasicInformation (40 bytes).
fn basic_info(i: &fs::Info) -> [u8; 40] {
    let mut b = [0u8; 40];
    put_u64(&mut b, 0, i.created);
    put_u64(&mut b, 8, i.accessed);
    put_u64(&mut b, 16, i.written);
    put_u64(&mut b, 24, i.changed);
    put_u32(&mut b, 32, attributes(i));
    b
}

/// FileNetworkOpenInformation (56 bytes).
fn network_open_info(i: &fs::Info) -> [u8; 56] {
    let mut b = [0u8; 56];
    b[..32].copy_from_slice(&basic_info(i)[..32]);
    put_u64(&mut b, 32, i.allocated);
    put_u64(&mut b, 40, i.size);
    put_u32(&mut b, 48, attributes(i));
    b
}

/// NtQueryAttributesFile(ObjectAttributes, FILE_BASIC_INFORMATION*) and,
/// with `full`, NtQueryFullAttributesFile(ObjectAttributes,
/// FILE_NETWORK_OPEN_INFORMATION*): a file's attributes by name, as if
/// opened for FILE_READ_ATTRIBUTES sharing everything (no handle is made).
pub fn query_attributes(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>, full: bool) -> SysResult {
    let (oa, out) = (arg(f, 0)?, arg(f, 1)?);
    if read::<u32>(oa)? < 48 {
        return Err(INVALID_PARAMETER);
    }
    let (root, name_ptr) = (read::<u64>(oa + 8)?, read::<u64>(oa + 16)?);
    if name_ptr == 0 {
        return Err(OBJECT_NAME_INVALID);
    }
    let name = read_unicode(name_ptr)?;
    // The result is written only on success; the buffer is checked first.
    let size = if full { 56 } else { 40 };
    let mut old = vec![0u8; size];
    uaccess::copy_from_user(&mut old, out)?;
    uaccess::copy_to_user(out, &old)?;
    let t = resolve(p, root, &name)?;
    let how = Access { rights: FILE_READ_ATTRIBUTES, share: fs::SHARE_ALL, nt: true, max_allowed: false };
    let want_dir = if t.trailing { Some(true) } else { None };
    // (A file named with a trailing `\` is STATUS_NOT_A_DIRECTORY here, as
    // on Windows, not the open's STATUS_OBJECT_NAME_INVALID.)
    let (file, _) = open(&t, Disposition::Open, want_dir, false, how, 0).map_err(status_of)?;
    let i = file.info().map_err(status_of)?;
    drop(file);
    if full {
        uaccess::copy_to_user(out, &network_open_info(&i))?;
    } else {
        uaccess::copy_to_user(out, &basic_info(&i))?;
    }
    Ok(SUCCESS)
}

/// FileStandardInformation (24 bytes).
fn standard_info(i: &fs::Info, file: &fs::File) -> [u8; 24] {
    let mut b = [0u8; 24];
    put_u64(&mut b, 0, i.allocated);
    put_u64(&mut b, 8, i.size);
    put_u32(&mut b, 16, i.links);
    b[20] = u8::from(file.delete_pending());
    b[21] = u8::from(i.dir);
    b
}

/// FileNameInformation's name: the path below the drive.
fn name_info(file: &fs::File) -> Vec<u8> {
    utf16(&alloc::format!("\\{}", file.path()))
}

/// NtQueryInformationFile(FileHandle, IoStatusBlock, FileInformation,
/// Length, FileInformationClass)
pub fn query_info(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, iosb, out, len, class) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)? as u32 as usize, arg(f, 4)? as u32);
    if let Object::Pipe(end) = object(p, h)? {
        // FilePipeInformation, FilePipeLocalInformation; a pipe's
        // FileBasicInformation has no times (GetFileTime gives zeros, as
        // on Windows) and FILE_ATTRIBUTE_NORMAL.
        probe_iosb(iosb)?;
        let b: Vec<u8> = match class {
            4 => {
                let mut b = vec![0u8; 40];
                put_u32(&mut b, 32, FILE_ATTRIBUTE_NORMAL);
                b
            }
            23 => super::pipe::pipe_information(&end).to_vec(),
            24 => super::pipe::pipe_local_information(&end).to_vec(),
            _ => return Err(INVALID_PARAMETER),
        };
        if len < b.len() {
            return Err(INFO_LENGTH_MISMATCH);
        }
        uaccess::copy_to_user(out, &b)?;
        let _ = io_status(iosb, SUCCESS, b.len() as u64);
        return Ok(SUCCESS);
    }
    let file = file_object(p, h)?;
    probe_iosb(iosb)?;
    // The smallest buffer each class takes (a name at the end may be cut).
    let fixed = match class {
        4 => 40,
        5 => 24,
        6 | 9 | 14 | 35 => 8,
        7 | 8 | 16 | 17 => 4,
        18 => 104,
        34 => 56,
        // Classes Windows knows for queries that OpOS does not provide.
        21 | 22 | 28 | 48 | 54 | 58 | 59 | 68 | 70 | 71 => return Err(INVALID_PARAMETER),
        _ => return Err(INVALID_INFO_CLASS),
    };
    if len < fixed {
        return Err(INFO_LENGTH_MISMATCH);
    }
    // The classes that return attributes need the right to read them.
    if matches!(class, 4 | 18 | 34 | 35) {
        require(&file, FILE_READ_ATTRIBUTES)?;
    }
    let i = file.info().map_err(status_of)?;
    let position = file.position.load(Ordering::Acquire);
    let access = file.access.load(Ordering::Relaxed);
    let mode = file.mode.load(Ordering::Relaxed);
    let mut b: Vec<u8> = match class {
        4 => basic_info(&i).to_vec(),
        5 => standard_info(&i, &file).to_vec(),
        6 => file.index().to_le_bytes().to_vec(),
        7 => vec![0; 4], // FileEaInformation: no extended attributes
        8 => access.to_le_bytes().to_vec(),
        9 => {
            let name = name_info(&file);
            let mut b = (name.len() as u32).to_le_bytes().to_vec();
            b.extend(name);
            b
        }
        14 => position.to_le_bytes().to_vec(),
        16 => mode.to_le_bytes().to_vec(),
        17 => vec![0; 4], // FileAlignmentInformation: byte alignment
        18 => {
            // FileAllInformation: basic, standard, internal, EA, access,
            // position, mode, alignment, name.
            let name = name_info(&file);
            let mut b = Vec::with_capacity(100 + name.len());
            b.extend(basic_info(&i));
            b.extend(standard_info(&i, &file));
            b.extend(file.index().to_le_bytes());
            b.extend(0u32.to_le_bytes());
            b.extend(access.to_le_bytes());
            b.extend(position.to_le_bytes());
            b.extend(mode.to_le_bytes());
            b.extend(0u32.to_le_bytes());
            b.extend((name.len() as u32).to_le_bytes());
            b.extend(name);
            b
        }
        34 => network_open_info(&i).to_vec(),
        35 => {
            // FileAttributeTagInformation
            let mut b = vec![0u8; 8];
            put_u32(&mut b, 0, attributes(&i));
            b
        }
        _ => unreachable!(),
    };
    let mut status = SUCCESS;
    if b.len() > len {
        // Only a name can run past the buffer: as much of it as fits.
        b.truncate(len & !1);
        status = BUFFER_OVERFLOW;
    } else if b.len() < fixed {
        b.resize(fixed, 0);
    }
    uaccess::copy_to_user(out, &b)?;
    io_status(iosb, status, b.len() as u64)?;
    Ok(status)
}

/// NtSetInformationFile(FileHandle, IoStatusBlock, FileInformation, Length,
/// FileInformationClass)
pub fn set_info(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, iosb, info, len, class) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)? as u32 as usize, arg(f, 4)? as u32);
    let o = object(p, h)?;
    // FileCompletionInformation and FileIoCompletionNotificationInformation
    // on any file object; FilePipeInformation on pipes.
    // A pipe takes FileBasicInformation and changes nothing (SetFileTime
    // on a pipe succeeds on Windows).
    if matches!((&o, class), (Object::Pipe(_), 4)) {
        probe_iosb(iosb)?;
        if len < 36 {
            return Err(INFO_LENGTH_MISMATCH);
        }
        let _ = io_status(iosb, SUCCESS, 0);
        return Ok(SUCCESS);
    }
    if matches!(class, 30 | 41) || matches!((&o, class), (Object::Pipe(_), 23)) {
        let io = super::completion::file_io(&o).ok_or(OBJECT_TYPE_MISMATCH)?;
        probe_iosb(iosb)?;
        let need = if class == 30 { 16 } else if class == 23 { 8 } else { 4 };
        if len < need {
            return Err(INFO_LENGTH_MISMATCH);
        }
        match (&o, class) {
            (_, 30) => super::completion::bind(p, io, info)?,
            (_, 41) => {
                let flags = read::<u32>(info)?;
                if flags & !(crate::io::SKIP_COMPLETION_PORT_ON_SUCCESS | crate::io::SKIP_SET_EVENT_ON_HANDLE | crate::io::SKIP_SET_USER_EVENT_ON_FAST_IO) != 0 {
                    return Err(INVALID_PARAMETER);
                }
                io.add_notify(flags);
            }
            (Object::Pipe(end), _) => super::pipe::set_pipe_information(end, read::<u32>(info)?, read::<u32>(info + 4)?)?,
            _ => return Err(INVALID_PARAMETER),
        }
        let _ = io_status(iosb, SUCCESS, 0);
        return Ok(SUCCESS);
    }
    let Object::File(file) = o else { return Err(OBJECT_TYPE_MISMATCH) };
    probe_iosb(iosb)?;
    let need = match class {
        4 => 36,
        10 | 65 => 20,
        13 => 1,
        64 => 4,
        14 | 19 | 20 => 8,
        // Classes Windows knows for setting that OpOS does not provide.
        11 | 16 | 23 | 36 | 39 | 40 | 72 => return Err(INVALID_PARAMETER),
        _ => return Err(INVALID_INFO_CLASS),
    };
    if len < need {
        return Err(INFO_LENGTH_MISMATCH);
    }
    match class {
        4 => {
            // FileBasicInformation: 0 leaves a time (or the attributes) as
            // is; -1 leaves it and keeps it from changing through this
            // handle from now on, -2 lets it change again; a time set keeps
            // it too (as NTFS does: SetFileTime then WriteFile leaves the
            // time given). Other negative times are refused.
            require(&file, FILE_WRITE_ATTRIBUTES)?;
            let mut v = [0i64; 4];
            for (i, t) in v.iter_mut().enumerate() {
                *t = read::<i64>(info + 8 * i as u64)?;
                if *t < -2 {
                    return Err(INVALID_PARAMETER);
                }
            }
            let times = v.map(|t| (t > 0).then_some(t as u64));
            let attrs = read::<u32>(info + 32)?;
            file.set_basic((attrs != 0).then_some(attrs & !FILE_ATTRIBUTE_NORMAL), times).map_err(status_of)?;
            // Only the write time changes by itself here.
            match v[2] {
                -1 => {
                    let now = file.info().map_err(status_of)?.written;
                    file.kept_write_time.store(now.max(1), Ordering::Release);
                }
                -2 => file.kept_write_time.store(0, Ordering::Release),
                t if t > 0 => file.kept_write_time.store(t as u64, Ordering::Release),
                _ => {}
            }
        }
        10 | 65 => {
            // FileRenameInformation(Ex): ReplaceIfExists (a BOOLEAN, or
            // flag 1 of the Ex form), RootDirectory, FileNameLength, name.
            require(&file, DELETE)?;
            let replace = if class == 10 { read::<u8>(info)? != 0 } else { read::<u32>(info)? & 1 != 0 };
            let root = read::<u64>(info + 8)?;
            let units = read::<u32>(info + 16)? as usize;
            if units % 2 != 0 || units / 2 > MAX_PATH_UNITS || len < 20 + units {
                return Err(INVALID_PARAMETER);
            }
            let name = read_utf16(info + 20, units / 2)?;
            let (vol, rel, trailing) = if root == 0 && !name.contains('\\') {
                // A bare name: rename within the same directory.
                check_component(&name)?;
                let path = file.path();
                let parent = path.rsplit_once('\\').map_or("", |(d, _)| d);
                let (rel, _) = join_checked(parent, &name)?;
                (file.volume.clone(), rel, false)
            } else {
                let t = resolve(p, root, &name)?;
                (t.vol.clone(), t.full_path()?, t.trailing)
            };
            if trailing || name.is_empty() {
                return Err(OBJECT_NAME_INVALID);
            }
            if !Arc::ptr_eq(&vol, &file.volume) {
                return Err(NOT_SAME_DEVICE);
            }
            file.rename(&rel, replace).map_err(|e| match e {
                Error::NotFound => OBJECT_PATH_NOT_FOUND,
                e => status_of(e),
            })?;
        }
        13 | 64 => {
            // FileDispositionInformation(Ex): mark or unmark for deletion.
            // Ex flags: DELETE 1, POSIX_SEMANTICS 2, FORCE_IMAGE_SECTION_CHECK
            // 4, ON_CLOSE 8 (this handle's delete-on-close instead of the
            // file's mark), IGNORE_READONLY_ATTRIBUTE 0x10.
            require(&file, DELETE)?;
            let flags = if class == 13 { u32::from(read::<u8>(info)? != 0) } else { read::<u32>(info)? };
            if flags & !0x1F != 0 {
                return Err(INVALID_PARAMETER);
            }
            let (delete, on_close, ignore_readonly) = (flags & 1 != 0, flags & 8 != 0, flags & 0x10 != 0);
            if on_close {
                if delete {
                    file.check_deletable(ignore_readonly).map_err(status_of)?;
                }
                file.delete_ignore_readonly.store(delete && ignore_readonly, Ordering::Release);
                file.delete_on_close.store(delete, Ordering::Release);
            } else {
                file.set_delete_pending(delete, ignore_readonly).map_err(status_of)?;
            }
        }
        14 => {
            let pos = read::<i64>(info)?;
            if pos < 0 {
                return Err(INVALID_PARAMETER);
            }
            let _io = file.io.lock();
            file.position.store(pos as u64, Ordering::Release);
        }
        19 => {
            // FileAllocationInformation: shrinking below the end truncates.
            require(&file, FILE_WRITE_DATA)?;
            let size = read::<i64>(info)?;
            if size < 0 {
                return Err(INVALID_PARAMETER);
            }
            if (size as u64) < file.info().map_err(status_of)?.size {
                // Refused (STATUS_USER_MAPPED_FILE) while sections map it.
                file.set_size(size as u64).map_err(status_of)?;
            }
        }
        20 => {
            // FileEndOfFileInformation
            require(&file, FILE_WRITE_DATA)?;
            if file.dir {
                return Err(INVALID_PARAMETER);
            }
            let size = read::<i64>(info)?;
            if size < 0 {
                return Err(INVALID_PARAMETER);
            }
            // While a section maps the file it may grow, not shrink.
            file.set_size(size as u64).map_err(status_of)?;
        }
        _ => unreachable!(),
    }
    let _ = io_status(iosb, SUCCESS, 0);
    Ok(SUCCESS)
}

/// A directory-query pattern ready for [`matches`]: upper case, with runs
/// of `*` collapsed. Too long a pattern is refused, and one with a character
/// that no name has (and that is no wildcard).
pub fn prepare_pattern(s: &str) -> Result<Vec<char>, NtStatus> {
    let mut out: Vec<char> = Vec::new();
    for c in s.chars() {
        if matches!(c, '\0'..='\x1F' | '/' | '\\' | ':' | '|') {
            return Err(OBJECT_NAME_INVALID);
        }
        if c == '*' && out.last() == Some(&'*') {
            continue;
        }
        out.push(opos_storage::opfs::upcase(c));
        if out.len() > MAX_PATTERN {
            return Err(OBJECT_NAME_INVALID);
        }
    }
    Ok(out)
}

/// Whether `name` matches `pattern` (from [`prepare_pattern`]) as
/// FsRtlIsNameInExpression decides: `*` and `?`, and the DOS wildcards
/// `<` (any characters, up to and with the name's last `.`), `>` (any one
/// character, or none at a `.` or the end) and `"` (a `.`, or nothing at the
/// end).
/// Case-insensitive. The pattern runs as a set of positions, one name
/// character at a time: O(pattern x name) steps and no recursion.
pub fn matches(pattern: &[char], name: &str) -> bool {
    let up = opos_storage::opfs::upcase;
    // The `.` and `..` entries are found together, as on NTFS: both count as
    // one dot that is no extension (so that "<", what "*." becomes, finds
    // them) and that `>` takes too.
    let dots = name == "." || name == "..";
    let name: Vec<char> = if dots { vec!['.'] } else { name.chars().map(up).collect() };
    let last_dot = if dots { None } else { name.iter().rposition(|&c| c == '.') };
    let n = pattern.len();
    let mut cur = vec![false; n + 1];
    let mut next = vec![false; n + 1];
    cur[0] = true;
    for k in 0..=name.len() {
        let c = name.get(k).copied();
        // Wildcards that may match nothing here let the next one start.
        for i in 0..n {
            if cur[i] {
                let skip = match pattern[i] {
                    '*' | '<' => true,
                    '"' => c.is_none(),
                    '>' => c.is_none() || c == Some('.'),
                    _ => false,
                };
                if skip {
                    cur[i + 1] = true;
                }
            }
        }
        let Some(c) = c else { break };
        next.fill(false);
        let mut any = false;
        for i in 0..n {
            if !cur[i] {
                continue;
            }
            let to = match pattern[i] {
                '*' => Some(i),
                '<' => Some(if last_dot == Some(k) { i + 1 } else { i }),
                '?' => Some(i + 1),
                '>' => (dots || c != '.').then_some(i + 1),
                '"' => (c == '.').then_some(i + 1),
                x => (x == c).then_some(i + 1),
            };
            if let Some(t) = to {
                next[t] = true;
                any = true;
            }
        }
        if !any {
            return false;
        }
        core::mem::swap(&mut cur, &mut next);
    }
    cur[n]
}

/// NtQueryDirectoryFile(FileHandle, Event, ApcRoutine, ApcContext,
/// IoStatusBlock, FileInformation, Length, FileInformationClass,
/// ReturnSingleEntry, FileName, RestartScan)
pub fn query_directory(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, event, apc, iosb, out, len, class) =
        (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 4)?, arg(f, 5)?, arg(f, 6)? as u32 as usize, arg(f, 7)? as u32);
    let (single, pattern_ptr, restart) = (arg(f, 8)? & 0xFF != 0, arg(f, 9)?, arg(f, 10)? & 0xFF != 0);
    let file = file_object(p, h)?;
    probe_iosb(iosb)?;
    // FILE_LIST_DIRECTORY (the same bit as FILE_READ_DATA).
    require(&file, FILE_READ_DATA)?;
    if apc != 0 {
        return Err(NOT_SUPPORTED);
    }
    let event = io_event(p, event)?;
    if !file.dir {
        return Err(INVALID_PARAMETER);
    }
    let name_off = match class {
        1 => 64,  // FileDirectoryInformation
        2 => 68,  // FileFullDirectoryInformation
        3 => 94,  // FileBothDirectoryInformation
        12 => 12, // FileNamesInformation
        37 | 38 | 60 | 63 => return Err(INVALID_PARAMETER),
        _ => return Err(INVALID_INFO_CLASS),
    };
    if len < name_off {
        return Err(INFO_LENGTH_MISMATCH);
    }
    if !uaccess::range_ok(out, len as u64) {
        return Err(ACCESS_VIOLATION);
    }
    // At most DIR_BUF_MAX bytes per call; the caller asks again for more.
    let room = len.min(DIR_BUF_MAX);
    let mut buf: Vec<u8> = buffer(room)?;
    buf.clear();
    let dir_info = file.info().map_err(status_of)?;
    let _io = file.io.lock();
    // A new pattern is read before the old scan is touched, so a call that
    // fails leaves the enumeration as it was.
    let fresh = if restart || file.scan.lock().is_none() {
        let pattern = if pattern_ptr != 0 { read_pattern(pattern_ptr)? } else { prepare_pattern("*")? };
        Some(Scan { cookie: 0, pattern: pattern.into_iter().collect(), dots: if file.path().is_empty() { 0 } else { 2 }, returned: false })
    } else {
        None
    };
    let old = file.scan.lock().take();
    let mut s = match (fresh, old) {
        (Some(s), _) | (None, Some(s)) => s,
        (None, None) => return Err(INVALID_PARAMETER),
    };
    let saved = (s.cookie, s.dots, s.returned);
    let pattern: Vec<char> = s.pattern.chars().collect();
    let mut last_entry: Option<usize> = None;
    let mut status = SUCCESS;
    let result = loop {
        if crate::proc::current_killed() {
            break Err(THREAD_IS_TERMINATING);
        }
        // The next candidate, without consuming it yet.
        let (name, info, next) = if s.dots > 0 {
            (String::from(if s.dots == 2 { "." } else { ".." }), dir_info.clone(), None)
        } else {
            match file.readdir(s.cookie) {
                Ok(Some((e, next))) => (e.name, e.info, Some(next)),
                Ok(None) => break Ok(()),
                Err(e) => break Err(status_of(e)),
            }
        };
        let consume = |s: &mut Scan| match next {
            Some(n) => s.cookie = n,
            None => s.dots -= 1,
        };
        if !matches(&pattern, &name) {
            consume(&mut s);
            continue;
        }
        let name16 = utf16(&name);
        let start = buf.len().next_multiple_of(8);
        let size = name_off + name16.len();
        if start + size > room {
            if last_entry.is_none() {
                // Not even one entry fits: report as much of it as does.
                status = BUFFER_OVERFLOW;
                buf.resize(room, 0);
                write_dir_entry(&mut buf[..], name_off, &info, &name16[..(room - name_off) & !1], class, name16.len());
            }
            break Ok(());
        }
        buf.resize(start + size, 0);
        if let Some(prev) = last_entry {
            put_u32(&mut buf, prev, (start - prev) as u32);
        }
        write_dir_entry(&mut buf[start..], name_off, &info, &name16, class, name16.len());
        last_entry = Some(start);
        consume(&mut s);
        s.returned = true;
        if single {
            break Ok(());
        }
    };
    // Entries count as returned only once they reached the caller.
    let put_back = |mut s: Scan, keep: bool| {
        if !keep {
            (s.cookie, s.dots, s.returned) = saved;
        }
        *file.scan.lock() = Some(s);
    };
    if let Err(e) = result {
        put_back(s, false);
        return Err(e);
    }
    if buf.is_empty() {
        let st = if s.returned { NO_MORE_FILES } else { NO_SUCH_FILE };
        s.returned = true;
        put_back(s, true);
        let _ = io_status(iosb, st, 0);
        signal(&event);
        return Err(st);
    }
    if let Err(e) = uaccess::copy_to_user(out, &buf) {
        put_back(s, false);
        return Err(e);
    }
    put_back(s, true);
    let _ = io_status(iosb, status, buf.len() as u64);
    signal(&event);
    Ok(status)
}

fn write_dir_entry(b: &mut [u8], name_off: usize, i: &fs::Info, name16: &[u8], class: u32, full_len: usize) {
    put_u32(b, 0, 0); // NextEntryOffset (set when another entry follows)
    put_u32(b, 4, 0); // FileIndex
    if class == 12 {
        put_u32(b, 8, full_len as u32);
    } else {
        put_u64(b, 8, i.created);
        put_u64(b, 16, i.accessed);
        put_u64(b, 24, i.written);
        put_u64(b, 32, i.changed);
        put_u64(b, 40, i.size);
        put_u64(b, 48, i.allocated);
        put_u32(b, 56, attributes(i));
        put_u32(b, 60, full_len as u32);
        // EaSize (classes 2 and 3) and the short name (class 3) stay zero.
    }
    b[name_off..name_off + name16.len()].copy_from_slice(name16);
}

/// NtFlushBuffersFile(FileHandle, IoStatusBlock)
pub fn flush(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, iosb) = (arg(f, 0)?, arg(f, 1)?);
    let file = file_object(p, h)?;
    probe_iosb(iosb)?;
    require(&file, FILE_WRITE_DATA | FILE_APPEND_DATA)?;
    file.flush().map_err(status_of)?;
    let _ = io_status(iosb, SUCCESS, 0);
    Ok(SUCCESS)
}
