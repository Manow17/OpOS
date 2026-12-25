//! Process creation for Windows programs (`OpCreateUserProcess`, what
//! kernel32's `CreateProcessW` calls), `NtQueryInformationProcess` and
//! `NtSetInformationProcess`.

use super::{SysResult, arg, object};
use crate::mm::PAGE_SIZE;
use crate::mm::uaccess::{self, read, write};
use crate::ntstatus::*;
use crate::proc::handle::Object;
use crate::proc::params::{MAX_PARAMS, Params};
use crate::proc::{self, Process};
use crate::sched::class;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::params as off;
use opos_winabi::sys::{CREATE_CLASS_SHIFT, CREATE_CONSOLE_ID, CREATE_COPY_STD_HANDLES, CREATE_DEFAULT_ERROR_MODE, CREATE_INHERIT_HANDLES, CREATE_NEW_CONSOLE, CREATE_NEW_GROUP, CREATE_NO_CONSOLE, CREATE_SUSPENDED};

/// STARTUPINFO's STARTF_USESTDHANDLES, as carried in WindowFlags.
const STARTF_USESTDHANDLES: u32 = 0x100;

/// Copies `bytes` bytes of user memory (bounded by the parameter limit).
fn user_bytes(ptr: u64, bytes: usize) -> Result<Vec<u8>, NtStatus> {
    if bytes > MAX_PARAMS {
        return Err(INVALID_PARAMETER);
    }
    let mut v = Vec::new();
    v.try_reserve_exact(bytes).map_err(|_| INSUFFICIENT_RESOURCES)?;
    v.resize(bytes, 0);
    if bytes > 0 {
        uaccess::copy_from_user(&mut v, ptr)?;
    }
    Ok(v)
}

fn units(bytes: &[u8]) -> Vec<u16> {
    bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
}

fn get16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn get32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn get64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// A UNICODE_STRING field of a parameter block at `base` (`block` is its
/// fixed part): absolute pointers when normalized, else offsets.
fn param_string(block: &[u8], base: u64, field: usize) -> Result<Vec<u8>, NtStatus> {
    let len = usize::from(get16(block, field));
    let ptr = get64(block, field + 8);
    if len == 0 || ptr == 0 {
        return Ok(Vec::new());
    }
    let normalized = get32(block, off::FLAGS) & off::FLAG_NORMALIZED != 0;
    let addr = if normalized { ptr } else { base.checked_add(ptr).ok_or(ACCESS_VIOLATION)? };
    user_bytes(addr, len & !1)
}

/// The environment block at `ptr`: `size` bytes if given, else up to and
/// including the double NUL that ends it. Always ends in a double NUL.
fn environment(ptr: u64, size: u64) -> Result<Vec<u16>, NtStatus> {
    if ptr == 0 {
        return Ok(alloc::vec![0, 0]);
    }
    let mut env = if size != 0 {
        units(&user_bytes(ptr, usize::try_from(size).map_err(|_| INVALID_PARAMETER)?)?)
    } else {
        // Read page by page until two NULs in a row.
        let mut env: Vec<u16> = Vec::new();
        let mut at = ptr;
        loop {
            let chunk = (PAGE_SIZE - at % PAGE_SIZE).max(2) as usize & !1;
            let more = units(&user_bytes(at, chunk)?);
            let start = env.len();
            env.extend_from_slice(&more);
            if let Some(i) = (start.max(1)..env.len()).find(|&i| env[i] == 0 && env[i - 1] == 0) {
                env.truncate(i + 1);
                break;
            }
            if env.len() * 2 > MAX_PARAMS {
                return Err(INVALID_PARAMETER);
            }
            at += chunk as u64;
        }
        env
    };
    while env.len() < 2 || env[env.len() - 1] != 0 || env[env.len() - 2] != 0 {
        env.push(0);
    }
    Ok(env)
}

