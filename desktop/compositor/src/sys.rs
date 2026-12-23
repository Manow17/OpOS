//! What the compositor needs from the system: kernel32 (output, input,
//! heap, time, events) and win32u (the display and the cursor).

use core::fmt;
use opos_winabi::gui::PresentMemory;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> usize;
    fn WriteFile(h: usize, buf: *const u8, len: u32, written: *mut u32, overlapped: usize) -> i32;
    fn ReadFile(h: usize, buf: *mut u8, len: u32, read: *mut u32, overlapped: usize) -> i32;
    fn GetCommandLineA() -> *const u8;
    fn ExitProcess(code: u32) -> !;
    fn GetProcessHeap() -> usize;
    fn HeapAlloc(heap: usize, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(heap: usize, flags: u32, p: *mut u8) -> i32;
    fn QueryPerformanceCounter(counter: *mut i64) -> i32;
    fn QueryPerformanceFrequency(frequency: *mut i64) -> i32;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> usize;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn CloseHandle(h: usize) -> i32;
}

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn OpOpenDisplay(handle: *mut usize, flags: u32, info: *mut u8, info_len: u32) -> i32;
    pub fn OpQueryDisplay(handle: usize, class: u32, out: *mut u8, len: u32, out_len: *mut u32) -> i32;
    pub fn OpWaitForFrame(handle: usize, after: u64, info: *mut u8, timeout: *const i64) -> i32;
    pub fn OpPresentDisplay(handle: usize, source: *const u8, pitch: usize, rects: *const i32, count: u32, frame: u64) -> i32;
    pub fn OpPresentMemory(handle: usize, present: *const PresentMemory) -> i32;
    pub fn OpReadCursor(handle: usize, after: u64, cursor: *mut u8, timeout: *const i64) -> i32;
    pub fn OpSetCursorPlane(handle: usize, image: *const u32, width: u32, height: u32, hot_x: u32, hot_y: u32) -> i32;
}

const STD_INPUT: u32 = -10i32 as u32;
const STD_OUTPUT: u32 = -11i32 as u32;

/// Allocations come from the process heap.
struct ProcessHeap;

// SAFETY: HeapAlloc returns blocks aligned to 16 bytes, more than this
// program asks for.
unsafe impl core::alloc::GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        // SAFETY: plain heap calls.
        unsafe { HeapAlloc(GetProcessHeap(), 0, l.size()) }
    }
    unsafe fn dealloc(&self, p: *mut u8, _l: core::alloc::Layout) {
        // SAFETY: a block from `alloc`.
        unsafe { HeapFree(GetProcessHeap(), 0, p) };
    }
}

#[global_allocator]
static ALLOC: ProcessHeap = ProcessHeap;

/// Standard output, for `write!`.
pub struct Out;

impl fmt::Write for Out {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let mut n = 0u32;
        // SAFETY: a valid buffer; the standard output handle.
        unsafe { WriteFile(GetStdHandle(STD_OUTPUT), s.as_ptr(), s.len() as u32, &mut n, 0) };
        Ok(())
    }
}

/// Writes a line to standard output in one write: other programs write
/// to the same console (the test harness reads both), and a line written
/// in pieces could be cut by one of theirs.
pub fn say_line(args: fmt::Arguments) {
    use fmt::Write as _;
    let mut s = alloc::string::String::new();
    let _ = s.write_fmt(args);
    s.push('\n');
    let _ = Out.write_str(&s);
}

#[macro_export]
macro_rules! say {
    ($($t:tt)*) => {
        $crate::sys::say_line(format_args!($($t)*))
    };
}

/// Reads standard input up to the end of a line (or of the input).
pub fn read_line() {
    let mut b = [0u8; 1];
    loop {
        let mut n = 0u32;
        // SAFETY: a one-byte buffer; the standard input handle.
        let ok = unsafe { ReadFile(GetStdHandle(STD_INPUT), b.as_mut_ptr(), 1, &mut n, 0) };
        if ok == 0 || n == 0 || b[0] == b'\n' {
            return;
        }
    }
}

/// The command line after the program's name.
pub fn arguments() -> &'static str {
    // SAFETY: kernel32 keeps the command line for the process's lifetime.
    let line = unsafe {
        let p = GetCommandLineA();
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        core::str::from_utf8(core::slice::from_raw_parts(p, n)).unwrap_or("")
    };
    let line = line.trim_start();
    let rest = if let Some(q) = line.strip_prefix('"') {
        q.split_once('"').map_or("", |x| x.1)
    } else {
        line.split_once(' ').map_or("", |x| x.1)
    };
    rest.trim()
}

pub fn exit(code: u32) -> ! {
    // SAFETY: a plain call.
    unsafe { ExitProcess(code) }
}

pub fn now() -> u64 {
    let mut c = 0i64;
    // SAFETY: a valid out pointer.
    unsafe { QueryPerformanceCounter(&mut c) };
    c as u64
}

pub fn frequency() -> u64 {
    let mut f = 0i64;
    // SAFETY: a valid out pointer.
    unsafe { QueryPerformanceFrequency(&mut f) };
    f.max(1) as u64
}

/// Performance-counter ticks as microseconds.
pub fn us(ticks: u64) -> u64 {
    (u128::from(ticks) * 1_000_000 / u128::from(frequency())) as u64
}

