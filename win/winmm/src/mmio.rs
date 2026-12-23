//! The mmio functions: files with a buffer, reached through an I/O
//! procedure. (`riff.rs` walks their chunks.)
//!
//! An HMMIO points to the file's MMIOINFO, which is also what its I/O
//! procedure gets; a program may replace all of it with mmioSetInfo. It
//! is therefore read anew after every call of a procedure, and its
//! pointers are only ever compared and moved as numbers. Measured on
//! Windows 11 (win/tests/c/mmio.c, mmioproc.c, mmioriff.c, mmiofile.c):
//!
//! * lBufOffset is the file position of the buffer's first byte, and the
//!   current position is that plus pchNext - pchBuffer, with or without a
//!   buffer. lDiskOffset is where the procedure is. mmioSeek only moves the
//!   former: MMIOM_SEEK is sent before the next transfer, where the two
//!   differ, so a position before the start fails there. From the end,
//!   mmioSeek counts backwards: SEEK_END with 5 is 5 before the end.
//! * A transfer that is larger than the buffer, after what the buffer had
//!   or took, goes past it (MMIOM_WRITE; the buffer itself is written with
//!   MMIOM_WRITEFLUSH, up to pchEndRead).
//! * A memory file is one whose fccIOProc is 'MEM ', whatever its
//!   procedure: its buffer is the file, nothing is ever sent for a
//!   transfer, positions end at pchEndRead and MMIO_DIRTY stays.
//! * mmioOpen gives nothing back in the caller's MMIOINFO but wErrorRet.
//! * Procedures get ANSI names from the W functions too. Only the two of
//!   winmm itself take UTF-16.

use crate::errors::{MMSYSERR_INVALFLAG, MMSYSERR_INVALHANDLE, MMSYSERR_INVALPARAM};
use crate::riff::*;
use crate::sys::{self, Lock};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::mem::offset_of;
use core::ptr::null_mut;

const MMIOERR_FILENOTFOUND: u32 = 257;
const MMIOERR_OUTOFMEMORY: u32 = 258;
const MMIOERR_CANNOTCLOSE: u32 = 260;
const MMIOERR_CANNOTREAD: u32 = 261;
const MMIOERR_CANNOTEXPAND: u32 = 264;
const MMIOERR_UNBUFFERED: u32 = 266;

const DOS: u32 = fourcc(b"DOS ");
const MEM: u32 = fourcc(b"MEM ");

// The access, sharing and other flags of mmioOpen.
const MMIO_WRITE: u32 = 0x1;
const MMIO_RWMODE: u32 = 0x3;
const MMIO_EXCLUSIVE: u32 = 0x10;
const MMIO_DENYWRITE: u32 = 0x20;
const MMIO_DENYREAD: u32 = 0x30;
const MMIO_SHAREMODE: u32 = 0x70;
const MMIO_PARSE: u32 = 0x100;
const MMIO_DELETE: u32 = 0x200;
const MMIO_CREATE: u32 = 0x1000;
const MMIO_EXIST: u32 = 0x4000;
const MMIO_ALLOCBUF: u32 = 0x1_0000;
const MMIO_GETTEMP: u32 = 0x2_0000;
const OPEN_FLAGS: u32 = 0x3_FFFF;
/// Opens that answer a question and leave no file open.
const QUESTIONS: u32 = MMIO_PARSE | MMIO_DELETE | MMIO_EXIST | MMIO_GETTEMP;

const MMIO_FHOPEN: isize = 0x10; // mmioClose: leave the file's handle open
const MMIO_EMPTYBUF: u32 = 0x10; // mmioFlush
const MMIO_TOUPPER: u32 = 0x10; // mmioStringToFOURCC

const MMIO_INSTALLPROC: u32 = 0x1_0000;
const MMIO_REMOVEPROC: u32 = 0x2_0000;
const MMIO_FINDPROC: u32 = 0x4_0000;
const MMIO_GLOBALPROC: u32 = 0x1000_0000;

const MMIOM_READ: u32 = 0;
const MMIOM_WRITE: u32 = 1;
const MMIOM_SEEK: u32 = 2;
const MMIOM_OPEN: u32 = 3;
const MMIOM_CLOSE: u32 = 4;
const MMIOM_WRITEFLUSH: u32 = 5;
const MMIOM_RENAME: u32 = 6;

const SEEK_SET: i32 = 0;
const SEEK_CUR: i32 = 1;
const SEEK_END: i32 = 2;

const DEFAULT_BUFFER: i32 = 8192;
/// The characters that mmioOpen may write to the name it gets.
const NAME_SIZE: usize = 128;
const MAX_PATH: usize = 260;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;

/// MMIOINFO (mmsystem.h packs its structures).
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Info {
    flags: u32,
    id: u32,
    proc: usize,
    error: u32,
    task: usize,
    size: i32,
    buffer: usize,
    next: usize,
    end_read: usize,
    end_write: usize,
    /// lBufOffset
    base: i32,
    /// lDiskOffset
    disk: i32,
    /// adwInfo: a file's handle ('DOS '), by how much to grow ('MEM ').
    own: [u32; 3],
    reserved: [u32; 2],
    handle: usize,
}

const _: () = assert!(size_of::<Info>() == 100 && offset_of!(Info, task) == 20 && offset_of!(Info, base) == 64 && offset_of!(Info, handle) == 92);