/// OpCreateUserProcess(out process handle, out thread handle, image path
/// (NT path), process parameters, flags, out CLIENT_ID* or 0; with
/// CREATE_CONSOLE_ID a third u64 after it gets the id of the console made
/// for the child, 0 if none was).
pub fn create_user_process(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (out_process, out_thread, image, params_ptr, flags, client_id) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)? as u32, arg(f, 5)?);
    write::<u64>(out_process, 0)?;
    write::<u64>(out_thread, 0)?;
    let known = CREATE_SUSPENDED | CREATE_INHERIT_HANDLES | CREATE_COPY_STD_HANDLES | CREATE_NEW_CONSOLE | CREATE_NO_CONSOLE | CREATE_NEW_GROUP | CREATE_CONSOLE_ID | CREATE_DEFAULT_ERROR_MODE | 7 << CREATE_CLASS_SHIFT;
    let class = match (flags >> CREATE_CLASS_SHIFT & 7) as u8 {
        class::REALTIME => class::HIGH,
        c => c,
    };
    if flags & !known != 0 || class > class::ABOVE_NORMAL || flags & (CREATE_NEW_CONSOLE | CREATE_NO_CONSOLE) == CREATE_NEW_CONSOLE | CREATE_NO_CONSOLE {
        return Err(INVALID_PARAMETER);
    }
    // The program: `\??\C:\dir\app.exe` (or a plain DOS path).
    let nt_path = super::file::read_unicode(image)?;
    let dos: String = nt_path.strip_prefix("\\??\\").unwrap_or(&nt_path).into();
    // A bare name is a boot program (the initrd holds the system's own
    // programs, searched after the program's directories and PATH).
    if !dos.contains(':') && (dos.contains(['\\', '/']) || dos.is_empty()) {
        return Err(OBJECT_PATH_SYNTAX_BAD);
    }
    let block = user_bytes(params_ptr, off::SIZE)?;
    let string = |field| param_string(&block, params_ptr, field).map(|b| units(&b));
    let mut current_directory = string(off::CURRENT_DIRECTORY)?;
    if current_directory.last().is_some_and(|&c| c != u16::from(b'\\')) {
        current_directory.push(u16::from(b'\\'));
    }
    let image_path = string(off::IMAGE_PATH_NAME)?;
    let window_flags = get32(&block, off::WINDOW_FLAGS);
    let given = [get64(&block, off::STANDARD_INPUT), get64(&block, off::STANDARD_OUTPUT), get64(&block, off::STANDARD_ERROR)];
    let copy_std = flags & CREATE_COPY_STD_HANDLES != 0 && window_flags & STARTF_USESTDHANDLES == 0;
    let std_handles = if window_flags & STARTF_USESTDHANDLES != 0 { given } else { [0; 3] };
    let params = Params {
        image_path: if image_path.is_empty() { dos.encode_utf16().collect() } else { image_path },
        command_line: string(off::COMMAND_LINE)?,
        current_directory,
        dll_path: string(off::DLL_PATH)?,
        window_title: string(off::WINDOW_TITLE)?,
        desktop_info: string(off::DESKTOP_INFO)?,
        shell_info: string(off::SHELL_INFO)?,
        runtime_data: param_string(&block, params_ptr, off::RUNTIME_DATA)?,
        environment: environment(get64(&block, off::ENVIRONMENT), get64(&block, off::ENVIRONMENT_SIZE))?,
        std_handles,
        console_handle: if std_handles == [0; 3] { 0 } else { get64(&block, off::CONSOLE_HANDLE) },
        // A new process group ignores Ctrl+C (CREATE_NEW_PROCESS_GROUP).
        console_flags: get32(&block, off::CONSOLE_FLAGS) & 1 | u32::from(flags & CREATE_NEW_GROUP != 0),
        window_flags,
        show_window: get32(&block, off::SHOW_WINDOW_FLAGS),
        copy_std: None,
        console: None,
        group: 0,
        parent: 0,
        class,
        error_mode: (flags & CREATE_DEFAULT_ERROR_MODE == 0).then(|| p.hard_error_mode.load(core::sync::atomic::Ordering::Relaxed)),
    };
    let suspended = flags & CREATE_SUSPENDED != 0;
    let console = if flags & CREATE_NEW_CONSOLE != 0 {
        proc::ConsoleChoice::New
    } else if flags & CREATE_NO_CONSOLE != 0 {
        proc::ConsoleChoice::Detached
    } else {
        proc::ConsoleChoice::Parent
    };
    let (child, thread, made) =
        proc::spawn_child(p, &dos, params, flags & CREATE_INHERIT_HANDLES != 0, copy_std.then_some(given), suspended, console, flags & CREATE_NEW_GROUP != 0)?;
    // Hand out the handles; if that fails the child must not run on.
    let fail = |e: NtStatus, handles: &[u64]| {
        for &h in handles {
            let o = p.handles.lock().remove(h);
            drop(o);
        }
        proc::terminate(&child, e);
        Err(e)
    };
    let hp = match super::file::insert_handle(p, Object::Process(child.clone())) {
        Ok(h) => h,
        Err(e) => return fail(e, &[]),
    };
    let ht = match super::file::insert_handle(p, Object::Thread(thread.clone())) {
        Ok(h) => h,
        Err(e) => return fail(e, &[hp]),
    };
    let written = write(out_process, hp).and_then(|_| write(out_thread, ht)).and_then(|_| {
        if client_id != 0 {
            write(client_id, child.pid)?;
            write(client_id + 8, thread.id)?;
            if flags & CREATE_CONSOLE_ID != 0 {
                write(client_id + 16, made)?;
            }
        }
        Ok(())
    });
    if let Err(e) = written {
        return fail(e, &[hp, ht]);
    }
    Ok(SUCCESS)
}

