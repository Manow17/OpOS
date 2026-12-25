//! The console API, over the console's device requests
//! (`opos_winabi::console`): modes, code pages, reading and writing,
//! input records and control events. The screen buffer functions, titles
//! and AllocConsole, AttachConsole and FreeConsole are in [`crate::conbuf`].
//!
//! The functions that take no handle reach the process's console through
//! the handle kept in the process parameters (ConsoleHandle: the console's
//! input side, set by the kernel for a process started with console
//! handles, and by AllocConsole and AttachConsole), or, when that is not
//! one, through `CONIN$` opened for the call.

use crate::error::{SetLastError, fail};
use crate::nt::{IoStatus, NtDeviceIoControlFile, params};
use opos_winabi::console as C;
use opos_winabi::params as PP;

/// Sends a console request; returns the reply length.
pub(crate) fn request(h: usize, code: u32, input: &[u8], output: &mut [u8]) -> Result<usize, i32> {
    let mut iosb = IoStatus::default();
    // SAFETY: valid buffers.
    let s = unsafe { NtDeviceIoControlFile(h, 0, 0, 0, &mut iosb, code, input.as_ptr(), input.len() as u32, output.as_mut_ptr(), output.len() as u32) };
    if s < 0 { Err(s) } else { Ok(iosb.information) }
}

/// The process's console handle (ConsoleHandle in its parameters).
pub(crate) fn console_handle() -> usize {
    // SAFETY: a field of the process parameters.
    unsafe { (params().add(PP::CONSOLE_HANDLE) as *const usize).read() }
}

pub(crate) fn set_console_handle(h: usize) {
    // SAFETY: a field of the process parameters.
    unsafe { (params().add(PP::CONSOLE_HANDLE) as *mut usize).write(h) }
}

/// True for the statuses a request fails with on a handle that is not a
/// console's (the device refuses it, or the handle is not one at all).
fn not_console(s: i32) -> bool {
    matches!(s as u32, 0xC000_0010 | 0xC000_0024 | 0xC000_0008)
}

/// A request that a non-console handle fails with ERROR_INVALID_HANDLE.
pub(crate) fn on_console(h: usize, code: u32, input: &[u8], output: &mut [u8]) -> Option<usize> {
    match request(h, code, input, output) {
        Ok(n) => Some(n),
        Err(s) => {
            // Not a console: the device refuses the request, or a file does,
            // to which the code means nothing.
            let file = || s as u32 == 0xC000_000D && crate::file::GetFileType(h) == 1;
            if s as u32 == 0xC000_0010 || s as u32 == 0xC000_0024 || file() {
                SetLastError(crate::error::ERROR_INVALID_HANDLE);
            } else {
                fail(s);
            }
            None
        }
    }
}

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;

/// Opens console device `name` (an NT name such as `\??\CONOUT$`) with
/// `access`.
pub(crate) fn open_device(name: &str, access: u32, inherit: bool) -> Result<usize, i32> {
    let name: alloc::vec::Vec<u16> = name.encode_utf16().collect();
    let us = crate::nt::UnicodeString::new(&name);
    let oa = crate::nt::ObjectAttributes::new(&us, inherit);
    let mut iosb = IoStatus::default();
    let mut h = 0;
    // SAFETY: valid attributes and out pointers. Share read/write,
    // FILE_OPEN, FILE_SYNCHRONOUS_IO_NONALERT.
    let s = unsafe { crate::nt::NtCreateFile(&mut h, access | 0x0010_0000, &oa, &mut iosb, core::ptr::null(), 0, 3, 1, 0x20, 0, 0) };
    if s < 0 { Err(s) } else { Ok(h) }
}