impl Info {
    const EMPTY: Self = Self {
        flags: 0,
        id: 0,
        proc: 0,
        error: 0,
        task: 0,
        size: 0,
        buffer: 0,
        next: 0,
        end_read: 0,
        end_write: 0,
        base: 0,
        disk: 0,
        own: [0; 3],
        reserved: [0; 2],
        handle: 0,
    };
    /// How far the current position is into the buffer.
    fn used(&self) -> i32 {
        self.next.wrapping_sub(self.buffer) as i32
    }
    /// How many bytes of the file the buffer holds.
    fn loaded(&self) -> i32 {
        self.end_read.wrapping_sub(self.buffer) as i32
    }
    fn is_memory(&self) -> bool {
        self.id == MEM
    }
    /// Forgets what the buffer holds; the position stays.
    fn empty(&mut self) {
        if !self.is_memory() {
            self.base = self.base.wrapping_add(self.used());
        }
        self.next = self.buffer;
        self.end_read = self.buffer;
    }
    /// The next byte was written up to `next`: the buffer holds that much.
    fn extend(&mut self) {
        if self.end_read < self.next {
            self.end_read = self.next;
        }
    }
    /// Frees the buffer if it is one of ours.
    fn free_buffer(&mut self) {
        if self.flags & MMIO_ALLOCBUF != 0 && self.buffer != 0 {
            // SAFETY: allocated by `use_buffer` (or a program said so).
            unsafe { sys::GlobalFree(self.buffer) };
        }
    }
    /// Takes `buffer`, or allocates one when it is null and `size` is not;
    /// false when there is no memory. The old buffer is let go.
    fn use_buffer(&mut self, buffer: usize, size: i32) -> bool {
        let mut flags = self.flags & !MMIO_ALLOCBUF;
        let mut new = buffer;
        if buffer == 0 && size > 0 {
            // SAFETY: a plain allocation (GMEM_FIXED).
            new = unsafe { sys::GlobalAlloc(0, size as usize) };
            if new == 0 {
                return false;
            }
            flags |= MMIO_ALLOCBUF;
        }
        self.free_buffer();
        self.flags = flags;
        self.buffer = new;
        self.size = size;
        self.next = new;
        self.end_read = new;
        self.end_write = new.wrapping_add_signed(size as isize);
        true
    }
    /// Changes the size of a buffer from GlobalAlloc; what it holds stays.
    fn resize_buffer(&mut self, size: i32) -> bool {
        const GMEM_MOVEABLE: u32 = 2; // the block may move
        // SAFETY: the block is ours, or the program's from GlobalAlloc, as
        // it has to be for a memory file that grows.
        let new = unsafe { sys::GlobalReAlloc(self.buffer, size as usize, GMEM_MOVEABLE) };
        if new == 0 {
            return false;
        }
        let end = new + size as usize;
        self.next = new.wrapping_add(self.next.wrapping_sub(self.buffer)).min(end);
        self.end_read = new.wrapping_add(self.end_read.wrapping_sub(self.buffer)).min(end);
        self.end_write = end;
        self.buffer = new;
        self.size = size;
        true
    }
}

/// How many bytes there are from `from` to `to`; 0 if that is behind it.
fn between(from: usize, to: usize) -> i32 {
    (to.wrapping_sub(from) as isize).clamp(0, i32::MAX as isize) as i32
}

// ------------------------------------------------- procedures ----------

type IoProc = unsafe extern "system" fn(*mut Info, u32, isize, isize) -> isize;

/// The procedures that programs installed: id, procedure, and the thread
/// that installed it, the only one that can remove it.
static INSTALLED: Lock<Vec<(u32, usize, u32)>> = Lock::new(Vec::new());

fn dos_proc_address() -> usize {
    dos_proc as IoProc as usize
}

fn mem_proc_address() -> usize {
    mem_proc as IoProc as usize
}

/// Whether a procedure is one of ours, which take names in UTF-16.
fn is_ours(proc: usize) -> bool {
    proc == dos_proc_address() || proc == mem_proc_address()
}

fn this_thread() -> u32 {
    // SAFETY: no arguments.
    unsafe { sys::GetCurrentThreadId() }
}

/// The procedure of an id: the latest that this thread installed, else the
/// latest of another, else one of ours; 0 when there is none.
fn find(id: u32) -> usize {
    let me = this_thread();
    let installed = INSTALLED.lock();
    let mut of_id = installed.iter().rev().filter(|e| e.0 == id);
    let first = of_id.clone().next();
    match (of_id.find(|e| e.2 == me).or(first), id) {
        (Some(e), _) => e.1,
        (None, DOS) => dos_proc_address(),
        (None, MEM) => mem_proc_address(),
        (None, _) => 0,
    }
}

fn install(id: u32, proc: usize, flags: u32) -> usize {
    if flags & !(MMIO_INSTALLPROC | MMIO_REMOVEPROC | MMIO_FINDPROC | MMIO_GLOBALPROC) != 0 || id == 0 {
        return 0;
    }
    if flags & MMIO_INSTALLPROC != 0 {
        if proc != 0 {
            INSTALLED.lock().push((id, proc, this_thread()));
        }
        return proc;
    }
    if proc != 0 {
        return 0;
    }
    if flags & MMIO_REMOVEPROC != 0 {
        let me = this_thread();
        let mut installed = INSTALLED.lock();
        return installed.iter().rposition(|e| e.0 == id && e.2 == me).map_or(0, |i| installed.remove(i).1);
    }
    if flags & MMIO_FINDPROC != 0 { find(id) } else { 0 }
}