/// NtQueryInformationProcess(process, class, buffer, length, out length):
/// ProcessBasicInformation (class 0) only.
const PROCESS_DEFAULT_HARD_ERROR_MODE: u32 = 12;
const PROCESS_TLS_INFORMATION: u32 = 35;

/// NtSetInformationProcess: the default hard-error mode, the priorities
/// (see [`set_priority`]) and ProcessTlsInformation (ntdll's loader, giving
/// every thread's static TLS vector a block for a DLL loaded later; see
/// `tls_information`).
pub fn set_information_process(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, class, buf, len) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32);
    if matches!(class, PROCESS_BASE_PRIORITY | PROCESS_PRIORITY_CLASS | PROCESS_PRIORITY_BOOST) {
        return set_priority(p, h, class, buf, len);
    }
    let Object::Process(q) = object(p, h)? else { return Err(OBJECT_TYPE_MISMATCH) };
    match class {
        PROCESS_DEFAULT_HARD_ERROR_MODE => {
            if len != 4 {
                return Err(INFO_LENGTH_MISMATCH);
            }
            q.hard_error_mode.store(read::<u32>(buf)?, core::sync::atomic::Ordering::Relaxed);
            Ok(SUCCESS)
        }
        PROCESS_TLS_INFORMATION => {
            if !Arc::ptr_eq(&q, p) {
                return Err(INVALID_PARAMETER);
            }
            tls_information(p, buf, len)
        }
        _ => Err(INVALID_INFO_CLASS),
    }
}

const PROCESS_BASE_PRIORITY: u32 = 5;
const PROCESS_PRIORITY_CLASS: u32 = 18;
const PROCESS_PRIORITY_BOOST: u32 = 22;

/// The process whose priority `p` changes through `h`: not another's if that
/// is the mixer. Its thread runs above every program's, and any change here
/// would put it back among them. (Windows does not let a program open its
/// audiodg.exe for this.)
fn to_set_priority(p: &Arc<Process>, h: u64) -> Result<Arc<Process>, NtStatus> {
    const PROCESS_SET_INFORMATION: u32 = 0x200;
    let q = super::process_with(p, h, PROCESS_SET_INFORMATION)?;
    if !Arc::ptr_eq(&q, p) && crate::audio::is_mixer(&q) {
        return Err(ACCESS_DENIED);
    }
    Ok(q)
}

