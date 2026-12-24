//! The little of Windows the program needs.

use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering};

#[repr(C)]
struct WndClassW {
    style: u32,
    wndproc: unsafe extern "system" fn(usize, u32, usize, isize) -> isize,
    cls_extra: i32,
    wnd_extra: i32,
    instance: usize,
    icon: usize,
    cursor: usize,
    background: usize,
    menu_name: usize,
    class_name: *const u16,
}

#[repr(C)]
#[derive(Default)]
struct Msg {
    hwnd: usize,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: [i32; 2],
    private: u32,
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegisterClassW(c: *const WndClassW) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, cx: i32, cy: i32, parent: usize, menu: usize, instance: usize, param: usize) -> usize;
    fn DestroyWindow(h: usize) -> i32;
    fn DefWindowProcW(h: usize, m: u32, wp: usize, lp: isize) -> isize;
    fn PeekMessageW(m: *mut Msg, h: usize, min: u32, max: u32, flags: u32) -> i32;
    fn DispatchMessageW(m: *const Msg) -> isize;
    fn FindWindowW(class: *const u16, name: *const u16) -> usize;
    fn SetForegroundWindow(h: usize) -> i32;
    fn SetWindowPos(h: usize, after: usize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn GetClientRect(h: usize, r: *mut [i32; 4]) -> i32;
    fn ClientToScreen(h: usize, p: *mut [i32; 2]) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateSolidBrush(color: u32) -> usize;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCommandLineA() -> *const u8;
    fn ExitProcess(code: u32) -> !;
    fn GetModuleHandleW(name: usize) -> usize;
    fn CreateEventW(attributes: usize, manual: i32, initial: i32, name: *const u16) -> usize;
    fn SetEvent(h: usize) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn CreateProcessW(app: usize, cmd: *mut u16, pa: usize, ta: usize, inherit: i32, flags: u32, env: usize, dir: usize, si: *mut [u64; 13], pi: *mut [usize; 3]) -> i32;
    fn TerminateProcess(h: usize, code: u32) -> i32;
    fn CreateThread(attributes: usize, stack: usize, start: extern "system" fn(usize) -> u32, param: usize, flags: u32, id: usize) -> usize;
    fn Sleep(ms: u32);
    fn GetTickCount64() -> u64;
    fn QueryPerformanceCounter(t: *mut u64) -> i32;
}

const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WM_KEYDOWN: u32 = 0x100;
/// What GDI fills the windows with (0x00BBGGRR): orange, as no picture is.
const BACKGROUND: u32 = 0x0000_80F0;
const VK_SPACE: usize = 0x20;
const SWP_NOMOVE_NOZORDER_NOACTIVATE: u32 = 0x16;

/// Presses of the space bar in any of the program's windows.
static KEYS: AtomicU32 = AtomicU32::new(0);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// What follows the program's name on the command line.
pub fn arguments() -> &'static str {
    // SAFETY: the process's command line, which stays.
    let all = unsafe { core::ffi::CStr::from_ptr(GetCommandLineA().cast()) }.to_str().unwrap_or("");
    all.split_once(' ').map_or("", |x| x.1.trim())
}

pub fn exit(code: u32) -> ! {
    // SAFETY: a plain call.
    unsafe { ExitProcess(code) }
}

pub fn ms() -> u64 {
    // SAFETY: a plain call.
    unsafe { GetTickCount64() }
}

pub fn ticks() -> u64 {
    let mut t = 0;
    // SAFETY: a valid out pointer.
    unsafe { QueryPerformanceCounter(&mut t) };
    t
}

pub fn sleep(ms: u32) {
    // SAFETY: a plain call.
    unsafe { Sleep(ms) }
}

/// The named event, made (and set, if it is the compositor's) or opened.
pub fn event(name: &str) -> usize {
    let set = i32::from(name.ends_with("Check"));
    // SAFETY: a terminated name.
    unsafe { CreateEventW(0, 1, set, wide(name).as_ptr()) }
}

pub fn set(event: usize) {
    // SAFETY: a plain call.
    unsafe { SetEvent(event) };
}

