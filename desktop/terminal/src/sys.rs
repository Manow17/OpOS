//! What the Terminal needs from the system: ntdll (its console host
//! handle), kernel32 (processes, the heap, time, debug output, global
//! memory for the clipboard), user32 (its window, the mouse, the
//! clipboard) and gdi32 (copying its pixels to the window).

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreateFile(out: *mut usize, access: u32, oa: *const ObjectAttributes, iosb: *mut [u64; 2], size: *const i64, attrs: u32, share: u32, disp: u32, options: u32, ea: usize, ea_len: u32) -> i32;
    fn NtDeviceIoControlFile(h: usize, event: usize, apc: usize, ctx: usize, iosb: *mut [u64; 2], code: u32, inp: *const u8, in_len: u32, out: *mut u8, out_len: u32) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCommandLineW() -> *const u16;
    fn ExitProcess(code: u32) -> !;
    fn GetProcessHeap() -> usize;
    fn HeapAlloc(heap: usize, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(heap: usize, flags: u32, p: *mut u8) -> i32;
    fn CreateProcessW(app: *const u16, cmd: *mut u16, pa: usize, ta: usize, inherit: i32, flags: u32, env: usize, dir: *const u16, si: *mut u8, pi: *mut usize) -> i32;
    pub fn CloseHandle(h: usize) -> i32;
    pub fn GetModuleHandleW(name: usize) -> usize;
    fn QueryPerformanceCounter(counter: *mut i64) -> i32;
    fn QueryPerformanceFrequency(frequency: *mut i64) -> i32;
    fn OutputDebugStringA(s: *const u8);
    fn GlobalAlloc(flags: u32, bytes: usize) -> usize;
    fn GlobalLock(h: usize) -> *mut u8;
    fn GlobalUnlock(h: usize) -> i32;
    fn GlobalFree(h: usize) -> usize;
    fn GlobalSize(h: usize) -> usize;
}

/// WNDCLASSW.
#[repr(C)]
pub struct WndClass {
    pub style: u32,
    pub wndproc: unsafe extern "system" fn(usize, u32, usize, isize) -> isize,
    pub cls_extra: i32,
    pub wnd_extra: i32,
    pub instance: usize,
    pub icon: usize,
    pub cursor: usize,
    pub background: usize,
    pub menu_name: usize,
    pub class_name: *const u16,
}

/// MSG.
#[repr(C)]
#[derive(Default)]
pub struct Msg {
    pub hwnd: usize,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub pt: [i32; 2],
    pub private: u32,
}

/// PAINTSTRUCT.
#[repr(C)]
pub struct PaintStruct {
    pub hdc: usize,
    pub erase: i32,
    pub rect: [i32; 4],
    pub restore: i32,
    pub inc_update: i32,
    pub reserved: [u8; 32],
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn RegisterClassW(c: *const WndClass) -> u16;
    pub fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, cx: i32, cy: i32, parent: usize, menu: usize, instance: usize, param: usize) -> usize;
    pub fn DefWindowProcW(h: usize, m: u32, wp: usize, lp: isize) -> isize;
    pub fn DestroyWindow(h: usize) -> i32;
    pub fn ShowWindow(h: usize, cmd: i32) -> i32;
    pub fn PeekMessageW(m: *mut Msg, h: usize, min: u32, max: u32, remove: u32) -> i32;
    pub fn TranslateMessage(m: *const Msg) -> i32;
    pub fn DispatchMessageW(m: *const Msg) -> isize;
    pub fn PostQuitMessage(code: i32);
    pub fn BeginPaint(h: usize, ps: *mut PaintStruct) -> usize;
    pub fn EndPaint(h: usize, ps: *const PaintStruct) -> i32;
    pub fn InvalidateRect(h: usize, r: *const [i32; 4], erase: i32) -> i32;
    pub fn SetWindowTextW(h: usize, text: *const u16) -> i32;
    pub fn GetClientRect(h: usize, r: *mut [i32; 4]) -> i32;
    pub fn AdjustWindowRectEx(r: *mut [i32; 4], style: u32, menu: i32, ex: u32) -> i32;
    pub fn GetKeyState(vk: i32) -> i16;
    pub fn LoadCursorW(instance: usize, name: usize) -> usize;
    pub fn MsgWaitForMultipleObjects(count: u32, handles: *const usize, all: i32, ms: u32, mask: u32) -> u32;
    pub fn SetTimer(h: usize, id: usize, ms: u32, f: usize) -> usize;
    pub fn KillTimer(h: usize, id: usize) -> i32;
    pub fn SetCapture(h: usize) -> usize;
    pub fn ReleaseCapture() -> i32;
    pub fn VkKeyScanW(ch: u16) -> i16;
    pub fn MapVirtualKeyW(code: u32, kind: u32) -> u32;
    fn OpenClipboard(h: usize) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, h: usize) -> usize;
    fn GetClipboardData(format: u32) -> usize;
}

const CF_UNICODETEXT: u32 = 13;
const GMEM_MOVEABLE: u32 = 2;

/// Puts `text` on the clipboard as CF_UNICODETEXT (window `hwnd` owns it
/// for the time it is open); false if the clipboard could not be had.
pub fn copy_text(hwnd: usize, text: &[u16]) -> bool {
    // SAFETY: plain calls; the global block is written within its size.
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return false;
        }
        EmptyClipboard();
        let mut ok = false;
        let h = GlobalAlloc(GMEM_MOVEABLE, (text.len() + 1) * 2);
        if h != 0 {
            let p = GlobalLock(h) as *mut u16;
            if !p.is_null() {
                core::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len());
                p.add(text.len()).write(0);
                GlobalUnlock(h);
                ok = SetClipboardData(CF_UNICODETEXT, h) != 0;
            }
            if !ok {
                GlobalFree(h);
            }
        }
        CloseClipboard();
        ok
    }
}