/// Whether the kernel lets `q` do what it lets no other program do: the mixer
/// (its thread's priority) and the owner of the display. Nobody else may
/// reach into their memory or their threads, as nobody may into Windows's
/// protected processes.
pub(super) fn is_trusted(q: &Process) -> bool {
    crate::audio::is_mixer(q) || crate::gui::display::owner() == Some(q.pid)
}

/// The process handle `h` names, if it grants `right` and the process is
/// open to `p`: its own always is; one of the kernel's helpers is not.
pub(super) fn reachable(p: &Arc<Process>, h: u64, right: u32) -> Result<Arc<Process>, NtStatus> {
    let q = super::process_with(p, h, right)?;
    if !Arc::ptr_eq(&q, p) && is_trusted(&q) {
        return Err(ACCESS_DENIED);
    }
    Ok(q)
}

/// ProcessBasePriority (an i32: 1 up to what the base is now, more needs a
/// privilege no program has), ProcessPriorityClass (a byte that says
/// whether the process is in the foreground, which nothing here uses, and
/// the class) and ProcessPriorityBoost (a u32, not 0: no boost). Errors
/// come in Windows's order (prioclass.c).
fn set_priority(p: &Arc<Process>, h: u64, class: u32, buf: u64, len: u32) -> SysResult {
    if class == PROCESS_PRIORITY_CLASS {
        if len != 2 {
            return Err(INFO_LENGTH_MISMATCH);
        }
        let [_foreground, number] = read::<u16>(buf)?.to_le_bytes();
        let q = to_set_priority(p, h)?;
        match number {
            class::REALTIME => return Err(PRIVILEGE_NOT_HELD),
            0..=class::ABOVE_NORMAL => q.set_priority_class(number),
            _ => return Err(INVALID_PARAMETER),
        }
        return Ok(SUCCESS);
    }
    if len != 4 {
        return Err(INFO_LENGTH_MISMATCH);
    }
    if buf % 4 != 0 {
        return Err(DATATYPE_MISALIGNMENT);
    }
    let value = read::<u32>(buf)?;
    // The highest bit asks for the foreground's quantum.
    let base = value & 0x7FFF_FFFF;
    if class == PROCESS_BASE_PRIORITY && !(1..=31).contains(&base) {
        return Err(INVALID_PARAMETER);
    }
    let q = to_set_priority(p, h)?;
    if class == PROCESS_PRIORITY_BOOST {
        q.set_no_boost(value != 0);
    } else if base > u32::from(q.base_priority()) {
        return Err(PRIVILEGE_NOT_HELD);
    } else {
        q.set_base_priority(base as u8);
    }
    Ok(SUCCESS)
}

