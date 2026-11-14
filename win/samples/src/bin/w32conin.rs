//! Console input for OpOS's shell test, which types at it over the serial
//! port. First a console write longer than one kernel request (40000
//! characters of WriteConsoleW); then a line read with echo (ReadConsoleW),
//! the input handle signaled
//! and a raw-mode read, a line read with ReadFile, a Ctrl+C handled by a
//! handler that runs on a new thread, and a last Ctrl+C with no handler,
//! which ends the process with STATUS_CONTROL_C_EXIT.

#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU32, Ordering};
use opos_dllmem as _;
use opos_dllrt as _;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> usize;
    fn WriteFile(h: usize, buf: *const u8, len: u32, written: *mut u32, overlapped: usize) -> i32;
    fn ReadFile(h: usize, buf: *mut u8, len: u32, read: *mut u32, overlapped: usize) -> i32;
    fn ReadConsoleW(h: usize, buf: *mut u16, n: u32, read: *mut u32, control: usize) -> i32;
    fn WriteConsoleW(h: usize, buf: *const u16, n: u32, written: *mut u32, reserved: usize) -> i32;
    fn GetConsoleMode(h: usize, mode: *mut u32) -> i32;
    fn SetConsoleMode(h: usize, mode: u32) -> i32;
    fn SetConsoleCtrlHandler(handler: usize, add: i32) -> i32;
    fn CreateEventW(sa: usize, manual: i32, initial: i32, name: *const u16) -> usize;
    fn SetEvent(h: usize) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn GetCurrentThreadId() -> u32;
    fn ExitProcess(code: u32) -> !;
    fn Sleep(ms: u32);
}

const STD_INPUT: u32 = -10i32 as u32;
const STD_OUTPUT: u32 = -11i32 as u32;

fn out(s: &[u8]) {
    let mut n = 0u32;
    // SAFETY: a valid buffer; the standard output handle.
    unsafe { WriteFile(GetStdHandle(STD_OUTPUT), s.as_ptr(), s.len() as u32, &mut n, 0) };
}

fn out_num(mut v: u64) {
    let mut b = [0u8; 20];
    let mut i = b.len();
    loop {
        i -= 1;
        b[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    out(&b[i..]);
}

/// Prints UTF-16 text (ASCII only) without its CR LF.
fn out_wide(w: &[u16]) {
    for &c in w {
        if c != 13 && c != 10 {
            out(&[if c < 128 { c as u8 } else { b'?' }]);
        }
    }
}

static EVENT: AtomicU32 = AtomicU32::new(u32::MAX);
static HANDLER_THREAD: AtomicU32 = AtomicU32::new(0);
static DONE: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

extern "system" fn handler(event: u32) -> i32 {
    EVENT.store(event, Ordering::SeqCst);
    // SAFETY: plain calls.
    unsafe {
        HANDLER_THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
        SetEvent(DONE.load(Ordering::SeqCst));
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    // SAFETY: plain kernel32 calls with valid arguments.
    unsafe {
        // 500 lines of 79 dots: 40000 characters, 80000 bytes.
        let mut big = [0u16; 40000];
        for (i, c) in big.iter_mut().enumerate() {
            *c = if i % 80 == 79 { 10 } else { u16::from(b'.') };
        }
        let mut n = 0u32;
        let ok = WriteConsoleW(GetStdHandle(STD_OUTPUT), big.as_ptr(), big.len() as u32, &mut n, 0);
        out(b"conin: big write ok ");
        out_num(ok as u64);
        out(b" chars ");
        out_num(u64::from(n));
        out(b"\n");

        let input = GetStdHandle(STD_INPUT);
        let mut mode = 0;
        GetConsoleMode(input, &mut mode);
        out(b"conin: mode ");
        out_num(u64::from(mode));
        out(b"\nconin: type a line\n");
        let mut buf = [0u16; 100];
        let mut n = 0u32;
        let ok = ReadConsoleW(input, buf.as_mut_ptr(), buf.len() as u32, &mut n, 0);
        out(b"conin: line [");
        out_wide(&buf[..n as usize]);
        out(b"] ok ");
        out_num(ok as u64);
        out(b" chars ");
        out_num(u64::from(n));
        out(b"\n");

        // Raw mode: what has been typed, without waiting for Enter.
        SetConsoleMode(input, 0x1);
        out(b"conin: raw mode, type xyz\n");
        let w = WaitForSingleObject(input, 60_000);
        out(b"conin: input handle signaled ");
        out_num(u64::from(w));
        out(b"\n");
        let mut got = [0u16; 8];
        let mut have = 0usize;
        while have < 3 {
            let mut n = 0u32;
            if ReadConsoleW(input, got.as_mut_ptr().add(have), (got.len() - have) as u32, &mut n, 0) == 0 || n == 0 {
                break;
            }
            have += n as usize;
        }
        out(b"conin: raw [");
        out_wide(&got[..have]);
        out(b"]\n");
        SetConsoleMode(input, mode);

        // Ctrl+C to a handler, which runs on another thread.
        let done = CreateEventW(0, 1, 0, core::ptr::null());
        DONE.store(done, Ordering::SeqCst);
        SetConsoleCtrlHandler(handler as *const () as usize, 1);
        out(b"conin: press ctrl-c\n");
        let w = WaitForSingleObject(done, 60_000);
        let other = HANDLER_THREAD.load(Ordering::SeqCst) != GetCurrentThreadId();
        out(b"conin: handler ran ");
        out_num(u64::from(w));
        out(b" event ");
        out_num(u64::from(EVENT.load(Ordering::SeqCst)));
        out(if other { b" on another thread\n" } else { b" on this thread\n" });

        // A line through ReadFile: bytes in the input code page.
        out(b"conin: type another line\n");
        let mut bytes = [0u8; 64];
        let mut n = 0u32;
        let ok = ReadFile(input, bytes.as_mut_ptr(), bytes.len() as u32, &mut n, 0);
        out(b"conin: file read [");
        out(&bytes[..(n as usize).saturating_sub(2)]);
        out(b"] ok ");
        out_num(ok as u64);
        out(b" bytes ");
        out_num(u64::from(n));
        out(b"\n");

        // No handler left: the default one ends the process.
        SetConsoleCtrlHandler(handler as *const () as usize, 0);
        out(b"conin: ctrl-c again ends me\n");
        Sleep(60_000);
        out(b"conin: still running\n");
        ExitProcess(1)
    }
}
