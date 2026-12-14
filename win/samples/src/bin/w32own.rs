//! Whose clipboard, atoms and queues a program's system calls touch, for
//! the kernel's self-tests (which run it from the initrd and expect exit
//! code 0; otherwise it is the number of failed checks, each also
//! printed). It calls win32u's services itself, as a hostile program
//! could, where user32 never would:
//!
//! * CLIPBOARD CB_DISOWN of another thread's window (the owner's) and of
//!   no window: refused, the delayed format and the owner stay;
//! * CB_RENDER by a thread that has not opened the clipboard: refused;
//!   one begun by a thread that then ends stops with it (the sequence
//!   number grows again for the next SetClipboardData);
//! * ATOM_DELETE on the user table (a registered message): refused, the
//!   name stays;
//! * SendNotifyMessage to a thread that does not look at its queue:
//!   ERROR_NOT_ENOUGH_QUOTA after 100000 messages waiting, and the thread
//!   then gets them all.
//!
//! None of this is Windows's behaviour to compare: Windows's win32k
//! services have other numbers and arguments.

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
    fn CloseHandle(h: usize) -> i32;
    fn GetModuleHandleW(name: usize) -> usize;
    fn GetLastError() -> u32;
    fn GlobalAlloc(flags: u32, bytes: usize) -> usize;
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
    fn PeekMessageW(m: *mut Msg, h: usize, min: u32, max: u32, flags: u32) -> i32;
    fn DispatchMessageW(m: *const Msg) -> isize;
    fn SendNotifyMessageW(h: usize, m: u32, wp: usize, lp: isize) -> i32;
    fn OpenClipboard(h: usize) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, h: usize) -> usize;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn GetClipboardOwner() -> usize;
    fn GetClipboardSequenceNumber() -> u32;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn GetClipboardFormatNameW(format: u32, buf: *mut u16, len: i32) -> i32;
}

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtUserClipboard(op: usize, a: usize, b: usize, c: usize, out: usize) -> i32;
    fn NtUserAtom(table: usize, op: usize, name: usize, len: usize, buffer: usize, out: usize) -> i32;
}

const CB_RENDER: usize = 8;
const CB_DISOWN: usize = 15;
const ATOM_USER: usize = 0;
const ATOM_DELETE: usize = 2;
const CF_TEXT: u32 = 1;
const CF_PRIVATEFIRST: u32 = 0x200;
const WM_USER: u32 = 0x400;
const HWND_MESSAGE: usize = (-3isize) as usize;
const PM_REMOVE: u32 = 1;
const GMEM_MOVEABLE: u32 = 2;
const ERROR_NOT_ENOUGH_QUOTA: u32 = 1816;
const NOTIFY_LIMIT: usize = 100_000;

static FAILURES: AtomicUsize = AtomicUsize::new(0);
static OWNER: AtomicUsize = AtomicUsize::new(0);
static STATUS: AtomicUsize = AtomicUsize::new(0);
static RECEIVER: AtomicUsize = AtomicUsize::new(0);
static GOT: AtomicUsize = AtomicUsize::new(0);
static GO: AtomicUsize = AtomicUsize::new(0);
static MADE: AtomicUsize = AtomicUsize::new(0);

fn out(s: &[u8]) {
    let mut n = 0u32;
    // SAFETY: a valid buffer; the standard output handle.
    unsafe { WriteFile(GetStdHandle(-11i32 as u32), s.as_ptr(), s.len() as u32, &mut n, 0) };
}

fn check(ok: bool, what: &[u8]) {
    if !ok {
        FAILURES.fetch_add(1, Ordering::Relaxed);
        out(b"FAILED: ");
        out(what);
        out(b"\r\n");
    }
}