/// PROCESS_TLS_INFORMATION, as Windows lays it out: Flags (0),
/// OperationType, ThreadDataCount, TlsIndex or TlsVectorLength, then
/// ThreadDataCount THREAD_TLS_INFORMATION entries of 32 bytes (Flags,
/// NewTlsData, OldTlsData, ThreadId).
///
/// For every thread that has a TLS vector (`ThreadLocalStoragePointer`),
/// in turn, one entry is used: operation 1 (replace the vector) copies
/// TlsVectorLength pointers from the old vector into NewTlsData and makes
/// it the thread's vector; operation 0 (replace an index) swaps pointer
/// TlsIndex of the vector with NewTlsData. The old vector or pointer goes
/// to OldTlsData, the thread's id to ThreadId, 1 to Flags (0 in entries
/// not used). With more such threads than entries nothing changes:
/// STATUS_BUFFER_TOO_SMALL, and ThreadDataCount says how many are needed.
fn tls_information(p: &Arc<Process>, buf: u64, len: u32) -> SysResult {
    use opos_winabi::teb::THREAD_LOCAL_STORAGE_POINTER as VECTOR;
    if len < 16 {
        return Err(INFO_LENGTH_MISMATCH);
    }
    let (flags, op, count, index) = (read::<u32>(buf)?, read::<u32>(buf + 4)?, read::<u32>(buf + 8)?, read::<u32>(buf + 12)?);
    if flags != 0 || op > 1 {
        return Err(INVALID_PARAMETER);
    }
    if u64::from(len) < 16 + 32 * u64::from(count) {
        return Err(INFO_LENGTH_MISMATCH);
    }
    crate::proc::with_tebs(p, |tebs| {
        let mut targets = Vec::new();
        for &(tid, teb) in tebs {
            let v = read::<u64>(teb + VECTOR as u64)?;
            if v != 0 {
                targets.push((tid, teb, v));
            }
        }
        if targets.len() > count as usize {
            write::<u32>(buf + 8, targets.len() as u32)?;
            return Err(BUFFER_TOO_SMALL);
        }
        for (i, &(tid, teb, vector)) in targets.iter().enumerate() {
            let e = buf + 16 + 32 * i as u64;
            let new = read::<u64>(e + 8)?;
            let old = if op == 1 {
                for k in 0..u64::from(index) {
                    write::<u64>(new + 8 * k, read::<u64>(vector + 8 * k)?)?;
                }
                write::<u64>(teb + VECTOR as u64, new)?;
                vector
            } else {
                let at = vector + 8 * u64::from(index);
                let prev = read::<u64>(at)?;
                write::<u64>(at, new)?;
                prev
            };
            write::<u32>(e, 1)?;
            write::<u64>(e + 16, old)?;
            write::<u64>(e + 24, tid)?;
        }
        for i in targets.len()..count as usize {
            write::<u32>(buf + 16 + 32 * i as u64, 0)?;
        }
        Ok(SUCCESS)
    })
}

const PROCESS_VM_COUNTERS: u32 = 3;
const PROCESS_TIMES: u32 = 4;
const PROCESS_HANDLE_COUNT: u32 = 20;
const PROCESS_IMAGE_FILE_NAME: u32 = 27;
const PROCESS_IMAGE_INFORMATION: u32 = 37;
const PROCESS_IMAGE_FILE_NAME_WIN32: u32 = 43;

/// TSC ticks to 100 ns units (FILETIME's).
pub fn ticks_100ns(ticks: u64) -> u64 {
    crate::time::ticks_to_ns(ticks) / 100
}

/// Writes `data` (all of it) and its length, or fails with
/// STATUS_INFO_LENGTH_MISMATCH when `len` is not one of the sizes `fits`
/// accepts (the out length untouched, as Windows leaves it).
fn reply(buf: u64, len: u32, out_len: u64, data: &[u8]) -> SysResult {
    uaccess::copy_to_user(buf, &data[..(len as usize).min(data.len())])?;
    if out_len != 0 {
        write::<u32>(out_len, (len as usize).min(data.len()) as u32)?;
    }
    Ok(SUCCESS)
}

/// A UNICODE_STRING followed by its text and a NUL, its buffer pointing
/// after it (ProcessImageFileName*'s layout); needs 16 + 2 (n + 1) bytes,
/// else STATUS_INFO_LENGTH_MISMATCH with the length needed.
fn reply_string(buf: u64, len: u32, out_len: u64, text: &str) -> SysResult {
    let units: Vec<u16> = text.encode_utf16().collect();
    let need = 16 + 2 * (units.len() + 1);
    if (len as usize) < need {
        if out_len != 0 {
            write::<u32>(out_len, need as u32)?;
        }
        return Err(INFO_LENGTH_MISMATCH);
    }
    let mut b = alloc::vec![0u8; need];
    let n = (units.len() * 2) as u16;
    b[0..2].copy_from_slice(&n.to_le_bytes());
    b[2..4].copy_from_slice(&(n + 2).to_le_bytes());
    b[8..16].copy_from_slice(&buf.wrapping_add(16).to_le_bytes());
    for (i, u) in units.iter().enumerate() {
        b[16 + 2 * i..18 + 2 * i].copy_from_slice(&u.to_le_bytes());
    }
    reply(buf, len, out_len, &b)
}

