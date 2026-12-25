//! Reading and writing handles, synchronously and overlapped: `ReadFile`,
//! `WriteFile`, `ReadFileEx`, `WriteFileEx` (completion routines, run as
//! APCs), `GetOverlappedResult(Ex)`, `CancelIo(Ex)`, I/O completion ports
//! (`CreateIoCompletionPort`, `GetQueuedCompletionStatus(Ex)`,
//! `PostQueuedCompletionStatus`) and `SetFileCompletionNotificationModes`.
//!
//! An OVERLAPPED starts with an IO_STATUS_BLOCK (Internal: the status,
//! STATUS_PENDING while the I/O runs; InternalHigh: the bytes moved), which
//! the kernel fills in when the I/O completes. With an OVERLAPPED, ReadFile
//! and WriteFile return TRUE for a success, FALSE with ERROR_IO_PENDING
//! while the I/O runs (the result is then in the OVERLAPPED), else FALSE
//! with the error.

use crate::error::{SetLastError, fail, from_status};
use crate::file::std_handle;
use crate::nt::{self, IoStatus, NtClose, NtReadFile, NtWriteFile};

const STATUS_PENDING: i32 = 0x103;
const STATUS_TIMEOUT: i32 = 0x102;
const STATUS_USER_APC: i32 = 0xC0;
const STATUS_ABANDONED_WAIT_0: i32 = 0x80;
const STATUS_END_OF_FILE: i32 = 0xC000_0011u32 as i32;
const ERROR_IO_PENDING: u32 = 997;
const ERROR_IO_INCOMPLETE: u32 = 996;
const WAIT_TIMEOUT: u32 = 258;
const WAIT_IO_COMPLETION: u32 = 192;
const ERROR_ABANDONED_WAIT_0: u32 = 735;
const INVALID_HANDLE_VALUE: usize = usize::MAX;

/// OVERLAPPED: Internal and InternalHigh (an IO_STATUS_BLOCK), the
/// offset, the event.
#[repr(C)]
pub struct Overlapped {
    pub status: IoStatus,
    pub offset: u32,
    pub offset_high: u32,
    pub event: usize,
}

/// An NTSTATUS of the error severity.
pub fn nt_error(s: i32) -> bool {
    (s as u32) >> 30 == 3
}

/// The byte offset an OVERLAPPED gives.
///
/// # Safety
/// `ov` is the caller's OVERLAPPED.
unsafe fn offset_of(ov: *const Overlapped) -> i64 {
    // SAFETY: as documented.
    unsafe { (i64::from((*ov).offset_high) << 32) | i64::from((*ov).offset) }
}

/// The ApcContext of an overlapped call: the OVERLAPPED, or 0 (no
/// completion packet) when its event's low bit is set.
///
/// # Safety
/// `ov` is the caller's OVERLAPPED.
pub(crate) unsafe fn context_of(ov: *const Overlapped) -> usize {
    // SAFETY: as documented.
    if unsafe { (*ov).event } & 1 != 0 { 0 } else { ov as usize }
}

/// The end of an overlapped call that returned `s`: TRUE for a success
/// (with the bytes moved), ERROR_IO_PENDING for STATUS_PENDING, else the
/// status's error (also for a warning such as a message longer than the
/// buffer: ERROR_MORE_DATA).
///
/// # Safety
/// `ov` is the caller's OVERLAPPED; `n` is NULL or writable.
pub unsafe fn overlapped_result(s: i32, ov: *const Overlapped, n: *mut u32) -> i32 {
    if s == STATUS_PENDING {
        SetLastError(ERROR_IO_PENDING);
        return 0;
    }
    if s >= 0 {
        if !n.is_null() {
            // SAFETY: as documented; the status block was filled in.
            unsafe { n.write((*ov).status.information as u32) };
        }
        return 1;
    }
    fail(s)
}

