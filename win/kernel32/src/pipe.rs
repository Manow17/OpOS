//! Pipes: `CreatePipe`, `CreateNamedPipeW`/`A`, `ConnectNamedPipe`,
//! `DisconnectNamedPipe`, `WaitNamedPipeW`/`A`, `PeekNamedPipe`,
//! `TransactNamedPipe`, `CallNamedPipeW`/`A`, `GetNamedPipeInfo`,
//! `GetNamedPipeHandleStateW`/`A` and `SetNamedPipeHandleState`. Clients
//! open `\\.\pipe\name` with CreateFile; reads and writes are ReadFile and
//! WriteFile (see [`crate::io`]).

use crate::error::{SetLastError, fail};
use crate::file::{SecurityAttributes, ansi_arg, std_handle, wide_z};
use crate::io::{Overlapped, nt_error, overlapped_result, wait_pending};
use crate::nt::{self, IoStatus, NtClose, ObjectAttributes, UnicodeString};
use alloc::vec::Vec;

const FSCTL_PIPE_DISCONNECT: u32 = 0x0011_0004;
const FSCTL_PIPE_LISTEN: u32 = 0x0011_0008;
const FSCTL_PIPE_PEEK: u32 = 0x0011_400C;
const FSCTL_PIPE_TRANSCEIVE: u32 = 0x0011_C017;
const FSCTL_PIPE_WAIT: u32 = 0x0011_0018;
const STATUS_PENDING: i32 = 0x103;
const STATUS_BUFFER_OVERFLOW: i32 = 0x8000_0005u32 as i32;
const INVALID_HANDLE_VALUE: usize = usize::MAX;
const ERROR_ALREADY_EXISTS: u32 = 183;
const ERROR_BAD_PATHNAME: u32 = 161;
const ERROR_PATH_NOT_FOUND: u32 = 3;
const ERROR_PIPE_BUSY: u32 = 231;

const PIPE_ACCESS_INBOUND: u32 = 1;
const PIPE_ACCESS_OUTBOUND: u32 = 2;
const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
const FILE_FLAG_WRITE_THROUGH: u32 = 0x8000_0000;
const PIPE_NOWAIT: u32 = 1;
const PIPE_READMODE_MESSAGE: u32 = 2;
const PIPE_TYPE_MESSAGE: u32 = 4;
const PIPE_REJECT_REMOTE_CLIENTS: u32 = 8;
const PIPE_UNLIMITED_INSTANCES: u32 = 255;
const PIPE_SERVER_END: u32 = 1;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const SYNCHRONIZE: u32 = 0x0010_0000;
const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x20;
/// FilePipeInformation and FilePipeLocalInformation.
const FILE_PIPE_INFORMATION: u32 = 23;
const FILE_PIPE_LOCAL_INFORMATION: u32 = 24;

/// The pipe name in `\\.\pipe\name` (also `\\?\pipe\name`), any case.
fn pipe_part(name: &[u16]) -> Option<&[u16]> {
    const PREFIX: &[u8] = b"\\\\.\\pipe\\";
    if name.len() < PREFIX.len() {
        return None;
    }
    let ok = name.iter().zip(PREFIX).enumerate().all(|(i, (&c, &p))| match i {
        2 => c == u16::from(b'.') || c == u16::from(b'?'),
        _ => c < 128 && (c as u8).eq_ignore_ascii_case(&p),
    });
    ok.then(|| &name[PREFIX.len()..])
}

/// `\??\pipe\` and `rest`, as an NT path.
fn nt_pipe_path(rest: &[u16]) -> Vec<u16> {
    let mut v: Vec<u16> = "\\??\\pipe\\".encode_utf16().collect();
    v.extend_from_slice(rest);
    v
}