/// A Win32 path `X:\rest` as the kernel's device path
/// (`\Device\HarddiskVolumeN\rest`, N counting drives from A).
pub fn native_path(win32: &str) -> String {
    let b = win32.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        let n = b[0].to_ascii_uppercase() - b'A' + 1;
        alloc::format!("\\Device\\HarddiskVolume{n}{}", &win32[2..])
    } else {
        String::from(win32)
    }
}

/// The rights a process handle asked for `access` grants: the generic
/// ones mapped as Windows maps them for processes (OpenProcess,
/// DuplicateHandle).
pub(super) fn process_access(access: u32) -> u32 {
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const GENERIC_EXECUTE: u32 = 0x2000_0000;
    const GENERIC_ALL: u32 = 0x1000_0000;
    const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
    const PROCESS_ALL_ACCESS: u32 = 0x001F_FFFF;
    let mut granted = access & 0x01FF_FFFF & !MAXIMUM_ALLOWED;
    if access & GENERIC_READ != 0 {
        granted |= 0x0002_0410;
    }
    if access & GENERIC_WRITE != 0 {
        granted |= 0x0002_0BEB;
    }
    if access & GENERIC_EXECUTE != 0 {
        granted |= 0x0012_1000;
    }
    if access & (GENERIC_ALL | MAXIMUM_ALLOWED) != 0 {
        granted |= PROCESS_ALL_ACCESS;
    }
    if granted & super::PROCESS_QUERY_INFORMATION != 0 {
        granted |= super::PROCESS_QUERY_LIMITED_INFORMATION;
    }
    granted
}

/// NtOpenProcess(out handle, access, object attributes* or 0, CLIENT_ID*).
pub fn open_process(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    const OBJ_INHERIT: u32 = 2;
    let (out, access, oa, cid) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)?);
    write::<u64>(out, 0)?;
    let inherit = oa != 0 && read::<u32>(oa + 0x18)? & OBJ_INHERIT != 0;
    if cid == 0 {
        return Err(INVALID_PARAMETER);
    }
    let pid = read::<u64>(cid)?;
    let granted = process_access(access);
    let q = match pid {
        0 => return Err(INVALID_CID),
        // The System process: not for programs.
        4 => return Err(ACCESS_DENIED),
        _ => proc::find_any(pid).ok_or(INVALID_CID)?,
    };
    if granted == 0 {
        return Err(ACCESS_DENIED);
    }
    let r = p.handles.lock().insert_access(Object::Process(q), if inherit { crate::proc::handle::INHERIT } else { 0 }, granted);
    let h = r.map_err(|(e, o)| {
        drop(o);
        e
    })?;
    if let Err(e) = write(out, h) {
        let o = p.handles.lock().remove(h);
        drop(o);
        return Err(e);
    }
    Ok(SUCCESS)
}

