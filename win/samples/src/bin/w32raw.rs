//! Raw input and the captured mouse as a 3D game uses them, for the
//! kernel's self-test `raw_input_reaches_a_program` (which runs it from
//! the initrd, plays the devices and expects exit code 0; otherwise it is
//! the number of failed checks, each also printed).
//!
//! The program puts the cursor at the right edge of a clip rectangle,
//! hides it, and registers for raw input. The test then sends mouse
//! motion that only pushes it further right:
//!
//! 1. one WM_INPUT for each event, read with GetRawInputData: every count
//!    arrives as it was sent, in order, while the cursor stays where it is;
//! 2. the same with RIDEV_NOLEGACY and RIDEV_DEVNOTIFY, read in batches
//!    with GetRawInputBuffer: no other mouse message comes, and the
//!    device that sends them is announced first and its removal last.
//!
//! A key ends each part.

#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU32, Ordering};
use opos_dllmem as _;
use opos_dllrt as _;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> usize;
    fn WriteFile(h: usize, buf: *const u8, len: u32, written: *mut u32, overlapped: usize) -> i32;
    fn ExitProcess(code: u32) -> !;
    fn GetModuleHandleW(name: usize) -> usize;
}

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

/// RAWINPUTDEVICE.
#[repr(C)]
struct Device {
    page: u16,
    usage: u16,
    flags: u32,
    target: usize,
}

/// RAWINPUT of a mouse (a keyboard's is shorter; its fields are read from
/// `data`).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Raw {
    kind: u32,
    size: u32,
    device: usize,
    wparam: usize,
    data: [u32; 6],
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegisterClassW(c: *const WndClassW) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, cx: i32, cy: i32, parent: usize, menu: usize, instance: usize, param: usize) -> usize;
    fn DefWindowProcW(h: usize, m: u32, wp: usize, lp: isize) -> isize;
    fn GetMessageW(m: *mut Msg, h: usize, min: u32, max: u32) -> i32;
    fn PeekMessageW(m: *mut Msg, h: usize, min: u32, max: u32, flags: u32) -> i32;
    fn DispatchMessageW(m: *const Msg) -> isize;
    fn MsgWaitForMultipleObjects(count: u32, handles: usize, all: i32, ms: u32, mask: u32) -> u32;
    fn SetTimer(h: usize, id: usize, ms: u32, proc_: usize) -> usize;
    fn SetForegroundWindow(h: usize) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn GetCursorPos(p: *mut [i32; 2]) -> i32;
    fn ClipCursor(r: *const [i32; 4]) -> i32;
    fn ShowCursor(show: i32) -> i32;
    fn RegisterRawInputDevices(list: *const Device, count: u32, size: u32) -> i32;
    fn GetRawInputData(raw: isize, command: u32, data: *mut Raw, size: *mut u32, header: u32) -> u32;
    fn GetRawInputBuffer(data: *mut Raw, size: *mut u32, header: u32) -> u32;
}

const WS_POPUP: u32 = 0x8000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WM_INPUT_DEVICE_CHANGE: u32 = 0xFE;
const WM_INPUT: u32 = 0xFF;
const WM_TIMER: u32 = 0x113;
const WM_MOUSEFIRST: u32 = 0x200;
const WM_MOUSELAST: u32 = 0x20E;
const PM_REMOVE: u32 = 1;
const QS_ALLINPUT: u32 = 0x4FF;
const RID_INPUT: u32 = 0x1000_0003;
const RIDEV_NOLEGACY: u32 = 0x30;
const RIDEV_DEVNOTIFY: u32 = 0x2000;
const HEADER: u32 = 24;

/// The test's motion (kernel/src/tests/input.rs has the same numbers).
const EVENTS: u32 = 2000;
fn motion(i: u32) -> (i32, i32) {
    (1 + (i % 7) as i32, (i % 3) as i32 - 1)
}
/// The key that ends each part (A).
const SCAN_END: u32 = 0x1E;

const CLIP: [i32; 4] = [150, 150, 350, 250];

static FAILURES: AtomicU32 = AtomicU32::new(0);

fn out(s: &[u8]) {
    let mut n = 0u32;
    // SAFETY: a valid buffer; the standard output handle.
    unsafe { WriteFile(GetStdHandle(-11i32 as u32), s.as_ptr(), s.len() as u32, &mut n, 0) };
}

/// Counts a failed check; prints the first few.
fn check(ok: bool, what: &[u8]) {
    if !ok && FAILURES.fetch_add(1, Ordering::Relaxed) < 10 {
        out(b"FAILED: ");
        out(what);
        out(b"\r\n");
    }
}

/// What the raw input of one part adds up to.
#[derive(Default)]
struct Seen {
    events: u32,
    /// Motion after the numbered events: the injected mouse's.
    rest: i32,
    device: usize,
    ended: bool,
}

impl Seen {
    fn take(&mut self, r: &Raw) {
        if r.kind == 1 {
            check(r.size == 40, b"a keyboard's RAWINPUT is 40 bytes");
            let (make, flags) = (r.data[0] & 0xFFFF, r.data[0] >> 16);
            self.ended |= make == SCAN_END && flags & 1 != 0;
            return;
        }
        check(r.kind == 0 && r.size == 48, b"a mouse's RAWINPUT is 48 bytes");
        check(r.device != 0, b"a device sent it");
        let at = (r.data[3] as i32, r.data[4] as i32);
        if self.events < EVENTS {
            check(at == motion(self.events), b"the counts come as they were sent, in order");
            self.device = r.device;
            self.events += 1;
        } else {
            self.rest += at.0;
        }
    }
}