unsafe extern "system" fn proc(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    if m == WM_USER {
        GOT.fetch_add(1, Ordering::Relaxed);
        return 0;
    }
    // SAFETY: passed on.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// Runs `f` on a thread of its own and waits for it.
fn on_thread(f: extern "system" fn(usize) -> u32) {
    // SAFETY: plain calls.
    unsafe {
        let t = CreateThread(0, 0, f, 0, 0, core::ptr::null_mut());
        WaitForSingleObject(t, 30_000);
        CloseHandle(t);
    }
}

extern "system" fn disown_others(_: usize) -> u32 {
    let mut state = [0u8; 48];
    // SAFETY: the window is another thread's; the state block is ours.
    let s = unsafe { NtUserClipboard(CB_DISOWN, OWNER.load(Ordering::Relaxed), 0, 0, state.as_mut_ptr() as usize) };
    // SAFETY: as above, with no window.
    let s0 = unsafe { NtUserClipboard(CB_DISOWN, 0, 0, 0, state.as_mut_ptr() as usize) };
    STATUS.store(usize::from(s < 0 && s0 < 0), Ordering::Relaxed);
    0
}

extern "system" fn render_unopened(_: usize) -> u32 {
    let mut owner = 0u64;
    // SAFETY: plain call; the out block is ours.
    let s = unsafe { NtUserClipboard(CB_RENDER, 1, CF_TEXT as usize, 0, &mut owner as *mut u64 as usize) };
    STATUS.store(usize::from(s < 0), Ordering::Relaxed);
    if s >= 0 {
        // (The code before the fix: end what was begun.)
        // SAFETY: plain call.
        unsafe { NtUserClipboard(CB_RENDER, 0, 0, 0, &mut owner as *mut u64 as usize) };
    }
    0
}

extern "system" fn render_and_end(_: usize) -> u32 {
    let mut owner = 0u64;
    // SAFETY: plain calls; the out block is ours.
    unsafe {
        let opened = OpenClipboard(0) != 0;
        let s = NtUserClipboard(CB_RENDER, 1, CF_TEXT as usize, 0, &mut owner as *mut u64 as usize);
        STATUS.store(usize::from(opened && s >= 0), Ordering::Relaxed);
    }
    // The thread ends rendering, with the clipboard open.
    0
}

extern "system" fn receiver(_: usize) -> u32 {
    let name: [u16; 7] = [b'w' as u16, b'3' as u16, b'2' as u16, b'o' as u16, b'w' as u16, b'n' as u16, 0];
    // SAFETY: plain calls; the class was registered by the main thread.
    unsafe {
        let h = CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0, 0, 0, 10, 10, HWND_MESSAGE, 0, GetModuleHandleW(0), 0);
        RECEIVER.store(h, Ordering::Relaxed);
        SetEvent(MADE.load(Ordering::Relaxed));
        WaitForSingleObject(GO.load(Ordering::Relaxed), 120_000);
        let mut m = Msg::default();
        while PeekMessageW(&mut m, 0, 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&m);
        }
        DestroyWindow(h);
    }
    0
}