pub fn query_information_process(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, class, buf, len, out_len) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32, arg(f, 4)?);
    let q = super::process_with(p, h, super::PROCESS_QUERY_ANY)?;
    match class {
        PROCESS_TIMES => {
            if len != 32 {
                return Err(INFO_LENGTH_MISMATCH);
            }
            let t = q.times();
            let mut b = [0u8; 32];
            b[0..8].copy_from_slice(&q.created.to_le_bytes());
            b[8..16].copy_from_slice(&q.exit_time.load(core::sync::atomic::Ordering::Relaxed).to_le_bytes());
            b[16..24].copy_from_slice(&ticks_100ns(t.kernel).to_le_bytes());
            b[24..32].copy_from_slice(&ticks_100ns(t.user).to_le_bytes());
            return reply(buf, len, out_len, &b);
        }
        PROCESS_VM_COUNTERS => {
            // VM_COUNTERS, VM_COUNTERS_EX (PrivateUsage) and _EX2
            // (PrivateWorkingSetSize, SharedCommitUsage), by exact size.
            if !matches!(len, 88 | 96 | 112) {
                return Err(INFO_LENGTH_MISMATCH);
            }
            let c = q.aspace.counters();
            let mut b = [0u8; 112];
            let mut put = |at: usize, v: u64| b[at..at + 8].copy_from_slice(&v.to_le_bytes());
            put(0, c.peak_virtual_size);
            put(8, c.virtual_size);
            put(16, c.faults.min(u64::from(u32::MAX)));
            put(24, c.peak_working_set);
            put(32, c.working_set);
            put(72, c.commit);
            put(80, c.peak_commit);
            put(88, c.commit);
            put(96, c.private_working_set);
            return reply(buf, len, out_len, &b);
        }
        // PROCESS_HANDLE_INFORMATION: the count, or with it the highest there
        // was, which is not kept (the count again).
        PROCESS_HANDLE_COUNT => {
            if !matches!(len, 4 | 8) {
                return Err(INFO_LENGTH_MISMATCH);
            }
            let n = (q.handles.lock().len() as u32).to_le_bytes();
            uaccess::copy_to_user(buf, &[n, n].as_flattened()[..len as usize])?;
            if out_len != 0 {
                write::<u32>(out_len, 4)?;
            }
            return Ok(SUCCESS);
        }
        PROCESS_PRIORITY_CLASS => {
            if len != 2 {
                return Err(INFO_LENGTH_MISMATCH);
            }
            return reply(buf, len, out_len, &[0, q.priority_class()]);
        }
        PROCESS_PRIORITY_BOOST => {
            if len != 4 {
                return Err(INFO_LENGTH_MISMATCH);
            }
            if buf % 4 != 0 {
                return Err(DATATYPE_MISALIGNMENT);
            }
            return reply(buf, len, out_len, &u32::from(q.no_boost()).to_le_bytes());
        }
        PROCESS_IMAGE_FILE_NAME_WIN32 => return reply_string(buf, len, out_len, &q.image_path()),
        // SECTION_IMAGE_INFORMATION: exactly its size, 4-aligned (as
        // measured on Windows, procimage.c).
        PROCESS_IMAGE_INFORMATION => {
            if len != 0x40 {
                return Err(INFO_LENGTH_MISMATCH);
            }
            if buf % 4 != 0 {
                return Err(DATATYPE_MISALIGNMENT);
            }
            return reply(buf, len, out_len, &q.image.info);
        }
        PROCESS_IMAGE_FILE_NAME => return reply_string(buf, len, out_len, &native_path(&q.image_path())),
        _ => {}
    }
    if class == PROCESS_DEFAULT_HARD_ERROR_MODE {
        if len != 4 {
            return Err(INFO_LENGTH_MISMATCH);
        }
        write::<u32>(buf, q.hard_error_mode.load(core::sync::atomic::Ordering::Relaxed))?;
        if out_len != 0 {
            write::<u32>(out_len, 4)?;
        }
        return Ok(SUCCESS);
    }
    if class != 0 {
        return Err(INVALID_INFO_CLASS);
    }
    const SIZE: u32 = 48;
    if len < SIZE {
        return Err(INFO_LENGTH_MISMATCH);
    }
    let cpus = crate::percpu::online().count() as u32;
    let mut b = [0u8; SIZE as usize];
    b[0..4].copy_from_slice(&q.exit_status().to_le_bytes());
    b[8..16].copy_from_slice(&q.peb.to_le_bytes());
    let affinity: u64 = if cpus >= 64 { u64::MAX } else { (1u64 << cpus) - 1 };
    b[16..24].copy_from_slice(&affinity.to_le_bytes());
    b[24..28].copy_from_slice(&i32::from(q.base_priority()).to_le_bytes());
    b[32..40].copy_from_slice(&q.pid.to_le_bytes());
    b[40..48].copy_from_slice(&q.parent.to_le_bytes());
    uaccess::copy_to_user(buf, &b)?;
    if out_len != 0 {
        write::<u32>(out_len, SIZE)?;
    }
    Ok(SUCCESS)
}