/// The clipboard's CF_UNICODETEXT (up to its NUL, at most `max` units),
/// if it has any.
pub fn paste_text(hwnd: usize, max: usize) -> Option<Vec<u16>> {
    // SAFETY: plain calls; the global block is read within its size.
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return None;
        }
        let h = GetClipboardData(CF_UNICODETEXT);
        let mut out = None;
        if h != 0 {
            let p = GlobalLock(h) as *const u16;
            if !p.is_null() {
                let units = (GlobalSize(h) / 2).min(max);
                let s = core::slice::from_raw_parts(p, units);
                let n = s.iter().position(|&c| c == 0).unwrap_or(units);
                out = Some(s[..n].to_vec());
                GlobalUnlock(h);
            }
        }
        CloseClipboard();
        out
    }
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn SetDIBitsToDevice(hdc: usize, x: i32, y: i32, w: u32, h: u32, sx: i32, sy: i32, start: u32, lines: u32, bits: *const u8, bmi: *const u8, usage: u32) -> i32;
}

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

/// Writes a line to the kernel's log (the Terminal has no console: it is
/// a GUI program, started detached).
pub fn say_line(args: fmt::Arguments) {
    use fmt::Write as _;
    let mut s = String::new();
    let _ = s.write_fmt(args);
    s.push('\0');
    // SAFETY: a NUL-terminated string.
    unsafe { OutputDebugStringA(s.as_ptr()) };
}

#[macro_export]
macro_rules! say {
    ($($t:tt)*) => {
        $crate::sys::say_line(format_args!($($t)*))
    };
}

/// `s` as a terminated UTF-16 string.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

/// The command line after the program's name.
pub fn arguments() -> String {
    // SAFETY: kernel32 keeps the command line for the process's lifetime.
    let line = unsafe {
        let p = GetCommandLineW();
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(core::slice::from_raw_parts(p, n))
    };
    let line = line.trim_start();
    let rest = if let Some(q) = line.strip_prefix('"') {
        q.split_once('"').map_or("", |x| x.1)
    } else {
        line.split_once(' ').map_or("", |x| x.1)
    };
    String::from(rest.trim())
}

pub fn exit(code: u32) -> ! {
    // SAFETY: a plain call.
    unsafe { ExitProcess(code) }
}

/// The performance counter in microseconds.
pub fn now_us() -> u64 {
    let (mut c, mut f) = (0i64, 0i64);
    // SAFETY: valid out pointers.
    unsafe {
        QueryPerformanceCounter(&mut c);
        QueryPerformanceFrequency(&mut f);
    }
    (c as u128 * 1_000_000 / (f.max(1) as u128)) as u64
}

const CREATE_NEW_CONSOLE: u32 = 0x10;

/// Starts `command` in a console of its own (and so in a Terminal of its
/// own); false if it cannot be started.
pub fn start_in_new_console(command: &str) -> bool {
    let mut cmd = wide(command);
    let mut si = [0u8; 104]; // STARTUPINFOW
    si[0] = 104;
    let mut pi = [0usize; 3];
    // SAFETY: a writable command line, a STARTUPINFOW, room for the
    // PROCESS_INFORMATION.
    let ok = unsafe { CreateProcessW(core::ptr::null(), cmd.as_mut_ptr(), 0, 0, 0, CREATE_NEW_CONSOLE, 0, core::ptr::null(), si.as_mut_ptr(), pi.as_mut_ptr()) };
    if ok == 0 {
        return false;
    }
    // SAFETY: the handles CreateProcessW gave.
    unsafe {
        CloseHandle(pi[0]);
        CloseHandle(pi[1]);
    }
    true
}

/// UNICODE_STRING and OBJECT_ATTRIBUTES.
#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum: u16,
    buffer: *const u16,
}

#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root: usize,
    name: *const UnicodeString,
    attributes: u32,
    security: usize,
    qos: usize,
}

/// Opens device `name` (an NT name) for reading and writing.
pub fn open_device(name: &str) -> Result<usize, i32> {
    let units: Vec<u16> = name.encode_utf16().collect();
    let us = UnicodeString { length: (units.len() * 2) as u16, maximum: (units.len() * 2) as u16, buffer: units.as_ptr() };
    let oa = ObjectAttributes { length: 48, root: 0, name: &us, attributes: 0x40, security: 0, qos: 0 };
    let mut iosb = [0u64; 2];
    let mut h = 0;
    // GENERIC_READ | GENERIC_WRITE | SYNCHRONIZE, share read/write,
    // FILE_OPEN, FILE_SYNCHRONOUS_IO_NONALERT.
    // SAFETY: valid attributes and out pointers.
    let s = unsafe { NtCreateFile(&mut h, 0xC010_0000, &oa, &mut iosb, core::ptr::null(), 0, 3, 1, 0x20, 0, 0) };
    if s < 0 { Err(s) } else { Ok(h) }
}

/// A device request on `h`; the reply's length.
pub fn request(h: usize, code: u32, input: &[u8], output: &mut [u8]) -> Result<usize, i32> {
    let mut iosb = [0u64; 2];
    // SAFETY: valid buffers.
    let s = unsafe { NtDeviceIoControlFile(h, 0, 0, 0, &mut iosb, code, input.as_ptr(), input.len() as u32, output.as_mut_ptr(), output.len() as u32) };
    if s < 0 { Err(s) } else { Ok(iosb[1] as usize) }
}