/// Fills in the procedure (and its id) of a file to open or rename: the
/// one given, that of the id given, that of the name's extension, or, when
/// there is none, that of ordinary files.
fn choose(i: &mut Info, name: &[u16]) {
    if i.proc != 0 {
        return;
    }
    if i.id == 0 {
        i.id = extension(name).map_or(DOS, |e| code(&sys::narrow(&upper(e))));
    }
    i.proc = find(i.id);
    if i.proc == 0 {
        i.proc = find(DOS);
    }
}

/// Text in capitals.
fn upper(text: &[u16]) -> Vec<u16> {
    const LOCALE_INVARIANT: u32 = 0x7F;
    const LCMAP_UPPERCASE: u32 = 0x200;
    let mut to = alloc::vec![0; text.len()];
    // (A length of 0 is an error.)
    if let Ok(n @ 1..) = i32::try_from(text.len()) {
        // SAFETY: both hold `n` characters.
        unsafe { sys::LCMapStringW(LOCALE_INVARIANT, LCMAP_UPPERCASE, text.as_ptr(), n, to.as_mut_ptr(), n) };
    }
    to
}

/// Calls the procedure of the file that `info` describes.
///
/// # Safety
/// `info` is valid; `a` and `b` are what the message takes.
unsafe fn send(info: *mut Info, message: u32, a: isize, b: isize) -> isize {
    // SAFETY: valid by the caller's promise.
    let proc = unsafe { (*info).proc };
    if proc == 0 {
        return 0;
    }
    // SAFETY: an I/O procedure, by the program's promise or ours.
    let proc: IoProc = unsafe { core::mem::transmute(proc) };
    // SAFETY: no lock is held and no reference to `info` lives.
    unsafe { proc(info, message, a, b) }
}

/// The procedure of ordinary files. Unlike a program's, it takes names in
/// UTF-16, also when a program calls it.
unsafe extern "system" fn dos_proc(info: *mut Info, message: u32, a: isize, b: isize) -> isize {
    if info.is_null() {
        return 0;
    }
    // SAFETY: the caller's MMIOINFO.
    let mut i = unsafe { info.read() };
    let file = i.own[0] as usize;
    match message {
        // SAFETY: the caller's MMIOINFO and name.
        MMIOM_OPEN => unsafe { open_disk_file(info, a as *mut u16) as isize },
        // SAFETY: a plain call; a wrong handle is an error.
        MMIOM_CLOSE if a & MMIO_FHOPEN == 0 && unsafe { sys::CloseHandle(file) } == 0 => MMIOERR_CANNOTCLOSE as isize,
        MMIOM_READ | MMIOM_WRITE | MMIOM_WRITEFLUSH => {
            let Ok(bytes) = u32::try_from(b as i32) else { return -1 };
            let mut done = 0;
            // SAFETY: the caller's memory.
            let ok = unsafe {
                if message == MMIOM_READ {
                    sys::ReadFile(file, a as *mut u8, bytes, &mut done, 0)
                } else {
                    sys::WriteFile(file, a as *const u8, bytes, &mut done, 0)
                }
            };
            if ok == 0 {
                return -1;
            }
            i.disk = i.disk.wrapping_add(done as i32);
            // SAFETY: as read above.
            unsafe { info.write(i) };
            done as isize
        }
        MMIOM_SEEK => {
            let from @ (SEEK_SET | SEEK_CUR | SEEK_END) = b as i32 else { return -1 };
            // SAFETY: a plain call.
            let to = unsafe { sys::SetFilePointer(file, a as i32, null_mut(), from as u32) } as i32;
            if to != -1 {
                i.disk = to;
                // SAFETY: as read above.
                unsafe { info.write(i) };
            }
            to as isize
        }
        // SAFETY: the caller's names.
        MMIOM_RENAME if unsafe { sys::MoveFileW(a as *const u16, b as *const u16) } == 0 => MMIOERR_FILENOTFOUND as isize,
        _ => 0,
    }
}