/// SetClipboardData of a small block of text as `owner`: the sequence
/// number's growth (EmptyClipboard, SetClipboardData and the formats
/// CloseClipboard adds).
fn set_text(owner: usize) -> u32 {
    // SAFETY: plain calls.
    unsafe {
        let before = GetClipboardSequenceNumber();
        OpenClipboard(owner);
        EmptyClipboard();
        let mem = GlobalAlloc(GMEM_MOVEABLE, 4);
        SetClipboardData(CF_PRIVATEFIRST, mem);
        CloseClipboard();
        GetClipboardSequenceNumber().wrapping_sub(before)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    // SAFETY: plain user32, kernel32 and win32u calls with valid arguments.
    unsafe {
        let name: [u16; 7] = [b'w' as u16, b'3' as u16, b'2' as u16, b'o' as u16, b'w' as u16, b'n' as u16, 0];
        let wc = WndClassW { style: 0, wndproc: proc, cls_extra: 0, wnd_extra: 0, instance: GetModuleHandleW(0), icon: 0, cursor: 0, background: 0, menu_name: 0, class_name: name.as_ptr() };
        check(RegisterClassW(&wc) != 0, b"RegisterClassW");
        let owner = CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0, 0, 0, 10, 10, HWND_MESSAGE, 0, GetModuleHandleW(0), 0);
        check(owner != 0, b"CreateWindowExW");
        OWNER.store(owner, Ordering::Relaxed);

        // CB_DISOWN by another thread.
        check(OpenClipboard(owner) != 0 && EmptyClipboard() != 0, b"OpenClipboard, EmptyClipboard");
        SetClipboardData(CF_TEXT, 0);
        check(CloseClipboard() != 0, b"CloseClipboard");
        check(GetClipboardOwner() == owner && IsClipboardFormatAvailable(CF_TEXT) != 0, b"the delayed format is set");
        on_thread(disown_others);
        check(STATUS.load(Ordering::Relaxed) == 1, b"CB_DISOWN of another thread's window, or of none, is refused");
        check(GetClipboardOwner() == owner, b"the owner stays");
        check(IsClipboardFormatAvailable(CF_TEXT) != 0, b"the delayed format stays");

        // CB_RENDER.
        let normal = set_text(owner);
        on_thread(render_unopened);
        check(STATUS.load(Ordering::Relaxed) == 1, b"CB_RENDER without the clipboard open is refused");
        on_thread(render_and_end);
        check(STATUS.load(Ordering::Relaxed) == 1, b"CB_RENDER with the clipboard open");
        let after = set_text(owner);
        check(after == normal, b"a rendering ends with its thread (the sequence number grows again)");

        // The user atom table.
        let msg_name: [u16; 12] = [b'w' as u16, b'3' as u16, b'2' as u16, b'o' as u16, b'w' as u16, b'n' as u16, b' ' as u16, b'a' as u16, b't' as u16, b'o' as u16, b'm' as u16, 0];
        let m = RegisterWindowMessageW(msg_name.as_ptr());
        check(m >= 0xC000, b"RegisterWindowMessageW");
        let mut gone = 0u64;
        let s = NtUserAtom(ATOM_USER, ATOM_DELETE, m as usize, 0, 0, &mut gone as *mut u64 as usize);
        check(s < 0, b"ATOM_DELETE on the user table is refused");
        let mut buf = [0u16; 32];
        check(GetClipboardFormatNameW(m, buf.as_mut_ptr(), 32) == 11, b"the registered name stays");
        check(RegisterWindowMessageW(msg_name.as_ptr()) == m, b"the registered message keeps its number");

        // SendNotifyMessage to a thread that does not look.
        MADE.store(CreateEventW(0, 0, 0, 0), Ordering::Relaxed);
        GO.store(CreateEventW(0, 0, 0, 0), Ordering::Relaxed);
        let t = CreateThread(0, 0, receiver, 0, 0, core::ptr::null_mut());
        WaitForSingleObject(MADE.load(Ordering::Relaxed), 30_000);
        let r = RECEIVER.load(Ordering::Relaxed);
        let mut sent = 0;
        let mut error = 0;
        for i in 0..NOTIFY_LIMIT + 10 {
            if SendNotifyMessageW(r, WM_USER, i, 0) == 0 {
                error = GetLastError();
                break;
            }
            sent += 1;
        }
        check(sent == NOTIFY_LIMIT && error == ERROR_NOT_ENOUGH_QUOTA, b"SendNotifyMessage stops at 100000 waiting, ERROR_NOT_ENOUGH_QUOTA");
        SetEvent(GO.load(Ordering::Relaxed));
        WaitForSingleObject(t, 120_000);
        CloseHandle(t);
        check(GOT.load(Ordering::Relaxed) == sent, b"the thread got every notification");

        DestroyWindow(owner);
        let failures = FAILURES.load(Ordering::Relaxed) as u32;
        out(if failures == 0 { b"w32own: all checks passed\r\n" } else { b"w32own: some checks FAILED\r\n" });
        ExitProcess(failures)
    }
}