/// Opens `path` (an NT path) for NtCreateNamedPipeFile or the root.
fn attributes(us: &UnicodeString, inherit: bool) -> ObjectAttributes {
    ObjectAttributes::new(us, inherit)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePipe(read: *mut usize, write: *mut usize, sa: *const SecurityAttributes, size: u32) -> i32 {
    // SAFETY: the caller's optional SECURITY_ATTRIBUTES.
    let inherit = !sa.is_null() && unsafe { (*sa).inherit } != 0;
    let (mut r, mut w) = (0, 0);
    // SAFETY: valid out pointers.
    let s = unsafe { nt::OpCreatePipe(&mut r, &mut w, size, if inherit { 2 } else { 0 }) };
    if s < 0 {
        return fail(s);
    }
    // SAFETY: the caller's out pointers.
    unsafe {
        read.write(r);
        write.write(w);
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateNamedPipeW(
    name: *const u16,
    open_mode: u32,
    pipe_mode: u32,
    max_instances: u32,
    out_size: u32,
    in_size: u32,
    timeout_ms: u32,
    sa: *const SecurityAttributes,
) -> usize {
    let bad = || {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        INVALID_HANDLE_VALUE
    };
    let Some(rest) = pipe_part(wide_z(name)) else {
        SetLastError(ERROR_PATH_NOT_FOUND);
        return INVALID_HANDLE_VALUE;
    };
    if max_instances == 0 || max_instances > PIPE_UNLIMITED_INSTANCES || pipe_mode & !(PIPE_NOWAIT | PIPE_READMODE_MESSAGE | PIPE_TYPE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS) != 0 {
        return bad();
    }
    let mut access = SYNCHRONIZE | (open_mode & 0x010C_0000); // WRITE_DAC, WRITE_OWNER, ACCESS_SYSTEM_SECURITY
    if open_mode & PIPE_ACCESS_INBOUND != 0 {
        access |= GENERIC_READ;
    }
    if open_mode & PIPE_ACCESS_OUTBOUND != 0 {
        access |= GENERIC_WRITE;
    }
    let mut options = 0;
    if open_mode & FILE_FLAG_OVERLAPPED == 0 {
        options |= FILE_SYNCHRONOUS_IO_NONALERT;
    }
    if open_mode & FILE_FLAG_WRITE_THROUGH != 0 {
        options |= 0x2;
    }
    // FILE_CREATE (the first instance only) or FILE_OPEN_IF.
    let disposition = if open_mode & FILE_FLAG_FIRST_PIPE_INSTANCE != 0 { 2 } else { 3 };
    let max = if max_instances == PIPE_UNLIMITED_INSTANCES { u32::MAX } else { max_instances };
    // A default of 0 is 50 ms.
    let timeout: i64 = -(i64::from(if timeout_ms == 0 { 50 } else { timeout_ms }) * 10_000);
    let path = nt_pipe_path(rest);
    let us = UnicodeString { length: (path.len() * 2) as u16, maximum: (path.len() * 2) as u16, buffer: path.as_ptr() };
    // SAFETY: the caller's optional SECURITY_ATTRIBUTES.
    let inherit = !sa.is_null() && unsafe { (*sa).inherit } != 0;
    let oa = attributes(&us, inherit);
    let (mut h, mut iosb) = (0usize, IoStatus::default());
    // SAFETY: valid pointers.
    let s = unsafe {
        nt::NtCreateNamedPipeFile(
            &mut h,
            access,
            &oa,
            &mut iosb,
            3,
            disposition,
            options,
            u32::from(pipe_mode & PIPE_TYPE_MESSAGE != 0),
            u32::from(pipe_mode & PIPE_READMODE_MESSAGE != 0),
            u32::from(pipe_mode & PIPE_NOWAIT != 0),
            max,
            in_size,
            out_size,
            &timeout,
        )
    };
    if s < 0 {
        fail(s);
        return INVALID_HANDLE_VALUE;
    }
    // FILE_OPENED: another instance of an existing pipe.
    SetLastError(if iosb.information == 1 { ERROR_ALREADY_EXISTS } else { 0 });
    h
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateNamedPipeA(
    name: *const u8,
    open_mode: u32,
    pipe_mode: u32,
    max_instances: u32,
    out_size: u32,
    in_size: u32,
    timeout_ms: u32,
    sa: *const SecurityAttributes,
) -> usize {
    let w = ansi_arg(name);
    // SAFETY: forwarded.
    unsafe { CreateNamedPipeW(w.as_ptr(), open_mode, pipe_mode, max_instances, out_size, in_size, timeout_ms, sa) }
}

/// A named-pipe control request: overlapped through `ov`, or waited for.
///
/// # Safety
/// The buffers are valid for their lengths; `ov` is NULL or the caller's
/// OVERLAPPED; `n` is NULL or writable.
unsafe fn control(h: usize, code: u32, input: *const u8, in_len: u32, output: *mut u8, out_len: u32, n: *mut u32, ov: *mut Overlapped) -> i32 {
    if !n.is_null() {
        // SAFETY: as documented.
        unsafe { n.write(0) };
    }
    if !ov.is_null() {
        // SAFETY: as documented.
        unsafe {
            (*ov).status.status = STATUS_PENDING as usize;
            let context = if (*ov).event & 1 != 0 { 0 } else { ov as usize };
            let s = nt::NtFsControlFile(h, (*ov).event, 0, context, &mut (*ov).status, code, input, in_len, output, out_len);
            return overlapped_result(s, ov, n);
        }
    }
    let mut iosb = IoStatus::default();
    // SAFETY: as documented.
    let s = unsafe { nt::NtFsControlFile(h, 0, 0, 0, &mut iosb, code, input, in_len, output, out_len) };
    let s = wait_pending(h, s, &iosb);
    if nt_error(s) {
        return fail(s);
    }
    if !n.is_null() {
        // SAFETY: as documented.
        unsafe { n.write(iosb.information as u32) };
    }
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConnectNamedPipe(h: usize, ov: *mut Overlapped) -> i32 {
    // SAFETY: no buffers; the caller's OVERLAPPED.
    unsafe { control(h, FSCTL_PIPE_LISTEN, core::ptr::null(), 0, core::ptr::null_mut(), 0, core::ptr::null_mut(), ov) }
}

#[unsafe(no_mangle)]
pub extern "system" fn DisconnectNamedPipe(h: usize) -> i32 {
    // SAFETY: no buffers.
    unsafe { control(h, FSCTL_PIPE_DISCONNECT, core::ptr::null(), 0, core::ptr::null_mut(), 0, core::ptr::null_mut(), core::ptr::null_mut()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TransactNamedPipe(h: usize, input: *const u8, in_len: u32, output: *mut u8, out_len: u32, read: *mut u32, ov: *mut Overlapped) -> i32 {
    // SAFETY: the caller's buffers and OVERLAPPED.
    unsafe { control(h, FSCTL_PIPE_TRANSCEIVE, input, in_len, output, out_len, read, ov) }
}

#[unsafe(no_mangle)]
pub extern "system" fn WaitNamedPipeW(name: *const u16, ms: u32) -> i32 {
    let Some(rest) = pipe_part(wide_z(name)) else {
        SetLastError(ERROR_BAD_PATHNAME);
        return 0;
    };
    // The pipe file system's root, which takes FSCTL_PIPE_WAIT.
    let root: Vec<u16> = nt_pipe_path(&[]);
    let us = UnicodeString { length: (root.len() * 2) as u16, maximum: (root.len() * 2) as u16, buffer: root.as_ptr() };
    let oa = attributes(&us, false);
    let (mut h, mut iosb) = (0usize, IoStatus::default());
    // SAFETY: valid pointers; FILE_OPEN, synchronous.
    let s = unsafe { nt::NtCreateFile(&mut h, SYNCHRONIZE | 0x80, &oa, &mut iosb, core::ptr::null(), 0, 3, 1, FILE_SYNCHRONOUS_IO_NONALERT, 0, 0) };
    if s < 0 {
        return fail(s);
    }
    // FILE_PIPE_WAIT_FOR_BUFFER: timeout, name length, timeout given, name.
    let (timeout, given): (i64, u8) = match ms {
        0 => (0, 0),             // NMPWAIT_USE_DEFAULT_WAIT
        u32::MAX => (i64::MIN, 1), // NMPWAIT_WAIT_FOREVER
        ms => (-(i64::from(ms) * 10_000), 1),
    };
    let mut b = Vec::with_capacity(14 + rest.len() * 2);
    b.extend_from_slice(&timeout.to_le_bytes());
    b.extend_from_slice(&((rest.len() * 2) as u32).to_le_bytes());
    b.push(given);
    b.push(0);
    for c in rest {
        b.extend_from_slice(&c.to_le_bytes());
    }
    // SAFETY: a valid request buffer.
    let s = unsafe { nt::NtFsControlFile(h, 0, 0, 0, &mut iosb, FSCTL_PIPE_WAIT, b.as_ptr(), b.len() as u32, core::ptr::null_mut(), 0) };
    // SAFETY: the handle opened above.
    unsafe { NtClose(h) };
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub extern "system" fn WaitNamedPipeA(name: *const u8, ms: u32) -> i32 {
    WaitNamedPipeW(ansi_arg(name).as_ptr(), ms)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PeekNamedPipe(h: usize, buf: *mut u8, size: u32, read: *mut u32, available: *mut u32, left: *mut u32) -> i32 {
    // FILE_PIPE_PEEK_BUFFER: state, available, messages, message length,
    // then the data.
    let want = if buf.is_null() { 0 } else { size as usize };
    let mut out = alloc::vec![0u8; 16 + want];
    let mut iosb = IoStatus::default();
    // SAFETY: valid buffers.
    let s = unsafe { nt::NtFsControlFile(std_handle(h), 0, 0, 0, &mut iosb, FSCTL_PIPE_PEEK, core::ptr::null(), 0, out.as_mut_ptr(), out.len() as u32) };
    // STATUS_BUFFER_OVERFLOW: more is buffered than was asked for.
    if s < 0 && s != STATUS_BUFFER_OVERFLOW {
        return fail(s);
    }
    let n = iosb.information.saturating_sub(16).min(want);
    let avail = u32::from_le_bytes(out[4..8].try_into().unwrap());
    let length = u32::from_le_bytes(out[12..16].try_into().unwrap());
    // SAFETY: the caller's buffers.
    unsafe {
        if n > 0 {
            core::ptr::copy_nonoverlapping(out.as_ptr().add(16), buf, n);
        }
        if !read.is_null() {
            read.write(n as u32);
        }
        if !available.is_null() {
            available.write(avail);
        }
        if !left.is_null() {
            // Message length minus bytes read, as Windows computes it even
            // for byte pipes (whose message length is 0).
            left.write(length.wrapping_sub(n as u32));
        }
    }
    1
}

/// FilePipeLocalInformation's ten fields.
fn local_information(h: usize) -> Result<[u32; 10], i32> {
    let mut b = [0u8; 40];
    let mut iosb = IoStatus::default();
    // SAFETY: a 40-byte buffer.
    let s = unsafe { nt::NtQueryInformationFile(std_handle(h), &mut iosb, b.as_mut_ptr(), 40, FILE_PIPE_LOCAL_INFORMATION) };
    if s < 0 {
        return Err(s);
    }
    let mut v = [0u32; 10];
    for (i, f) in v.iter_mut().enumerate() {
        *f = u32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap());
    }
    Ok(v)
}

/// FilePipeInformation: (read mode, completion mode).
fn pipe_information(h: usize) -> Result<(u32, u32), i32> {
    let mut b = [0u8; 8];
    let mut iosb = IoStatus::default();
    // SAFETY: an 8-byte buffer.
    let s = unsafe { nt::NtQueryInformationFile(std_handle(h), &mut iosb, b.as_mut_ptr(), 8, FILE_PIPE_INFORMATION) };
    if s < 0 {
        return Err(s);
    }
    Ok((u32::from_le_bytes(b[..4].try_into().unwrap()), u32::from_le_bytes(b[4..].try_into().unwrap())))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedPipeInfo(h: usize, flags: *mut u32, out_size: *mut u32, in_size: *mut u32, max_instances: *mut u32) -> i32 {
    let v = match local_information(h) {
        Ok(v) => v,
        Err(s) => return fail(s),
    };
    let [kind, _config, max, _current, inbound, _readable, outbound, _room, _state, end] = v;
    // SAFETY: the caller's optional out pointers.
    unsafe {
        if !flags.is_null() {
            flags.write(if end == 1 { PIPE_SERVER_END } else { 0 } | if kind == 1 { PIPE_TYPE_MESSAGE } else { 0 });
        }
        if !out_size.is_null() {
            out_size.write(outbound);
        }
        if !in_size.is_null() {
            in_size.write(inbound);
        }
        if !max_instances.is_null() {
            max_instances.write(if max == u32::MAX { PIPE_UNLIMITED_INSTANCES } else { max });
        }
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedPipeHandleStateW(
    h: usize,
    state: *mut u32,
    instances: *mut u32,
    max_collection: *mut u32,
    collect_timeout: *mut u32,
    user: *mut u16,
    user_size: u32,
) -> i32 {
    let _ = (user, user_size);
    if !state.is_null() {
        let (read_mode, completion) = match pipe_information(h) {
            Ok(v) => v,
            Err(s) => return fail(s),
        };
        // SAFETY: the caller's out pointer.
        unsafe { state.write(if read_mode == 1 { PIPE_READMODE_MESSAGE } else { 0 } | if completion == 1 { PIPE_NOWAIT } else { 0 }) };
    }
    if !instances.is_null() {
        match local_information(h) {
            // SAFETY: the caller's out pointer.
            Ok(v) => unsafe { instances.write(v[3]) },
            Err(s) => return fail(s),
        }
    }
    // Collection settings are for pipes to other computers.
    // SAFETY: the caller's optional out pointers.
    unsafe {
        if !max_collection.is_null() {
            max_collection.write(0);
        }
        if !collect_timeout.is_null() {
            collect_timeout.write(0);
        }
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedPipeHandleStateA(
    h: usize,
    state: *mut u32,
    instances: *mut u32,
    max_collection: *mut u32,
    collect_timeout: *mut u32,
    user: *mut u8,
    user_size: u32,
) -> i32 {
    let _ = (user, user_size);
    // SAFETY: forwarded (no user name is returned).
    unsafe { GetNamedPipeHandleStateW(h, state, instances, max_collection, collect_timeout, core::ptr::null_mut(), 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetNamedPipeHandleState(h: usize, mode: *const u32, max_collection: *const u32, collect_timeout: *const u32) -> i32 {
    // Collection settings are for pipes to other computers.
    if !max_collection.is_null() || !collect_timeout.is_null() {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    if mode.is_null() {
        return 1;
    }
    // SAFETY: the caller's mode.
    let m = unsafe { mode.read() };
    if m & !(PIPE_NOWAIT | PIPE_READMODE_MESSAGE) != 0 {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    let info = [u32::from(m & PIPE_READMODE_MESSAGE != 0), u32::from(m & PIPE_NOWAIT != 0)];
    let mut iosb = IoStatus::default();
    // SAFETY: an 8-byte FILE_PIPE_INFORMATION.
    let s = unsafe { nt::NtSetInformationFile(std_handle(h), &mut iosb, info.as_ptr().cast(), 8, FILE_PIPE_INFORMATION) };
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CallNamedPipeW(name: *const u16, input: *const u8, in_len: u32, output: *mut u8, out_len: u32, read: *mut u32, ms: u32) -> i32 {
    let mut tries = 0;
    let h = loop {
        // SAFETY: the caller's name; OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL.
        let h = unsafe { crate::file::CreateFileW(name, GENERIC_READ | GENERIC_WRITE, 0, core::ptr::null(), 3, 0x80, 0) };
        if h != INVALID_HANDLE_VALUE {
            break h;
        }
        tries += 1;
        if crate::error::GetLastError() != ERROR_PIPE_BUSY || tries > 2 || WaitNamedPipeW(name, ms) == 0 {
            return 0;
        }
    };
    let mode = PIPE_READMODE_MESSAGE;
    // SAFETY: a valid mode.
    let mut ok = unsafe { SetNamedPipeHandleState(h, &mode, core::ptr::null(), core::ptr::null()) };
    if ok != 0 {
        // SAFETY: the caller's buffers.
        ok = unsafe { TransactNamedPipe(h, input, in_len, output, out_len, read, core::ptr::null_mut()) };
    }
    let e = crate::error::GetLastError();
    // SAFETY: the handle opened above.
    unsafe { NtClose(h) };
    SetLastError(e);
    ok
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CallNamedPipeA(name: *const u8, input: *const u8, in_len: u32, output: *mut u8, out_len: u32, read: *mut u32, ms: u32) -> i32 {
    let w = ansi_arg(name);
    // SAFETY: forwarded.
    unsafe { CallNamedPipeW(w.as_ptr(), input, in_len, output, out_len, read, ms) }
}