pub fn is_set(event: usize) -> bool {
    wait_for(event, 0)
}

pub fn wait(h: usize) {
    wait_for(h, u32::MAX);
}

pub fn wait_for(h: usize, ms: u32) -> bool {
    // SAFETY: a plain call.
    unsafe { WaitForSingleObject(h, ms) == 0 }
}

/// Starts a program; its process.
pub fn spawn(command: &str) -> Option<usize> {
    let mut command = wide(command);
    let (mut si, mut pi) = ([0u64; 13], [0usize; 3]);
    si[0] = 104; // STARTUPINFOW's size
    // SAFETY: a terminated command line, which may be written, and our
    // structures.
    let ok = unsafe { CreateProcessW(0, command.as_mut_ptr(), 0, 0, 0, 0, 0, 0, &mut si, &mut pi) };
    (ok != 0).then_some(pi[0])
}

pub fn kill(process: usize) {
    // SAFETY: a plain call.
    unsafe { TerminateProcess(process, 1) };
}

pub fn thread(start: extern "system" fn(usize) -> u32, param: u32) -> usize {
    // SAFETY: a function of this program.
    unsafe { CreateThread(0, 0, start, param as usize, 0, 0) }
}

pub fn has_window(class: &str) -> bool {
    // SAFETY: a terminated class name.
    unsafe { FindWindowW(wide(class).as_ptr(), ptr::null()) != 0 }
}

/// How often the space bar was pressed since the last call.
pub fn keys() -> u32 {
    KEYS.swap(0, Ordering::AcqRel)
}

unsafe extern "system" fn procedure(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    if m == WM_KEYDOWN && wp == VK_SPACE {
        KEYS.fetch_add(1, Ordering::AcqRel);
    }
    // SAFETY: the message's own arguments.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// A window of this thread; it goes with this.
pub struct Window {
    pub handle: usize,
}

impl Window {
    /// `place`: left, top, width, height.
    pub fn new(title: &str, place: [i32; 4]) -> Window {
        let (class, title) = (wide("GpuChain"), wide(title));
        // SAFETY: terminated names that live during the calls. (The class is
        // there from the second window on.)
        let handle = unsafe {
            let instance = GetModuleHandleW(0);
            RegisterClassW(&WndClassW { style: 0, wndproc: procedure, cls_extra: 0, wnd_extra: 0, instance, icon: 0, cursor: 0, background: CreateSolidBrush(BACKGROUND), menu_name: 0, class_name: class.as_ptr() });
            CreateWindowExW(0, class.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW | WS_VISIBLE, place[0], place[1], place[2], place[3], 0, 0, instance, 0)
        };
        Window { handle }
    }

    /// Handles the messages there are.
    pub fn pump(&self) {
        let mut m = Msg::default();
        // SAFETY: a valid message structure.
        unsafe {
            while PeekMessageW(&mut m, 0, 0, 0, 1) != 0 {
                DispatchMessageW(&m);
            }
        }
    }

    pub fn front(&self) {
        // SAFETY: a plain call.
        unsafe { SetForegroundWindow(self.handle) };
    }

    pub fn size(&self, cx: i32, cy: i32) {
        // SAFETY: a plain call.
        unsafe { SetWindowPos(self.handle, 0, 0, 0, cx, cy, SWP_NOMOVE_NOZORDER_NOACTIVATE) };
    }

    /// The client area's width and height.
    pub fn client(&self) -> (u32, u32) {
        let mut r = [0; 4];
        // SAFETY: a valid out pointer.
        unsafe { GetClientRect(self.handle, &mut r) };
        (r[2].max(1) as u32, r[3].max(1) as u32)
    }

    /// The client area on the screen, for the harness.
    pub fn place(&self) -> String {
        let (mut p, (w, h)) = ([0; 2], self.client());
        // SAFETY: a valid point.
        unsafe { ClientToScreen(self.handle, &mut p) };
        alloc::format!("client={},{},{},{}", p[0], p[1], p[0] + w as i32, p[1] + h as i32)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: a window of this thread.
        unsafe { DestroyWindow(self.handle) };
    }
}