fn cursor() -> [i32; 2] {
    let mut p = [0; 2];
    // SAFETY: a valid point.
    unsafe { GetCursorPos(&mut p) };
    p
}

fn at_edge() -> bool {
    let [x, y] = cursor();
    x == CLIP[2] - 1 && (CLIP[1]..CLIP[3]).contains(&y)
}

fn register(h: usize, mouse: u32) {
    let list = [Device { page: 1, usage: 6, flags: 0, target: h }, Device { page: 1, usage: 2, flags: mouse, target: h }];
    // SAFETY: two valid records.
    check(unsafe { RegisterRawInputDevices(list.as_ptr(), 2, size_of::<Device>() as u32) } != 0, b"RegisterRawInputDevices");
}

/// Part 1: a message for each event.
fn messages() {
    let mut seen = Seen::default();
    let mut m = Msg::default();
    // SAFETY: plain window calls with valid structures.
    unsafe {
        while !seen.ended && GetMessageW(&mut m, 0, 0, 0) > 0 {
            if m.message == WM_TIMER {
                check(false, b"the input ends within the time limit");
                break;
            }
            if m.message == WM_INPUT {
                let mut r = Raw::default();
                let mut size = size_of::<Raw>() as u32;
                let n = GetRawInputData(m.lparam, RID_INPUT, &mut r, &mut size, HEADER);
                check(n == r.size && m.wparam == 0, b"GetRawInputData");
                seen.take(&r);
                check(at_edge(), b"the cursor stays at the edge of its clip");
            }
            DispatchMessageW(&m);
        }
    }
    check(seen.events == EVENTS, b"every event has a WM_INPUT");
    check(seen.rest == 300, b"the injected mouse's counts add up");
}

/// Part 2: batches, no other mouse messages, and the device's coming and
/// going.
fn batches() {
    let mut seen = Seen::default();
    let mut batch = [Raw::default(); 64];
    let (mut came, mut went) = (0, 0);
    // SAFETY: plain window calls with valid structures.
    unsafe {
        let mut late = false;
        while !(seen.ended && went != 0) && !late {
            MsgWaitForMultipleObjects(0, 0, 0, 1000, QS_ALLINPUT);
            loop {
                let mut size = size_of_val(&batch) as u32;
                let n = GetRawInputBuffer(batch.as_mut_ptr(), &mut size, HEADER);
                if n == 0 || n == u32::MAX {
                    check(n == 0, b"GetRawInputBuffer");
                    break;
                }
                // (Keyboards' records are shorter: each says its size.)
                let mut at = batch.as_ptr().cast::<u8>();
                for _ in 0..n {
                    let size = at.add(4).cast::<u32>().read() as usize;
                    let mut r = Raw::default();
                    core::ptr::copy_nonoverlapping(at, (&raw mut r).cast::<u8>(), size.min(size_of::<Raw>()));
                    seen.take(&r);
                    at = at.add((size + 7) & !7);
                }
            }
            let mut m = Msg::default();
            // (What GetRawInputBuffer took has no WM_INPUT any more; one
            // that comes after it is left for the next round.)
            while PeekMessageW(&mut m, 0, 0, WM_INPUT_DEVICE_CHANGE, PM_REMOVE) != 0 || PeekMessageW(&mut m, 0, WM_INPUT + 1, u32::MAX, PM_REMOVE) != 0 {
                match m.message {
                    WM_INPUT_DEVICE_CHANGE if m.wparam == 1 => came = m.lparam as usize,
                    WM_INPUT_DEVICE_CHANGE => went = m.lparam as usize,
                    WM_TIMER => late = true,
                    WM_MOUSEFIRST..=WM_MOUSELAST => check(false, b"no mouse messages with RIDEV_NOLEGACY"),
                    _ => {}
                }
                DispatchMessageW(&m);
            }
        }
        check(!late, b"the second part ends within the time limit");
    }
    check(seen.events == EVENTS, b"every event is in a buffer");
    check(came != 0 && came == seen.device && went == seen.device, b"the device was announced, and its removal");
    check(at_edge(), b"the cursor is still at the edge");
}

/// The program's entry point.
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let class: [u16; 4] = [b'r' as u16, b'a' as u16, b'w' as u16, 0];
    // SAFETY: plain window calls with valid structures.
    unsafe {
        let instance = GetModuleHandleW(0);
        let c = WndClassW { style: 0, wndproc: DefWindowProcW, cls_extra: 0, wnd_extra: 0, instance, icon: 0, cursor: 0, background: 0, menu_name: 0, class_name: class.as_ptr() };
        RegisterClassW(&c);
        let h = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), WS_POPUP | WS_VISIBLE, 100, 100, 400, 300, 0, 0, instance, 0);
        check(h != 0 && SetForegroundWindow(h) != 0, b"a window in front");
        check(ClipCursor(&CLIP) != 0, b"ClipCursor");
        SetCursorPos(5000, 200);
        check(cursor() == [CLIP[2] - 1, 200], b"SetCursorPos stops at the clip's edge");
        check(ShowCursor(0) == -1, b"ShowCursor");
        SetTimer(0, 0, 60_000, 0);
        register(h, 0);
        messages();
        register(h, RIDEV_NOLEGACY | RIDEV_DEVNOTIFY);
        batches();
    }
    let failures = FAILURES.load(Ordering::Relaxed);
    out(if failures == 0 { b"w32raw: all checks passed\r\n" } else { b"w32raw: some checks FAILED\r\n" });
    // SAFETY: the program ends.
    unsafe { ExitProcess(failures) }
}