/// Waits for the I/O a call without an OVERLAPPED started on a handle
/// opened for overlapped I/O (it returned STATUS_PENDING): the handle is
/// signaled when it completes. Returns its final status.
pub fn wait_pending(h: usize, s: i32, iosb: &IoStatus) -> i32 {
    if s != STATUS_PENDING {
        return s;
    }
    // SAFETY: the kernel checks the handle.
    let w = unsafe { nt::NtWaitForSingleObject(h, 0, core::ptr::null()) };
    // SAFETY: the kernel has written the status block by now.
    if w < 0 { w } else { unsafe { core::ptr::read_volatile(&iosb.status) as i32 } }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteFile(h: usize, buf: *const u8, len: u32, written: *mut u32, overlapped: *mut Overlapped) -> i32 {
    let h = std_handle(h);
    if !written.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { written.write(0) };
    }
    if !overlapped.is_null() {
        // SAFETY: the caller's OVERLAPPED and buffer of `len` bytes.
        unsafe {
            (*overlapped).status.status = STATUS_PENDING as usize;
            let offset = offset_of(overlapped);
            let s = NtWriteFile(h, (*overlapped).event, 0, context_of(overlapped), &mut (*overlapped).status, buf, len, &offset, 0);
            return overlapped_result(s, overlapped, written);
        }
    }
    let mut iosb = IoStatus::default();
    // SAFETY: the caller's buffer of `len` bytes.
    let s = unsafe { NtWriteFile(h, 0, 0, 0, &mut iosb, buf, len, core::ptr::null(), 0) };
    let s = wait_pending(h, s, &iosb);
    if nt_error(s) {
        return fail(s);
    }
    if !written.is_null() {
        // SAFETY: as above.
        unsafe { written.write(iosb.information as u32) };
    }
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadFile(h: usize, buf: *mut u8, len: u32, read: *mut u32, overlapped: *mut Overlapped) -> i32 {
    let h = std_handle(h);
    if !read.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { read.write(0) };
    }
    if !overlapped.is_null() {
        // SAFETY: the caller's OVERLAPPED and buffer of `len` bytes. At the
        // end of a file this is ERROR_HANDLE_EOF.
        unsafe {
            (*overlapped).status.status = STATUS_PENDING as usize;
            let offset = offset_of(overlapped);
            let s = NtReadFile(h, (*overlapped).event, 0, context_of(overlapped), &mut (*overlapped).status, buf, len, &offset, 0);
            return overlapped_result(s, overlapped, read);
        }
    }
    let mut iosb = IoStatus::default();
    // SAFETY: the caller's buffer of `len` bytes.
    let s = unsafe { NtReadFile(h, 0, 0, 0, &mut iosb, buf, len, core::ptr::null(), 0) };
    let s = wait_pending(h, s, &iosb);
    // The end of a file reads as zero bytes, successfully.
    if s == STATUS_END_OF_FILE {
        return 1;
    }
    if nt_error(s) {
        return fail(s);
    }
    if !read.is_null() {
        // SAFETY: as above; the status block was filled in (also for a
        // message longer than the buffer: ERROR_MORE_DATA, and the bytes).
        unsafe { read.write(iosb.information as u32) };
    }
    if s < 0 { fail(s) } else { 1 }
}

/// LPOVERLAPPED_COMPLETION_ROUTINE.
type CompletionRoutine = unsafe extern "system" fn(u32, u32, *mut Overlapped);

/// The APC routine of ReadFileEx, WriteFileEx and ReadDirectoryChangesW
/// (Windows' BasepIoCompletion): calls the caller's completion routine with the
/// error (0 unless the status is an error), the bytes moved and the
/// OVERLAPPED (whose first field is the status block).
pub(crate) unsafe extern "system" fn io_completion(routine: usize, iosb: *mut IoStatus, _reserved: usize) {
    // SAFETY: the kernel passes the status block it completed.
    let (status, n) = unsafe { ((*iosb).status as i32, (*iosb).information as u32) };
    let error = if nt_error(status) { from_status(status) } else { 0 };
    // SAFETY: the routine the caller gave ReadFileEx/WriteFileEx.
    unsafe {
        let f: CompletionRoutine = core::mem::transmute(routine);
        f(error, n, iosb.cast());
    }
}