/// MMIOM_OPEN of an ordinary file. Whatever goes wrong with it, the error
/// is MMIOERR_FILENOTFOUND.
///
/// # Safety
/// `info` is valid; `name` is null (the handle is in adwInfo[0] then) or a
/// zero-terminated string, with room for [`NAME_SIZE`] characters if the
/// flags ask for a name.
unsafe fn open_disk_file(info: *mut Info, name: *mut u16) -> u32 {
    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_SHARE_READ: u32 = 1;
    const FILE_SHARE_WRITE: u32 = 2;
    const CREATE_ALWAYS: u32 = 2;
    const OPEN_EXISTING: u32 = 3;
    const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;
    // SAFETY: valid by the caller's promise.
    let mut i = unsafe { info.read() };
    let flags = i.flags;
    let found = |ok: bool| if ok { 0 } else { MMIOERR_FILENOTFOUND };
    if name.is_null() {
        // SAFETY: a plain call; a wrong handle is an error (-1).
        i.disk = unsafe { sys::SetFilePointer(i.own[0] as usize, 0, null_mut(), SEEK_CUR as u32) } as i32;
        // SAFETY: as read above.
        unsafe { info.write(i) };
        return 0;
    }
    let mut path = [0u16; MAX_PATH];
    if flags & MMIO_GETTEMP != 0 {
        let made = temp_file(&mut path);
        if !made {
            return MMIOERR_FILENOTFOUND;
        }
        // SAFETY: the caller's name, with room.
        return unsafe { give_name(name, &path) };
    }
    if flags & MMIO_DELETE != 0 {
        // SAFETY: a zero-terminated name.
        return found(unsafe { sys::DeleteFileW(name) } != 0);
    }
    if flags & (MMIO_EXIST | MMIO_CREATE) == MMIO_EXIST {
        // SAFETY: a zero-terminated name.
        return found(unsafe { sys::GetFileAttributesW(name) } != INVALID_FILE_ATTRIBUTES);
    }
    if flags & MMIO_PARSE != 0 {
        // SAFETY: a zero-terminated name, a buffer of MAX_PATH characters.
        return match unsafe { sys::GetFullPathNameW(name, MAX_PATH as u32, path.as_mut_ptr(), null_mut()) } as usize {
            0 => MMIOERR_FILENOTFOUND,
            // SAFETY: the caller's name, with room.
            n if n < MAX_PATH => unsafe { give_name(name, &path) },
            _ => MMIOERR_OUTOFMEMORY,
        };
    }
    let access = match flags & MMIO_RWMODE {
        0 => GENERIC_READ,
        MMIO_WRITE => GENERIC_WRITE,
        _ => GENERIC_READ | GENERIC_WRITE,
    };
    let share = match flags & MMIO_SHAREMODE {
        MMIO_EXCLUSIVE => 0,
        MMIO_DENYWRITE => FILE_SHARE_READ,
        MMIO_DENYREAD => FILE_SHARE_WRITE,
        _ => FILE_SHARE_READ | FILE_SHARE_WRITE,
    };
    let how = if flags & MMIO_CREATE != 0 { CREATE_ALWAYS } else { OPEN_EXISTING };
    // SAFETY: a zero-terminated name.
    let file = unsafe { sys::CreateFileW(name, access, share, 0, how, FILE_ATTRIBUTE_NORMAL, 0) };
    if file == sys::INVALID_HANDLE_VALUE {
        return MMIOERR_FILENOTFOUND;
    }
    if flags & MMIO_EXIST != 0 {
        // SAFETY: the file just made.
        unsafe { sys::CloseHandle(file) };
        return 0;
    }
    // (A handle has 32 significant bits.)
    i.own[0] = file as u32;
    i.disk = 0;
    // SAFETY: as read above.
    unsafe { info.write(i) };
    0
}

/// Makes an empty file with a name of its own in the directory for temporary
/// files, as GetTempFileName does (which OpOS's kernel32 does not have yet).
fn temp_file(path: &mut [u16; MAX_PATH]) -> bool {
    const CREATE_NEW: u32 = 1;
    const TRIES: u16 = 1000;
    const NAME: usize = 12; // "mmi", four digits, ".tmp" and a zero
    // SAFETY: a buffer of MAX_PATH characters.
    let folder = unsafe { sys::GetTempPathW(MAX_PATH as u32, path.as_mut_ptr()) } as usize;
    if folder == 0 || folder + NAME > MAX_PATH {
        return false;
    }
    let first = sys::now() as u16;
    (0..TRIES).any(|n| {
        let text = alloc::format!("mmi{:04X}.tmp\0", first.wrapping_add(n));
        path[folder..].iter_mut().zip(text.bytes()).for_each(|(to, from)| *to = u16::from(from));
        // SAFETY: a zero-terminated name; the file made is closed again.
        unsafe {
            let file = sys::CreateFileW(path.as_ptr(), GENERIC_WRITE, 0, 0, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, 0);
            file != sys::INVALID_HANDLE_VALUE && sys::CloseHandle(file) != 0
        }
    })
}

/// Puts a path into a program's name buffer, cut to its size.
///
/// # Safety
/// `to` has room for [`NAME_SIZE`] characters.
unsafe fn give_name(to: *mut u16, path: &[u16; MAX_PATH]) -> u32 {
    let n = path.iter().position(|&c| c == 0).unwrap_or(MAX_PATH);
    let fits = n.min(NAME_SIZE - 1);
    // SAFETY: at most NAME_SIZE characters.
    unsafe {
        to.copy_from_nonoverlapping(path.as_ptr(), fits);
        to.add(fits).write(0);
    }
    if fits == n { 0 } else { MMIOERR_OUTOFMEMORY }
}

/// The procedure of memory files. [`File`] does their transfers itself.
unsafe extern "system" fn mem_proc(info: *mut Info, message: u32, _a: isize, _b: isize) -> isize {
    match message {
        MMIOM_OPEN if !info.is_null() => {
            // SAFETY: the caller's MMIOINFO.
            let mut i = unsafe { info.read() };
            if i.flags & QUESTIONS != 0 {
                return MMSYSERR_INVALFLAG as isize;
            }
            // A new file is empty, any other as long as its buffer.
            i.end_read = if i.flags & MMIO_CREATE != 0 { i.buffer } else { i.end_write };
            // SAFETY: as read above.
            unsafe { info.write(i) };
            0
        }
        MMIOM_READ | MMIOM_WRITE | MMIOM_WRITEFLUSH | MMIOM_SEEK => -1,
        _ => 0,
    }
}

// ------------------------------------------------------ files ----------

/// The open files' addresses.
static OPEN: Lock<Vec<usize>> = Lock::new(Vec::new());

/// An open file.
#[derive(Clone, Copy)]
struct File(*mut Info);

