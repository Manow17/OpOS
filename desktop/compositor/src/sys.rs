//! What the compositor needs from the system: kernel32 (output, input,
//! heap, time, events) and win32u (the display and the raw input queue).

use core::fmt;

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
    pub fn OpReadInput(handle: usize, events: *mut u8, capacity: u32, count: *mut u32, timeout: *const i64) -> i32;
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

#[macro_export]
macro_rules! say {
    ($($t:tt)*) => {{
        use core::fmt::Write as _;
        let _ = writeln!($crate::sys::Out, $($t)*);
    }};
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