/// The end of ReadFileEx/WriteFileEx: TRUE unless the I/O failed at once
/// (the completion routine runs at the thread's next alertable wait).
fn ex_result(s: i32) -> i32 {
    if nt_error(s) { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadFileEx(h: usize, buf: *mut u8, len: u32, overlapped: *mut Overlapped, routine: usize) -> i32 {
    // SAFETY: the caller's OVERLAPPED and buffer; the kernel calls
    // io_completion(routine, &overlapped.status, 0) as an APC.
    let s = unsafe {
        let offset = offset_of(overlapped);
        NtReadFile(std_handle(h), 0, io_completion as *const () as usize, routine, &mut (*overlapped).status, buf, len, &offset, 0)
    };
    ex_result(s)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteFileEx(h: usize, buf: *const u8, len: u32, overlapped: *mut Overlapped, routine: usize) -> i32 {
    // SAFETY: as in ReadFileEx.
    let s = unsafe {
        let offset = offset_of(overlapped);
        NtWriteFile(std_handle(h), 0, io_completion as *const () as usize, routine, &mut (*overlapped).status, buf, len, &offset, 0)
    };
    ex_result(s)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetOverlappedResultEx(h: usize, overlapped: *mut Overlapped, n: *mut u32, ms: u32, alertable: i32) -> i32 {
    // SAFETY: the caller's OVERLAPPED, which the kernel writes.
    let pending = unsafe { core::ptr::read_volatile(&(*overlapped).status.status) } == STATUS_PENDING as usize;
    // As on Windows, an alertable call with time to wait always waits (an
    // APC queued meanwhile ends it, even if the I/O is done), and the
    // status is not looked at again after the wait.
    if ms != 0 && (pending || alertable != 0) {
        // The OVERLAPPED's event, or the file handle itself: either is
        // signaled when the I/O completes.
        // SAFETY: the caller's OVERLAPPED.
        let event = unsafe { (*overlapped).event } & !1;
        let target = if event != 0 { event } else { h };
        match crate::child::WaitForSingleObjectEx(target, ms, alertable) {
            WAIT_TIMEOUT => {
                SetLastError(WAIT_TIMEOUT);
                return 0;
            }
            WAIT_IO_COMPLETION => {
                SetLastError(WAIT_IO_COMPLETION);
                return 0;
            }
            u32::MAX => return 0,
            _ => {}
        }
    } else if pending {
        SetLastError(ERROR_IO_INCOMPLETE);
        return 0;
    }
    // SAFETY: as above.
    let (s, info) = unsafe { ((*overlapped).status.status as i32, (*overlapped).status.information) };
    if !n.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { n.write(info as u32) };
    }
    if s >= 0 { 1 } else { fail(s) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetOverlappedResult(h: usize, overlapped: *mut Overlapped, n: *mut u32, wait: i32) -> i32 {
    // SAFETY: forwarded.
    unsafe { GetOverlappedResultEx(h, overlapped, n, if wait != 0 { u32::MAX } else { 0 }, 0) }
}

#[unsafe(no_mangle)]
pub extern "system" fn CancelIo(h: usize) -> i32 {
    let mut iosb = IoStatus::default();
    // SAFETY: valid status block.
    let s = unsafe { nt::NtCancelIoFile(std_handle(h), &mut iosb) };
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub extern "system" fn CancelIoEx(h: usize, overlapped: *mut Overlapped) -> i32 {
    let mut iosb = IoStatus::default();
    // SAFETY: valid status block; the OVERLAPPED is only compared.
    let s = unsafe { nt::NtCancelIoFileEx(std_handle(h), overlapped as usize, &mut iosb) };
    if s < 0 { fail(s) } else { 1 }
}

/// Ends what `thread` waits for on a file opened for synchronous I/O:
/// ERROR_NOT_FOUND if there is nothing (reading a console's input cannot be
/// ended).
#[unsafe(no_mangle)]
pub extern "system" fn CancelSynchronousIo(thread: usize) -> i32 {
    let mut iosb = IoStatus::default();
    // SAFETY: valid status block.
    let s = unsafe { nt::NtCancelSynchronousIoFile(thread, 0, &mut iosb) };
    if s < 0 { fail(s) } else { 1 }
}

/// Asks a device, or the file system for the FSCTL_ codes (device type 9).
/// OpOS knows the pipes' codes and a few on files; every other one is
/// ERROR_INVALID_FUNCTION or ERROR_INVALID_PARAMETER.
///
/// # Safety
/// The buffers have the sizes given; `returned` is null or writable;
/// `overlapped` is null or an OVERLAPPED that stays until the end.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeviceIoControl(device: usize, code: u32, input: *const u8, input_size: u32, output: *mut u8, output_size: u32, returned: *mut u32, overlapped: *mut Overlapped) -> i32 {
    const FILE_DEVICE_FILE_SYSTEM: u32 = 9;
    let device = std_handle(device);
    let ask = |event: usize, context: usize, iosb: *mut IoStatus| {
        // SAFETY: the caller's contract.
        unsafe {
            if code >> 16 == FILE_DEVICE_FILE_SYSTEM {
                nt::NtFsControlFile(device, event, 0, context, iosb, code, input, input_size, output, output_size)
            } else {
                nt::NtDeviceIoControlFile(device, event, 0, context, iosb, code, input, input_size, output, output_size)
            }
        }
    };
    if !overlapped.is_null() {
        // SAFETY: the caller's OVERLAPPED.
        unsafe {
            (*overlapped).status.status = STATUS_PENDING as usize;
            let s = ask((*overlapped).event, context_of(overlapped), &mut (*overlapped).status);
            return overlapped_result(s, overlapped, returned);
        }
    }
    let mut iosb = IoStatus::default();
    let s = ask(0, 0, &mut iosb);
    let s = wait_pending(device, s, &iosb);
    if !nt_error(s) && !returned.is_null() {
        // SAFETY: the caller's out pointer. (A reply that was cut counts too.)
        unsafe { returned.write(iosb.information as u32) };
    }
    if s < 0 { fail(s) } else { 1 }
}

// ---------------------------------------------------------- ports ----

/// FileCompletionInformation and FileIoCompletionNotificationInformation.
const FILE_COMPLETION_INFORMATION: u32 = 30;
const FILE_IO_COMPLETION_NOTIFICATION_INFORMATION: u32 = 41;

fn new_port() -> Option<usize> {
    let mut h = 0usize;
    // SAFETY: valid out pointer; IO_COMPLETION_ALL_ACCESS.
    let s = unsafe { nt::NtCreateIoCompletion(&mut h, 0x001F_0003, core::ptr::null(), 0) };
    if s < 0 {
        fail(s);
        return None;
    }
    Some(h)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateIoCompletionPort(file: usize, existing: usize, key: usize, _threads: u32) -> usize {
    if file == INVALID_HANDLE_VALUE {
        if existing != 0 {
            SetLastError(crate::error::ERROR_INVALID_PARAMETER);
            return 0;
        }
        return new_port().unwrap_or(0);
    }
    let port = if existing != 0 {
        existing
    } else {
        match new_port() {
            Some(p) => p,
            None => return 0,
        }
    };
    let info = [port, key];
    let mut iosb = IoStatus::default();
    // SAFETY: a 16-byte FILE_COMPLETION_INFORMATION.
    let s = unsafe { nt::NtSetInformationFile(file, &mut iosb, info.as_ptr().cast(), 16, FILE_COMPLETION_INFORMATION) };
    if s < 0 {
        if existing == 0 {
            // SAFETY: the port made above.
            unsafe { NtClose(port) };
        }
        fail(s);
        return 0;
    }
    port
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetQueuedCompletionStatus(port: usize, n: *mut u32, key: *mut usize, overlapped: *mut usize, ms: u32) -> i32 {
    let t = nt::timeout_ms(ms);
    let (mut k, mut context, mut iosb) = (0usize, 0usize, IoStatus::default());
    // SAFETY: valid out pointers.
    let s = unsafe { nt::NtRemoveIoCompletion(port, &mut k, &mut context, &mut iosb, nt::timeout_ptr(&t)) };
    let error = match s {
        STATUS_TIMEOUT => Some(WAIT_TIMEOUT),
        STATUS_ABANDONED_WAIT_0 => Some(ERROR_ABANDONED_WAIT_0),
        s if s < 0 => Some(from_status(s)),
        _ => None,
    };
    if let Some(e) = error {
        // SAFETY: the caller's out pointer.
        unsafe { overlapped.write(0) };
        SetLastError(e);
        return 0;
    }
    // SAFETY: the caller's out pointers.
    unsafe {
        key.write(k);
        overlapped.write(context);
        n.write(iosb.information as u32);
    }
    let status = iosb.status as i32;
    if status >= 0 { 1 } else { fail(status) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetQueuedCompletionStatusEx(port: usize, entries: *mut u8, count: u32, removed: *mut u32, ms: u32, alertable: i32) -> i32 {
    if count == 0 {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    let t = nt::timeout_ms(ms);
    // SAFETY: OVERLAPPED_ENTRY has FILE_IO_COMPLETION_INFORMATION's layout
    // (key, overlapped, Internal, bytes).
    let s = unsafe { nt::NtRemoveIoCompletionEx(port, entries, count, removed, nt::timeout_ptr(&t), u8::from(alertable != 0)) };
    let error = match s {
        STATUS_TIMEOUT => Some(WAIT_TIMEOUT),
        STATUS_USER_APC => Some(WAIT_IO_COMPLETION),
        STATUS_ABANDONED_WAIT_0 => Some(ERROR_ABANDONED_WAIT_0),
        s if s < 0 => Some(from_status(s)),
        _ => None,
    };
    match error {
        Some(e) => {
            if !removed.is_null() {
                // SAFETY: the caller's out pointer.
                unsafe { removed.write(0) };
            }
            SetLastError(e);
            0
        }
        None => 1,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn PostQueuedCompletionStatus(port: usize, n: u32, key: usize, overlapped: usize) -> i32 {
    // SAFETY: plain values.
    let s = unsafe { nt::NtSetIoCompletion(port, key, overlapped, 0, n as usize) };
    if s < 0 { fail(s) } else { 1 }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetFileCompletionNotificationModes(h: usize, flags: u8) -> i32 {
    let v = u32::from(flags);
    let mut iosb = IoStatus::default();
    // SAFETY: a 4-byte FILE_IO_COMPLETION_NOTIFICATION_INFORMATION.
    let s = unsafe { nt::NtSetInformationFile(h, &mut iosb, (&v as *const u32).cast(), 4, FILE_IO_COMPLETION_NOTIFICATION_INFORMATION) };
    if s < 0 { fail(s) } else { 1 }
}