/// Runs `f` with a handle to the process's console: ConsoleHandle, or
/// `CONIN$` opened for the call when that is not a console's.
pub(crate) fn with_console<R>(mut f: impl FnMut(usize) -> Result<R, i32>) -> Result<R, i32> {
    let h = console_handle();
    if h != 0 {
        match f(h) {
            Err(s) if not_console(s) => {}
            r => return r,
        }
    }
    let h = open_device("\\??\\CONIN$", GENERIC_READ | GENERIC_WRITE, false)?;
    let r = f(h);
    // SAFETY: our handle.
    unsafe { crate::nt::NtClose(h) };
    r
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleMode(h: usize, mode: *mut u32) -> i32 {
    let mut out = [0u8; 4];
    match on_console(h, C::GET_MODE, &[], &mut out) {
        Some(_) => {
            // SAFETY: the caller's out pointer.
            unsafe { mode.write(u32::from_le_bytes(out)) };
            1
        }
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleMode(h: usize, mode: u32) -> i32 {
    i32::from(on_console(h, C::SET_MODE, &mode.to_le_bytes(), &mut []).is_some())
}

fn get_cp(code: u32) -> u32 {
    let mut out = [0u8; 4];
    match with_console(|h| request(h, code, &[], &mut out)) {
        Ok(_) => u32::from_le_bytes(out),
        Err(_) => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetConsoleOutputCP() -> u32 {
    get_cp(C::GET_OUTPUT_CP)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetConsoleCP() -> u32 {
    get_cp(C::GET_INPUT_CP)
}

fn set_cp(code: u32, cp: u32) -> i32 {
    match with_console(|h| request(h, code, &cp.to_le_bytes(), &mut [])) {
        Ok(_) => 1,
        Err(s) => fail(s),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleOutputCP(cp: u32) -> i32 {
    set_cp(C::SET_OUTPUT_CP, cp)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleCP(cp: u32) -> i32 {
    set_cp(C::SET_INPUT_CP, cp)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleW(h: usize, buf: *const u16, n: u32, written: *mut u32, _reserved: usize) -> i32 {
    // SAFETY: the caller's buffer of `n` characters.
    let text = unsafe { core::slice::from_raw_parts(buf, n as usize) };
    // In pieces of at most 64 KiB, never between the two halves of a
    // surrogate pair.
    let mut done = 0usize;
    loop {
        let mut end = (done + MAX_WRITE_CHARS).min(text.len());
        if end < text.len() && end > done + 1 && (0xD800..0xDC00).contains(&text[end - 1]) {
            end -= 1;
        }
        let piece = &text[done..end];
        // SAFETY: plain reinterpretation of the caller's characters.
        let bytes = unsafe { core::slice::from_raw_parts(piece.as_ptr() as *const u8, piece.len() * 2) };
        let mut out = [0u8; 4];
        if on_console(h, C::WRITE_CONSOLE_W, bytes, &mut out).is_none() {
            return 0;
        }
        done += u32::from_le_bytes(out) as usize;
        if end >= text.len() || u32::from_le_bytes(out) == 0 {
            break;
        }
    }
    if !written.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { written.write(done as u32) };
    }
    1
}

/// Characters one console write hands the kernel at most.
const MAX_WRITE_CHARS: usize = 32 * 1024;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleA(h: usize, buf: *const u8, n: u32, written: *mut u32, reserved: usize) -> i32 {
    // SAFETY: the caller's buffer.
    let bytes = unsafe { core::slice::from_raw_parts(buf, n as usize) };
    // The bytes are in the console's output code page.
    let cp = GetConsoleOutputCP();
    let mut w = alloc::vec::Vec::with_capacity(bytes.len());
    let _ = opos_rtl::nls::decode(if opos_rtl::nls::supported(cp) { cp } else { 437 }, bytes, 0, |u| w.push(u));
    let mut done = 0u32;
    // SAFETY: forwarded with our buffer.
    let ok = unsafe { WriteConsoleW(h, w.as_ptr(), w.len() as u32, &mut done, reserved) };
    if ok != 0 && !written.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { written.write(n) };
    }
    ok
}

/// Characters one console read asks for at most (the kernel's request
/// limit is 64 KiB).
const MAX_READ_CHARS: u32 = 16 * 1024;
/// Input records one request moves at most.
const MAX_RECORDS: u32 = 3 * 1024;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleW(h: usize, buf: *mut u16, n: u32, read: *mut u32, _control: usize) -> i32 {
    let n = n.min(MAX_READ_CHARS) as usize;
    // SAFETY: the caller's buffer of `n` characters.
    let out = unsafe { core::slice::from_raw_parts_mut(buf as *mut u8, n * 2) };
    match on_console(h, C::READ_CONSOLE_W, &[], out) {
        Some(bytes) => {
            if !read.is_null() {
                // SAFETY: the caller's out pointer.
                unsafe { read.write((bytes / 2) as u32) };
            }
            1
        }
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleA(h: usize, buf: *mut u8, n: u32, read: *mut u32, _control: usize) -> i32 {
    // A console handle only; the bytes come in the input code page.
    let mut probe = [0u8; 4];
    if on_console(h, C::GET_MODE, &[], &mut probe).is_none() {
        return 0;
    }
    let mut iosb = crate::nt::IoStatus::default();
    // SAFETY: the caller's buffer of `n` bytes.
    let s = unsafe { crate::nt::NtReadFile(h, 0, 0, 0, &mut iosb, buf, n, core::ptr::null(), 0) };
    if s < 0 {
        return fail(s);
    }
    if !read.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { read.write(iosb.information as u32) };
    }
    1
}

/// INPUT_RECORD.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct InputRecord {
    pub kind: u16,
    pub _pad: u16,
    pub event: [u8; 16],
}

const KEY_EVENT: u16 = 1;

/// Reads (or with `peek`, copies) input records.
fn read_input(h: usize, buf: *mut InputRecord, n: u32, read: *mut u32, peek: bool) -> i32 {
    let n = n.min(MAX_RECORDS) as usize;
    // SAFETY: the caller's buffer of `n` records (20 bytes each).
    let out = unsafe { core::slice::from_raw_parts_mut(buf as *mut u8, n * 20) };
    let flags: u32 = if peek { 0 } else { 1 };
    match on_console(h, C::READ_INPUT, &flags.to_le_bytes(), out) {
        Some(bytes) => {
            if !read.is_null() {
                // SAFETY: the caller's out pointer.
                unsafe { read.write((bytes / 20) as u32) };
            }
            1
        }
        None => 0,
    }
}

/// Turns the characters of key events into the input code page (the A
/// functions' records), or back (`to_wide`).
fn convert_keys(records: &mut [InputRecord], to_wide: bool) {
    let cp = GetConsoleCP();
    let cp = if opos_rtl::nls::supported(cp) { cp } else { 437 };
    for r in records.iter_mut().filter(|r| r.kind == KEY_EVENT) {
        let c = u16::from_le_bytes([r.event[10], r.event[11]]);
        let new = if to_wide {
            opos_rtl::nls::sb_to_wide(cp, c as u8)
        } else {
            u16::from(opos_rtl::nls::wide_to_sb(cp, c).unwrap_or(b'?'))
        };
        r.event[10..12].copy_from_slice(&new.to_le_bytes());
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleInputW(h: usize, buf: *mut InputRecord, n: u32, read: *mut u32) -> i32 {
    read_input(h, buf, n, read, false)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PeekConsoleInputW(h: usize, buf: *mut InputRecord, n: u32, read: *mut u32) -> i32 {
    read_input(h, buf, n, read, true)
}

fn read_input_a(h: usize, buf: *mut InputRecord, n: u32, read: *mut u32, peek: bool) -> i32 {
    let mut got = 0u32;
    if read_input(h, buf, n, &mut got, peek) == 0 {
        return 0;
    }
    // SAFETY: the records just read into the caller's buffer.
    convert_keys(unsafe { core::slice::from_raw_parts_mut(buf, got as usize) }, false);
    if !read.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { read.write(got) };
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleInputA(h: usize, buf: *mut InputRecord, n: u32, read: *mut u32) -> i32 {
    read_input_a(h, buf, n, read, false)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PeekConsoleInputA(h: usize, buf: *mut InputRecord, n: u32, read: *mut u32) -> i32 {
    read_input_a(h, buf, n, read, true)
}

fn write_input(h: usize, records: &[InputRecord], written: *mut u32) -> i32 {
    // SAFETY: the records as bytes.
    let bytes = unsafe { core::slice::from_raw_parts(records.as_ptr() as *const u8, records.len() * 20) };
    let mut out = [0u8; 4];
    match on_console(h, C::WRITE_INPUT, bytes, &mut out) {
        Some(_) => {
            if !written.is_null() {
                // SAFETY: the caller's out pointer.
                unsafe { written.write(u32::from_le_bytes(out)) };
            }
            1
        }
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleInputW(h: usize, buf: *const InputRecord, n: u32, written: *mut u32) -> i32 {
    let n = n.min(MAX_RECORDS) as usize;
    // SAFETY: the caller's `n` records.
    write_input(h, unsafe { core::slice::from_raw_parts(buf, n) }, written)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleInputA(h: usize, buf: *const InputRecord, n: u32, written: *mut u32) -> i32 {
    let n = n.min(MAX_RECORDS) as usize;
    // SAFETY: the caller's `n` records.
    let mut records: alloc::vec::Vec<InputRecord> = unsafe { core::slice::from_raw_parts(buf, n) }.to_vec();
    convert_keys(&mut records, true);
    write_input(h, &records, written)
}

// ---------------------------------------------------- control events ----

const CTRL_C_EVENT: u32 = 0;
const STATUS_CONTROL_C_EXIT: u32 = 0xC000_013A;

struct Ctrl {
    lock: core::cell::UnsafeCell<[usize; 5]>,
    handlers: core::cell::UnsafeCell<alloc::vec::Vec<usize>>,
}

// SAFETY: `handlers` is only touched with `lock` (a critical section) held.
unsafe impl Sync for Ctrl {}

static CTRL: Ctrl = Ctrl { lock: core::cell::UnsafeCell::new([usize::MAX, u32::MAX as usize, 0, 0, 0]), handlers: core::cell::UnsafeCell::new(alloc::vec::Vec::new()) };

fn with_handlers<R>(f: impl FnOnce(&mut alloc::vec::Vec<usize>) -> R) -> R {
    let cs = CTRL.lock.get() as usize;
    // SAFETY: an initialised critical section; the list is ours under it.
    unsafe {
        crate::nt::RtlEnterCriticalSection(cs);
        let r = f(&mut *CTRL.handlers.get());
        crate::nt::RtlLeaveCriticalSection(cs);
        r
    }
}

/// Bit 0 of the process parameters' ConsoleFlags: Ctrl+C is ignored
/// (SetConsoleCtrlHandler(NULL, TRUE)).
fn ignore_flag() -> *mut u32 {
    // SAFETY: a field of the process parameters.
    unsafe { params().add(PP::CONSOLE_FLAGS) as *mut u32 }
}

/// The routine the console starts in a new thread for a control event:
/// the handlers run newest first until one returns TRUE; if none does, the
/// default handler ends the process with STATUS_CONTROL_C_EXIT.
#[unsafe(no_mangle)]
pub extern "system" fn CtrlRoutine(event: usize) -> u32 {
    let event = event as u32;
    // SAFETY: a field of the process parameters.
    if event == CTRL_C_EVENT && unsafe { ignore_flag().read() } & 1 != 0 {
        return 0;
    }
    let handlers = with_handlers(|v| v.clone());
    for &h in handlers.iter().rev() {
        // SAFETY: a HANDLER_ROUTINE the program registered.
        let f: extern "system" fn(u32) -> i32 = unsafe { core::mem::transmute(h) };
        if f(event) != 0 {
            return 0;
        }
    }
    crate::process::ExitProcess(STATUS_CONTROL_C_EXIT)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleCtrlHandler(handler: usize, add: i32) -> i32 {
    if handler == 0 {
        // SAFETY: a field of the process parameters.
        unsafe {
            let f = ignore_flag();
            f.write(if add != 0 { f.read() | 1 } else { f.read() & !1 });
        }
        return 1;
    }
    let ok = with_handlers(|v| {
        if add != 0 {
            v.push(handler);
            true
        } else if let Some(i) = v.iter().rposition(|&h| h == handler) {
            v.remove(i);
            true
        } else {
            false
        }
    });
    if !ok {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
    }
    i32::from(ok)
}

/// Registers [`CtrlRoutine`] with the console (at process start, and
/// when the process gets a console).
pub fn init() {
    let routine = CtrlRoutine as *const () as usize as u64;
    let _ = with_console(|h| request(h, C::SET_CTRL_ROUTINE, &routine.to_le_bytes(), &mut []));
}

#[unsafe(no_mangle)]
pub extern "system" fn GenerateConsoleCtrlEvent(event: u32, group: u32) -> i32 {
    let mut input = [0u8; 12];
    input[..4].copy_from_slice(&event.to_le_bytes());
    input[4..].copy_from_slice(&u64::from(group).to_le_bytes());
    match with_console(|h| request(h, C::GENERATE_CTRL_EVENT, &input, &mut [])) {
        Ok(_) => 1,
        Err(s) => fail(s),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleTextAttribute(h: usize, attribute: u16) -> i32 {
    i32::from(on_console(h, C::SET_TEXT_ATTRIBUTE, &attribute.to_le_bytes(), &mut []).is_some())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleScreenBufferInfo(h: usize, info: *mut C::ScreenBufferInfo) -> i32 {
    let mut out = [0u8; size_of::<C::ScreenBufferInfo>()];
    match on_console(h, C::GET_SCREEN_BUFFER_INFO, &[], &mut out) {
        Some(_) => {
            // SAFETY: the reply is a CONSOLE_SCREEN_BUFFER_INFO.
            unsafe { info.write_unaligned((out.as_ptr() as *const C::ScreenBufferInfo).read_unaligned()) };
            1
        }
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn FlushConsoleInputBuffer(h: usize) -> i32 {
    i32::from(on_console(h, C::FLUSH_INPUT, &[], &mut []).is_some())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumberOfConsoleInputEvents(h: usize, n: *mut u32) -> i32 {
    let mut out = [0u8; 4];
    match on_console(h, C::GET_NUMBER_OF_INPUT_EVENTS, &[], &mut out) {
        Some(_) => {
            // SAFETY: the caller's out pointer.
            unsafe { n.write(u32::from_le_bytes(out)) };
            1
        }
        None => 0,
    }
}
