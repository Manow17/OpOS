//! The cost of messages, for the kernel's self-tests (which run it from the
//! initrd and expect exit code 0; otherwise it is the number of failed
//! checks) and for comparing with Windows (the same program runs there).
//! It prints one `OPOS-METRIC user32_ns ...` line: nanoseconds a
//! SendMessage to a window of the same thread, a SendMessage to a window
//! of another thread (which waits in GetMessage), a PostMessage followed
//! by the PeekMessage that takes it, a key pressed and released with
//! SendInput until its WM_KEYUP is taken (through the raw input thread;
//! the key is F24, which programs ignore, and none is sent unless the
//! program's window has the foreground: else 0), and GetKeyState and
//! GetAsyncKeyState.

#![no_std]
#![no_main]

use core::sync::atomic::{AtomicUsize, Ordering};
use opos_dllmem as _;
use opos_dllrt as _;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> usize;
    fn WriteFile(h: usize, buf: *const u8, len: u32, written: *mut u32, overlapped: usize) -> i32;
    fn ExitProcess(code: u32) -> !;
    fn CreateThread(sa: usize, stack: usize, start: extern "system" fn(usize) -> u32, parameter: usize, flags: u32, id: *mut u32) -> usize;
    fn CreateEventW(sa: usize, manual: i32, initial: i32, name: usize) -> usize;
    fn SetEvent(h: usize) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn QueryPerformanceCounter(c: *mut i64) -> i32;
    fn QueryPerformanceFrequency(f: *mut i64) -> i32;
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

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegisterClassW(c: *const WndClassW) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, cx: i32, cy: i32, parent: usize, menu: usize, instance: usize, param: usize) -> usize;
    fn DestroyWindow(h: usize) -> i32;
    fn DefWindowProcW(h: usize, m: u32, wp: usize, lp: isize) -> isize;
    fn SendMessageW(h: usize, m: u32, wp: usize, lp: isize) -> isize;
    fn PostMessageW(h: usize, m: u32, wp: usize, lp: isize) -> i32;
    fn PeekMessageW(m: *mut Msg, h: usize, min: u32, max: u32, flags: u32) -> i32;
    fn GetMessageW(m: *mut Msg, h: usize, min: u32, max: u32) -> i32;
    fn DispatchMessageW(m: *const Msg) -> isize;
    fn PostQuitMessage(code: i32);
    fn SetForegroundWindow(h: usize) -> i32;
    fn GetForegroundWindow() -> usize;
    fn SetFocus(h: usize) -> usize;
    fn GetFocus() -> usize;
    fn SendInput(count: u32, inputs: *const Input, size: i32) -> u32;
    fn GetKeyState(vk: i32) -> i16;
    fn GetAsyncKeyState(vk: i32) -> i16;
    fn MsgWaitForMultipleObjects(count: u32, handles: *const usize, all: i32, ms: u32, mask: u32) -> u32;
}

/// INPUT for a key (40 bytes on x64; the union starts at offset 8).
#[repr(C)]
struct Input {
    kind: u32,
    pad0: u32,
    vk: u16,
    scan: u16,
    flags: u32,
    time: u32,
    extra: usize,
    pad: [u8; 8],
}

const _: () = assert!(size_of::<Input>() == 40);

const INPUT_KEYBOARD: u32 = 1;
const KEYEVENTF_KEYUP: u32 = 2;
const VK_F24: u16 = 0x87;
const WM_KEYDOWN: u32 = 0x100;
const WM_KEYUP: u32 = 0x101;
const WS_VISIBLE: u32 = 0x1000_0000;
const QS_ALLINPUT: u32 = 0x04FF;
const WAIT_TIMEOUT: u32 = 0x102;

const WM_USER: u32 = 0x400;
const WS_POPUP: u32 = 0x8000_0000;
const HWND_MESSAGE: usize = (-3isize) as usize;
const PM_REMOVE: u32 = 1;

static FAILURES: AtomicUsize = AtomicUsize::new(0);
static REMOTE: AtomicUsize = AtomicUsize::new(0);

fn out(s: &[u8]) {
    let mut n = 0u32;
    // SAFETY: a valid buffer; the standard output handle.
    unsafe { WriteFile(GetStdHandle(-11i32 as u32), s.as_ptr(), s.len() as u32, &mut n, 0) };
}