impl File {
    /// The file of a handle, if it is one.
    fn of(handle: usize) -> Option<Self> {
        OPEN.lock().contains(&handle).then_some(Self(handle as *mut Info))
    }

    /// Lets go of the file and its buffer.
    fn release(self) {
        self.get().free_buffer();
        OPEN.lock().retain(|&h| h != self.0 as usize);
        // SAFETY: from Box::into_raw in `open`, no longer in OPEN.
        drop(unsafe { Box::from_raw(self.0) });
    }

    fn get(self) -> Info {
        // SAFETY: an open file's MMIOINFO.
        unsafe { self.0.read() }
    }

    fn put(self, i: Info) {
        // SAFETY: as in `get`.
        unsafe { self.0.write(i) };
    }

    fn send(self, message: u32, a: isize, b: isize) -> isize {
        // SAFETY: an open file; what the callers pass fits the message.
        unsafe { send(self.0, message, a, b) }
    }

    /// Moves the procedure to where the buffer starts, for a transfer.
    fn move_to_base(self) -> bool {
        let i = self.get();
        i.disk == i.base || self.send(MMIOM_SEEK, i.base as isize, SEEK_SET as isize) as i32 != -1
    }

    /// Writes the buffer if it was changed.
    fn flush(self) -> Result<(), u32> {
        let i = self.get();
        if i.is_memory() || i.flags & MMIO_DIRTY == 0 || i.buffer == 0 {
            return Ok(());
        }
        let bytes = i.loaded();
        if !self.move_to_base() || self.send(MMIOM_WRITEFLUSH, i.buffer as isize, bytes as isize) as i32 != bytes {
            return Err(MMIOERR_CANNOTWRITE);
        }
        let mut i = self.get();
        i.flags &= !MMIO_DIRTY;
        self.put(i);
        Ok(())
    }

    /// Writes and empties the buffer.
    fn flush_and_empty(self) -> Result<(), u32> {
        self.flush()?;
        let mut i = self.get();
        i.empty();
        self.put(i);
        Ok(())
    }

    /// Reads the buffer anew from the current position. At the end of the
    /// file it stays empty, which is no error.
    fn fill(self) -> Result<(), u32> {
        self.flush_and_empty()?;
        if !self.move_to_base() {
            return Err(MMIOERR_CANNOTREAD);
        }
        let i = self.get();
        let read = self.send(MMIOM_READ, i.buffer as isize, i.size as isize) as i32;
        if read < 0 {
            return Err(MMIOERR_CANNOTREAD);
        }
        let mut i = self.get();
        i.end_read = i.buffer.wrapping_add(read.min(i.size.max(0)) as usize);
        self.put(i);
        Ok(())
    }

    /// A transfer past the (empty) buffer; what it answered.
    fn transfer(self, message: u32, at: usize, bytes: i32) -> i32 {
        let done = if self.move_to_base() { self.send(message, at as isize, bytes as isize) as i32 } else { -1 };
        let mut i = self.get();
        i.base = i.disk;
        self.put(i);
        done
    }

    /// Reads `count` bytes to `to`, the program's memory.
    fn read_to(self, to: usize, count: i32) -> i32 {
        if count < 0 && !self.get().is_memory() {
            return -1;
        }
        let mut total = 0;
        loop {
            let mut i = self.get();
            let n = between(i.next, i.end_read).min(count - total);
            if n > 0 {
                // SAFETY: loaded bytes of the buffer; room in the program's
                // memory by its promise.
                unsafe { core::ptr::copy(i.next as *const u8, (to + total as usize) as *mut u8, n as usize) };
                i.next += n as usize;
                self.put(i);
                total += n;
            }
            let rest = count - total;
            if rest <= 0 || i.is_memory() {
                return total;
            }
            if i.buffer == 0 || rest > i.size {
                if self.flush_and_empty().is_err() {
                    return -1;
                }
                let n = self.transfer(MMIOM_READ, to + total as usize, rest);
                return if n < 0 { n } else { total.saturating_add(n) };
            }
            if self.fill().is_err() {
                return -1;
            }
            let i = self.get();
            if between(i.next, i.end_read) == 0 {
                return total;
            }
        }
    }

    /// Writes `count` bytes from `from`, the program's memory.
    fn write_from(self, from: usize, count: i32) -> i32 {
        if count < 0 {
            return -1;
        }
        let i = self.get();
        if i.is_memory() {
            // All of it or nothing.
            let missing = count.saturating_sub(between(i.next, i.end_write));
            if missing > 0 && !self.grow(missing) {
                return -1;
            }
        }
        let mut total = 0;
        loop {
            let mut i = self.get();
            let room = if i.buffer == 0 { 0 } else { between(i.next, i.end_write) };
            let n = room.min(count - total);
            if n > 0 {
                // SAFETY: room in the buffer; the program's bytes.
                unsafe { core::ptr::copy((from + total as usize) as *const u8, i.next as *mut u8, n as usize) };
                i.next += n as usize;
                i.extend();
                i.flags |= MMIO_DIRTY;
                self.put(i);
                total += n;
            }
            let rest = count - total;
            if rest <= 0 || i.is_memory() {
                return total;
            }
            if self.flush_and_empty().is_err() {
                return -1;
            }
            let i = self.get();
            if i.buffer == 0 || rest > i.size || between(i.next, i.end_write) == 0 {
                let n = self.transfer(MMIOM_WRITE, from + total as usize, rest);
                return if n < 0 { n } else { total.saturating_add(n) };
            }
        }
    }