/// Waits up to `ms` for the named event `name`; false if there is none.
pub fn wait_named_event(name: &str, ms: u32) -> bool {
    let mut w = [0u16; 64];
    for (i, c) in name.encode_utf16().take(63).enumerate() {
        w[i] = c;
    }
    const SYNCHRONIZE: u32 = 0x0010_0000;
    // SAFETY: a terminated UTF-16 name.
    let h = unsafe { OpenEventW(SYNCHRONIZE, 0, w.as_ptr()) };
    if h == 0 {
        return false;
    }
    // SAFETY: a handle we own.
    unsafe {
        WaitForSingleObject(h, ms);
        CloseHandle(h);
    }
    true
}

pub fn close(h: usize) {
    // SAFETY: a handle we own.
    unsafe { CloseHandle(h) };
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn UnmapViewOfFile(base: usize) -> i32;
    fn CreateEventW(attributes: usize, manual: i32, initial: i32, name: *const u16) -> usize;
    fn SetEvent(h: usize) -> i32;
    fn CreateProcessW(app: *const u16, cmd: *mut u16, pa: usize, ta: usize, inherit: i32, flags: u32, env: usize, dir: *const u16, si: *mut u8, pi: *mut usize) -> i32;
    fn GetExitCodeProcess(h: usize, code: *mut u32) -> i32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, sa: usize, disp: u32, flags: u32, template: usize) -> usize;
}

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn OpReadScene(handle: usize, after: u64, header: *mut u8, entries: *mut u8, capacity: u32, timeout: *const i64) -> i32;
    pub fn OpMapSurface(handle: usize, hwnd: usize, out: *mut u8) -> i32;
    pub fn OpWaitDesktop(handle: usize, cursor: u64, scene: u64, timeout: *const i64) -> i32;
    fn NtUserShell(op: usize, hwnd: usize, a: usize, b: usize, out: usize) -> i32;
}

/// Sets the desktop's settings (`user::DS_*`, NtUserShell SH_DESKTOP);
/// whether the kernel took them.
pub fn set_desktop_settings(v: u32) -> bool {
    let mut out = 0u64;
    // SAFETY: plain values and a valid out pointer.
    unsafe { NtUserShell(opos_winabi::user::SH_DESKTOP as usize, 0, v as usize, 1, (&raw mut out) as usize) >= 0 }
}

/// Unmaps a view this process mapped.
pub fn unmap_view(base: u64) {
    // SAFETY: a view of ours.
    unsafe { UnmapViewOfFile(base as usize) };
}

fn wide(s: &str) -> alloc::vec::Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

/// A named manual-reset event, not signalled (0 on failure).
pub fn named_event(name: &str) -> usize {
    let w = wide(name);
    // SAFETY: a terminated UTF-16 name.
    unsafe { CreateEventW(0, 1, 0, w.as_ptr()) }
}

pub fn set_event(h: usize) {
    // SAFETY: an event handle of ours.
    unsafe { SetEvent(h) };
}

/// Whether a handle is signalled now.
pub fn signalled(h: usize) -> bool {
    // SAFETY: a handle of ours.
    unsafe { WaitForSingleObject(h, 0) == 0 }
}

/// Starts `command` (a program path and its arguments); the process
/// handle, or 0.
pub fn spawn(command: &str) -> usize {
    spawn_with(command, 0)
}

/// Starts a console program with a console no Terminal shows
/// (CREATE_NO_WINDOW); the process handle, or 0.
pub fn spawn_hidden(command: &str) -> usize {
    spawn_with(command, 0x0800_0000)
}

fn spawn_with(command: &str, flags: u32) -> usize {
    let mut cmd = wide(command);
    let mut si = [0u8; 104]; // STARTUPINFOW
    si[0] = 104;
    let mut pi = [0usize; 3]; // PROCESS_INFORMATION (handles, then ids)
    // SAFETY: a writable command line, a STARTUPINFOW and room for the
    // PROCESS_INFORMATION.
    let ok = unsafe { CreateProcessW(core::ptr::null(), cmd.as_mut_ptr(), 0, 0, 1, flags, 0, core::ptr::null(), si.as_mut_ptr(), pi.as_mut_ptr()) };
    if ok == 0 {
        return 0;
    }
    close(pi[1]);
    pi[0]
}

/// Sets the desktop's caret blink time (NtUserShell SH_CARET_BLINK;
/// 0xFFFFFFFF: steady carets, as the scenes want them).
pub fn set_caret_blink(ms: u32) {
    let mut out = 0u64;
    // SAFETY: plain values and a valid out pointer.
    unsafe { NtUserShell(opos_winabi::user::SH_CARET_BLINK as usize, 0, ms as usize, 1, (&raw mut out) as usize) };
}

/// The whole of file `path` (None if it cannot be read).
pub fn read_file(path: &str) -> Option<alloc::vec::Vec<u8>> {
    let w = wide(path);
    // GENERIC_READ, share read/write, OPEN_EXISTING.
    // SAFETY: a terminated name.
    let h = unsafe { CreateFileW(w.as_ptr(), 0x8000_0000, 3, 0, 3, 0, 0) };
    if h == usize::MAX || h == 0 {
        return None;
    }
    let mut data = alloc::vec::Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let mut n = 0u32;
        // SAFETY: our handle and a buffer.
        let ok = unsafe { ReadFile(h, buf.as_mut_ptr(), buf.len() as u32, &mut n, 0) };
        if ok == 0 || n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n as usize]);
    }
    close(h);
    Some(data)
}

/// The exit code of an ended process (None while it runs).
pub fn exit_code(h: usize) -> Option<u32> {
    if !signalled(h) {
        return None;
    }
    let mut c = 0u32;
    // SAFETY: a process handle of ours.
    unsafe { GetExitCodeProcess(h, &mut c) };
    Some(c)
}
