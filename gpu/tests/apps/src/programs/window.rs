//! A program's window.

use crate::base::wide;
use alloc::string::String;

#[repr(C)]
struct WndClassW {
    style: u32,
    wndproc: Procedure,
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

type Procedure = unsafe extern "system" fn(usize, u32, usize, isize) -> isize;

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegisterClassW(c: *const WndClassW) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, cx: i32, cy: i32, parent: usize, menu: usize, instance: usize, param: usize) -> usize;
    fn PeekMessageW(m: *mut Msg, h: usize, min: u32, max: u32, flags: u32) -> i32;
    fn DispatchMessageW(m: *const Msg) -> isize;
    fn GetClientRect(h: usize, r: *mut [i32; 4]) -> i32;
    fn ClientToScreen(h: usize, p: *mut [i32; 2]) -> i32;
    fn LoadCursorW(instance: usize, name: usize) -> usize;
    fn SetTimer(h: usize, id: usize, ms: u32, f: usize) -> usize;
    fn KillTimer(h: usize, id: usize) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetStockObject(i: i32) -> usize;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetModuleHandleW(name: usize) -> usize;
}

const WS_OVERLAPPEDWINDOW_VISIBLE: u32 = 0x10CF_0000;
const IDC_ARROW: usize = 32512;
const BLACK_BRUSH: i32 = 4;
const TIMER: usize = 1;

#[derive(Clone, Copy)]
pub struct Window(pub usize);

impl Window {
    /// `place`: left, top, width, height.
    pub fn new(class: &str, title: &str, place: [i32; 4], procedure: Procedure) -> Window {
        let (class, title) = (wide(class), wide(title));
        // SAFETY: terminated names that live during the calls.
        unsafe {
            let instance = GetModuleHandleW(0);
            RegisterClassW(&WndClassW { style: 0, wndproc: procedure, cls_extra: 0, wnd_extra: 0, instance, icon: 0, cursor: LoadCursorW(0, IDC_ARROW), background: GetStockObject(BLACK_BRUSH), menu_name: 0, class_name: class.as_ptr() });
            Window(CreateWindowExW(0, class.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW_VISIBLE, place[0], place[1], place[2], place[3], 0, 0, instance, 0))
        }
    }

    /// Handles the messages there are.
    pub fn pump(self) {
        let mut m = Msg::default();
        // SAFETY: a valid message structure.
        unsafe {
            while PeekMessageW(&mut m, 0, 0, 0, 1) != 0 {
                DispatchMessageW(&m);
            }
        }
    }

    /// Has WM_TIMER come as often as it can, or no more.
    pub fn ticks(self, on: bool) {
        // SAFETY: plain calls.
        unsafe {
            if on {
                SetTimer(self.0, TIMER, 10, 0);
            } else {
                KillTimer(self.0, TIMER);
            }
        }
    }

    /// The client area's width and height; none while it is minimized.
    pub fn client(self) -> Option<(u32, u32)> {
        let mut r = [0; 4];
        // SAFETY: a valid out pointer.
        unsafe { GetClientRect(self.0, &mut r) };
        (r[2] > 0 && r[3] > 0).then_some((r[2] as u32, r[3] as u32))
    }

    /// The client area on the screen, for the harness.
    pub fn place(self) -> String {
        let (mut p, (w, h)) = ([0; 2], self.client().unwrap_or_default());
        // SAFETY: a valid point.
        unsafe { ClientToScreen(self.0, &mut p) };
        alloc::format!("client={},{},{},{}", p[0], p[1], p[0] + w as i32, p[1] + h as i32)
    }
}