    /// Makes a memory file's buffer larger by adwInfo[0] bytes, or by
    /// `missing` if that is more; false when it may not grow.
    fn grow(self, missing: i32) -> bool {
        let mut i = self.get();
        if i.own[0] == 0 || i.buffer == 0 {
            return false;
        }
        let Some(size) = i.size.checked_add(missing.max(i.own[0] as i32)) else { return false };
        let grown = size > 0 && i.resize_buffer(size);
        self.put(i);
        grown
    }

    /// mmioSeek.
    fn move_to(self, offset: i32, origin: i32) -> i32 {
        let mut i = self.get();
        let start = if i.is_memory() { 0 } else { i.base };
        let to = match origin {
            SEEK_SET => offset,
            SEEK_CUR => start.wrapping_add(i.used()).wrapping_add(offset),
            SEEK_END => {
                // The end may still be in the buffer.
                let mut end = start.wrapping_add(i.loaded());
                if !i.is_memory() {
                    let on_disk = self.send(MMIOM_SEEK, 0, SEEK_END as isize) as i32;
                    if on_disk == -1 {
                        return -1;
                    }
                    end = end.max(on_disk);
                    i = self.get();
                }
                end.wrapping_sub(offset)
            }
            _ => 0,
        };
        let into = to as i64 - start as i64;
        if (0..=i.loaded() as i64).contains(&into) {
            i.next = i.buffer.wrapping_add(into as usize);
        } else if i.is_memory() || self.flush().is_err() {
            return -1;
        } else {
            i = self.get();
            i.base = to;
            i.next = i.buffer;
            i.end_read = i.buffer;
        }
        self.put(i);
        to
    }

    /// mmioSetBuffer.
    fn set_buffer(self, buffer: usize, size: i32) -> u32 {
        if let Err(e) = self.flush() {
            return e;
        }
        let mut i = self.get();
        let done = if i.flags & MMIO_ALLOCBUF != 0 && i.buffer != 0 && buffer == 0 && size > 0 {
            if i.used() > size {
                i.empty();
            }
            i.resize_buffer(size)
        } else {
            let mut emptied = i;
            emptied.empty();
            let done = emptied.use_buffer(buffer, size);
            if done {
                i = emptied;
            }
            done
        };
        self.put(i);
        if done { 0 } else { MMIOERR_OUTOFMEMORY }
    }

    /// Takes over what a program changed in the MMIOINFO it got.
    fn take(self, mut i: Info) {
        i.extend();
        self.put(i);
    }
}

impl Io for File {
    fn read(&mut self, to: &mut [u8]) -> i32 {
        self.read_to(to.as_mut_ptr() as usize, to.len() as i32)
    }
    fn write(&mut self, bytes: &[u8]) -> i32 {
        self.write_from(bytes.as_ptr() as usize, bytes.len() as i32)
    }
    fn seek(&mut self, offset: i32, from: Whence) -> i32 {
        self.move_to(offset, if from == Whence::Start { SEEK_SET } else { SEEK_CUR })
    }
    /// Asked of the disk for 'DOS ' files, so that bytes only the buffer
    /// has do not count.
    fn length(&mut self) -> Option<u32> {
        let i = self.get();
        let mut size = 0;
        // SAFETY: a place for the size; the handle is checked.
        let known = i.id == DOS && unsafe { sys::GetFileSizeEx(i.own[0] as usize, &mut size) } != 0;
        // (The low half, as GetFileSize gives it; u32::MAX is its error.)
        known.then_some(size as u32).filter(|&n| n != u32::MAX)
    }
}

// ----------------------------------------------- opening, renaming -----

/// A name as a program gave it.
#[derive(Clone, Copy)]
enum Name {
    Ansi(*mut u8),
    Wide(*mut u16),
}

impl Name {
    fn is_null(self) -> bool {
        match self {
            Name::Ansi(p) => p.is_null(),
            Name::Wide(p) => p.is_null(),
        }
    }
    /// The name without its zero; empty for null.
    ///
    /// # Safety
    /// The pointer is null or a zero-terminated string.
    unsafe fn text(self) -> Vec<u16> {
        // SAFETY: by the caller's promise.
        unsafe {
            match self {
                Name::Ansi(p) => {
                    let mut v = sys::widen(p);
                    v.pop();
                    v
                }
                Name::Wide(p) => sys::wide(p).to_vec(),
            }
        }
    }
}