fn num(mut v: u64, buf: &mut [u8; 24]) -> &[u8] {
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    &buf[i..]
}

fn check(ok: bool, what: &[u8]) {
    if !ok {
        FAILURES.fetch_add(1, Ordering::Relaxed);
        out(b"FAILED: ");
        out(what);
        out(b"\r\n");
    }
}

unsafe extern "system" fn proc_(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    if m == WM_USER {
        return wp as isize + 1;
    }
    if m == WM_USER + 1 {
        // SAFETY: a plain call.
        unsafe { PostQuitMessage(0) };
        return 0;
    }
    // SAFETY: a plain call.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

fn wide(s: &str, buf: &mut [u16; 32]) -> *const u16 {
    for (i, c) in s.encode_utf16().enumerate() {
        buf[i] = c;
    }
    buf[s.len()] = 0;
    buf.as_ptr()
}

extern "system" fn receiver(ready: usize) -> u32 {
    let mut cls = [0u16; 32];
    // SAFETY: plain user32 calls with valid arguments.
    unsafe {
        let h = CreateWindowExW(0, wide("W32Msg", &mut cls), core::ptr::null(), WS_POPUP, 0, 0, 1, 1, HWND_MESSAGE, 0, 0, 0);
        REMOTE.store(h, Ordering::Release);
        SetEvent(ready);
        let mut m = Msg::default();
        while GetMessageW(&mut m, 0, 0, 0) > 0 {
            DispatchMessageW(&m);
        }
        DestroyWindow(h);
    }
    0
}

fn now() -> i64 {
    let mut c = 0;
    // SAFETY: a valid out value.
    unsafe { QueryPerformanceCounter(&mut c) };
    c
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let mut cls = [0u16; 32];
    let mut freq = 0i64;
    // SAFETY: plain kernel32 and user32 calls with valid arguments.
    unsafe {
        QueryPerformanceFrequency(&mut freq);
        let c = WndClassW {
            style: 0,
            wndproc: proc_,
            cls_extra: 0,
            wnd_extra: 0,
            instance: GetModuleHandleW(0),
            icon: 0,
            cursor: 0,
            background: 0,
            menu_name: 0,
            class_name: wide("W32Msg", &mut cls),
        };
        check(RegisterClassW(&c) != 0, b"RegisterClassW");
        let h = CreateWindowExW(0, c.class_name, core::ptr::null(), WS_POPUP, 0, 0, 1, 1, HWND_MESSAGE, 0, 0, 0);
        check(h != 0, b"CreateWindowExW");
        let ns = |ticks: i64, n: u64| (ticks as u64).saturating_mul(1_000_000_000) / (freq.max(1) as u64) / n;

        // SendMessage within the thread.
        const SAME: u64 = 20_000;
        let mut sum = 0u64;
        let t0 = now();
        for i in 0..SAME {
            sum += SendMessageW(h, WM_USER, i as usize, 0) as u64;
        }
        let same = ns(now() - t0, SAME);
        check(sum == SAME * (SAME + 1) / 2, b"same-thread results");

        // SendMessage to another thread.
        let ready = CreateEventW(0, 0, 0, 0);
        let t = CreateThread(0, 0, receiver, ready, 0, core::ptr::null_mut());
        WaitForSingleObject(ready, 10_000);
        let r = REMOTE.load(Ordering::Acquire);
        check(r != 0, b"the other thread's window");
        const CROSS: u64 = 5_000;
        let mut sum = 0u64;
        let t0 = now();
        for i in 0..CROSS {
            sum += SendMessageW(r, WM_USER, i as usize, 0) as u64;
        }
        let cross = ns(now() - t0, CROSS);
        check(sum == CROSS * (CROSS + 1) / 2, b"cross-thread results");
        SendMessageW(r, WM_USER + 1, 0, 0);
        check(WaitForSingleObject(t, 10_000) == 0, b"the other thread ended");

        // PostMessage and the PeekMessage that takes it.
        const POST: u64 = 20_000;
        let mut m = Msg::default();
        let mut got = 0u64;
        let t0 = now();
        for i in 0..POST {
            PostMessageW(h, WM_USER + 2, i as usize, 0);
            if PeekMessageW(&mut m, 0, 0, 0, PM_REMOVE) != 0 && m.message == WM_USER + 2 {
                got += 1;
            }
        }
        let post = ns(now() - t0, POST);
        check(got == POST, b"posted messages");
        DestroyWindow(h);

        // A key through SendInput, the raw input thread and the queue, to
        // a window of this thread with the focus.
        let k = CreateWindowExW(0, c.class_name, core::ptr::null(), WS_POPUP | WS_VISIBLE, 0, 0, 8, 8, 0, 0, 0, 0);
        check(k != 0, b"CreateWindowExW (visible)");
        SetForegroundWindow(k);
        SetFocus(k);
        while PeekMessageW(&mut m, 0, 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&m);
        }
        const KEYS: u64 = 2_000;
        let mut key = 0;
        if GetForegroundWindow() == k {
            let ev = |flags| Input { kind: INPUT_KEYBOARD, pad0: 0, vk: VK_F24, scan: 0, flags, time: 0, extra: 0, pad: [0; 8] };
            let pair = [ev(0), ev(KEYEVENTF_KEYUP)];
            let (mut downs, mut ups, mut other, mut seen, mut last) = (0u64, 0u64, 0u32, 0u64, 0u32);
            let t0 = now();
            'keys: for _ in 0..KEYS {
                if SendInput(2, pair.as_ptr(), size_of::<Input>() as i32) != 2 {
                    check(false, b"SendInput");
                    break;
                }
                loop {
                    if PeekMessageW(&mut m, 0, 0, 0, PM_REMOVE) == 0 {
                        if MsgWaitForMultipleObjects(0, core::ptr::null(), 0, 2_000, QS_ALLINPUT) == WAIT_TIMEOUT {
                            break 'keys;
                        }
                        continue;
                    }
                    DispatchMessageW(&m);
                    seen += 1;
                    last = m.message;
                    if m.wparam != usize::from(VK_F24) {
                        continue;
                    }
                    match m.message {
                        WM_KEYDOWN => downs += 1,
                        WM_KEYUP => {
                            ups += 1;
                            break;
                        }
                        _ => other = m.message,
                    }
                }
            }
            key = ns(now() - t0, KEYS);
            if other != 0 {
                let mut b = [0u8; 24];
                out(b"F24 came as message ");
                out(num(u64::from(other), &mut b));
                out(b"\r\n");
            }
            if downs != KEYS || ups != KEYS {
                // What the thread saw, for the failure below.
                let mut b = [0u8; 24];
                for (what, v) in [
                    (&b"keys down "[..], downs),
                    (b", up ", ups),
                    (b"; messages taken ", seen),
                    (b", the last ", u64::from(last)),
                    (b"; focus ", GetFocus() as u64),
                    (b", foreground ", GetForegroundWindow() as u64),
                    (b", window ", k as u64),
                    (b", F24's async state ", u64::from(GetAsyncKeyState(i32::from(VK_F24)) as u16)),
                ] {
                    out(what);
                    out(num(v, &mut b));
                }
                out(b"\r\n");
            }
            check(downs == KEYS && ups == KEYS, b"keys through SendInput");
        }
        DestroyWindow(k);

        // The key state.
        const STATES: u64 = 20_000;
        let mut down = 0;
        let t0 = now();
        for i in 0..STATES {
            down += i32::from(GetKeyState(0x10 + (i % 2) as i32) < 0);
        }
        let key_state = ns(now() - t0, STATES);
        let t0 = now();
        for i in 0..STATES {
            down += i32::from(GetAsyncKeyState(0x10 + (i % 2) as i32) < 0);
        }
        let async_state = ns(now() - t0, STATES);
        let _ = down;

        let mut b = [0u8; 24];
        out(b"OPOS-METRIC user32_ns send_same_thread=");
        out(num(same, &mut b));
        out(b" send_cross_thread=");
        out(num(cross, &mut b));
        out(b" post_peek=");
        out(num(post, &mut b));
        out(b" sendinput_key=");
        out(num(key, &mut b));
        out(b" getkeystate=");
        out(num(key_state, &mut b));
        out(b" getasynckeystate=");
        out(num(async_state, &mut b));
        out(b"\r\n");
        ExitProcess(FAILURES.load(Ordering::Relaxed) as u32)
    }
}