/// mmioOpen: the handle, TRUE for a question answered with yes, or 0.
///
/// # Safety
/// The name is null or a zero-terminated string (with room for a new one
/// if the flags ask for one); `user` is null or valid.
unsafe fn open(name: Name, user: *mut Info, flags: u32) -> usize {
    if flags & !OPEN_FLAGS != 0 {
        return 0;
    }
    // SAFETY: valid by the caller's promise.
    let mut i = if user.is_null() { Info::EMPTY } else { unsafe { user.read() } };
    let answer = |error: u32| {
        if !user.is_null() {
            // SAFETY: valid by the caller's promise.
            unsafe { (*user).error = error };
        }
        0
    };
    // SAFETY: by the caller's promise.
    let mut text = unsafe { name.text() };
    choose(&mut i, &text);
    i.error = 0;
    i.flags = flags & !MMIO_ALLOCBUF;
    let (buffer, size) = (i.buffer, if flags & MMIO_ALLOCBUF != 0 && i.size == 0 { DEFAULT_BUFFER } else { i.size });
    if !i.use_buffer(buffer, size) {
        return answer(MMIOERR_OUTOFMEMORY);
    }
    let ours = is_ours(i.proc);
    let file = File(Box::into_raw(Box::new(i)));
    i.handle = file.0 as usize;
    file.put(i);
    OPEN.lock().push(i.handle);

    let narrow;
    let passed = match name {
        _ if name.is_null() => 0,
        Name::Wide(p) if ours => p as isize,
        Name::Ansi(p) if !ours => p as isize,
        Name::Wide(_) => {
            narrow = sys::narrow(&text);
            narrow.as_ptr() as isize
        }
        Name::Ansi(_) => {
            text.resize(text.len().max(NAME_SIZE) + 1, 0);
            text.as_mut_ptr() as isize
        }
    };
    let error = file.send(MMIOM_OPEN, passed, 0) as u32;
    if error != 0 || flags & QUESTIONS != 0 {
        file.release();
    }
    if error != 0 {
        return answer(error);
    }
    answer(0);
    if let (Name::Ansi(p), true) = (name, ours && passed != 0 && flags & (MMIO_PARSE | MMIO_GETTEMP) != 0) {
        let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
        let mut found = sys::narrow(&text[..end]);
        found.truncate(NAME_SIZE);
        if let Some(last) = found.last_mut() {
            *last = 0;
        }
        // SAFETY: room for NAME_SIZE characters, by the caller's promise.
        unsafe { p.copy_from_nonoverlapping(found.as_ptr(), found.len()) };
    }
    if flags & QUESTIONS != 0 {
        return 1;
    }
    let mut i = file.get();
    i.base = i.disk;
    file.put(i);
    file.0 as usize
}

/// mmioRename.
///
/// # Safety
/// The names are null or zero-terminated strings; `info` is null or valid.
unsafe fn rename(from: Name, to: Name, info: *const Info) -> u32 {
    // SAFETY: valid by the caller's promise.
    let mut i = if info.is_null() { Info::EMPTY } else { unsafe { info.read() } };
    // SAFETY: by the caller's promise.
    let (from, to) = unsafe { (from.text(), to.text()) };
    choose(&mut i, &from);
    if is_ours(i.proc) {
        let (from, to) = (sys::zero_ended(&from), sys::zero_ended(&to));
        // SAFETY: an MMIOINFO, names in UTF-16.
        unsafe { send(&mut i, MMIOM_RENAME, from.as_ptr() as isize, to.as_ptr() as isize) as u32 }
    } else {
        let (from, to) = (sys::narrow(&from), sys::narrow(&to));
        // SAFETY: an MMIOINFO, ANSI names.
        unsafe { send(&mut i, MMIOM_RENAME, from.as_ptr() as isize, to.as_ptr() as isize) as u32 }
    }
}

// ---------------------------------------------------- exports ----------

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioOpenA(name: *mut u8, info: *mut Info, flags: u32) -> usize {
    // SAFETY: the program's name and MMIOINFO.
    unsafe { open(Name::Ansi(name), info, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioOpenW(name: *mut u16, info: *mut Info, flags: u32) -> usize {
    // SAFETY: the program's name and MMIOINFO.
    unsafe { open(Name::Wide(name), info, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioRenameA(from: *mut u8, to: *mut u8, info: *const Info, _flags: u32) -> u32 {
    // SAFETY: the program's names and MMIOINFO.
    unsafe { rename(Name::Ansi(from), Name::Ansi(to), info) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioRenameW(from: *mut u16, to: *mut u16, info: *const Info, _flags: u32) -> u32 {
    // SAFETY: the program's names and MMIOINFO.
    unsafe { rename(Name::Wide(from), Name::Wide(to), info) }
}

/// A file whose buffer cannot be written, or whose procedure refuses,
/// stays open.
#[unsafe(no_mangle)]
pub extern "system" fn mmioClose(handle: usize, flags: u32) -> u32 {
    let Some(file) = File::of(handle) else { return MMSYSERR_INVALHANDLE };
    if let Err(e) = file.flush() {
        return e;
    }
    let error = file.send(MMIOM_CLOSE, flags as isize, 0) as u32;
    if error == 0 {
        file.release();
    }
    error
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioRead(handle: usize, to: *mut u8, count: i32) -> i32 {
    match File::of(handle) {
        Some(file) if !to.is_null() => file.read_to(to as usize, count),
        _ => -1,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioWrite(handle: usize, from: *const u8, count: i32) -> i32 {
    match File::of(handle) {
        Some(file) if !from.is_null() => file.write_from(from as usize, count),
        _ => -1,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn mmioSeek(handle: usize, offset: i32, origin: i32) -> i32 {
    File::of(handle).map_or(-1, |file| file.move_to(offset, origin))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioGetInfo(handle: usize, info: *mut Info, _flags: u32) -> u32 {
    let Some(file) = File::of(handle) else { return MMSYSERR_INVALHANDLE };
    if info.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    // SAFETY: the program's MMIOINFO.
    unsafe { info.write(file.get()) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioSetInfo(handle: usize, info: *const Info, _flags: u32) -> u32 {
    let Some(file) = File::of(handle) else { return MMSYSERR_INVALHANDLE };
    if info.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    // SAFETY: the program's MMIOINFO.
    let i = unsafe { info.read() };
    if i.proc == 0 {
        return MMSYSERR_INVALPARAM;
    }
    file.take(i);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn mmioSetBuffer(handle: usize, buffer: usize, size: i32, _flags: u32) -> u32 {
    File::of(handle).map_or(MMSYSERR_INVALHANDLE, |file| file.set_buffer(buffer, size))
}

#[unsafe(no_mangle)]
pub extern "system" fn mmioFlush(handle: usize, flags: u32) -> u32 {
    let Some(file) = File::of(handle) else { return MMSYSERR_INVALHANDLE };
    let done = if flags & MMIO_EMPTYBUF != 0 && !file.get().is_memory() { file.flush_and_empty() } else { file.flush() };
    done.err().unwrap_or(0)
}

/// For programs that use the buffer themselves: writes it and, to read
/// on, fills it. `info` is what the program got from mmioGetInfo and
/// changed; it gets the new state, unless something failed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioAdvance(handle: usize, info: *mut Info, flags: u32) -> u32 {
    let Some(file) = File::of(handle) else { return MMSYSERR_INVALHANDLE };
    if file.get().buffer == 0 {
        return MMIOERR_UNBUFFERED;
    }
    if !info.is_null() {
        // SAFETY: the program's MMIOINFO.
        file.take(unsafe { info.read() });
    }
    let i = file.get();
    let done = match (i.is_memory(), flags & MMIO_WRITE != 0) {
        (false, true) => file.flush_and_empty(),
        (false, false) => file.fill(),
        (true, false) => Err(MMIOERR_CANNOTREAD),
        // Only when there is less room than the file grows by.
        (true, true) => {
            let step = i.own[0] as i32;
            if i.used() as i64 + step as i64 > i.size as i64 && file.grow(step) { Ok(()) } else { Err(MMIOERR_CANNOTEXPAND) }
        }
    };
    if let Err(e) = done {
        return e;
    }
    if !info.is_null() {
        // SAFETY: the program's MMIOINFO.
        unsafe { info.write(file.get()) };
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn mmioSendMessage(handle: usize, message: u32, a: isize, b: isize) -> isize {
    File::of(handle).map_or(0, |file| file.send(message, a, b))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioDescend(handle: usize, chunk: *mut Chunk, parent: *const Chunk, flags: u32) -> u32 {
    if chunk.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    let Some(mut file) = File::of(handle) else {
        return if handle == 0 { MMIOERR_OUTOFMEMORY } else { MMIOERR_CHUNKNOTFOUND };
    };
    // SAFETY: the program's MMCKINFOs (at any alignment), which may be one
    // and the same.
    let (mut c, parent) = unsafe { (chunk.read_unaligned(), (!parent.is_null()).then(|| parent.read_unaligned())) };
    let error = descend(&mut file, &mut c, parent.as_ref(), flags);
    // SAFETY: as above.
    unsafe { chunk.write_unaligned(c) };
    error
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioAscend(handle: usize, chunk: *mut Chunk, flags: u32) -> u32 {
    // SAFETY: the program's MMCKINFO.
    unsafe { with_chunk(handle, chunk, |file, c| ascend(file, c, flags)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioCreateChunk(handle: usize, chunk: *mut Chunk, flags: u32) -> u32 {
    // SAFETY: the program's MMCKINFO.
    unsafe { with_chunk(handle, chunk, |file, c| create(file, c, flags)) }
}

/// Runs `f` with a file and a copy of the program's MMCKINFO, and puts the
/// copy back.
///
/// # Safety
/// `chunk` is null or valid, at any alignment.
unsafe fn with_chunk(handle: usize, chunk: *mut Chunk, f: impl FnOnce(&mut File, &mut Chunk) -> u32) -> u32 {
    if chunk.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    let Some(mut file) = File::of(handle) else { return MMIOERR_CANNOTSEEK };
    // SAFETY: by the caller's promise.
    let mut c = unsafe { chunk.read_unaligned() };
    let error = f(&mut file, &mut c);
    // SAFETY: by the caller's promise.
    unsafe { chunk.write_unaligned(c) };
    error
}

#[unsafe(no_mangle)]
pub extern "system" fn mmioInstallIOProcA(id: u32, proc: usize, flags: u32) -> usize {
    install(id, proc, flags)
}

/// As the A form: the procedure gets ANSI names from both.
#[unsafe(no_mangle)]
pub extern "system" fn mmioInstallIOProcW(id: u32, proc: usize, flags: u32) -> usize {
    install(id, proc, flags)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioStringToFOURCCA(text: *const u8, flags: u32) -> u32 {
    if text.is_null() {
        return 0;
    }
    // SAFETY: the program's string.
    unsafe { string_to_fourcc(Name::Ansi(text.cast_mut()), flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioStringToFOURCCW(text: *const u16, flags: u32) -> u32 {
    if text.is_null() {
        return 0;
    }
    // SAFETY: the program's string.
    unsafe { string_to_fourcc(Name::Wide(text.cast_mut()), flags) }
}

/// # Safety
/// A zero-terminated string.
unsafe fn string_to_fourcc(text: Name, flags: u32) -> u32 {
    // SAFETY: by the caller's promise.
    let text = unsafe { text.text() };
    code(&sys::narrow(&if flags & MMIO_TOUPPER != 0 { upper(&text) } else { text }))
}
