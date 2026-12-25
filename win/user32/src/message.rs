//! Messages: SendMessage and its variants, PostMessage, GetMessage,
//! PeekMessage, DispatchMessage, timers and the waits.
//!
//! The kernel keeps the queues (see kernel/src/gui/queue.rs for Windows's
//! rules). A message sent to a window of the calling thread is handed
//! straight to its procedure; one sent to another thread is queued there,
//! and while the sender waits the kernel hands it the messages other
//! threads send to it, which user32 passes to their procedures and answers
//! ([`incoming`]). Messages from another process whose lParam points at
//! data arrive with a copy of the data, which [`incoming`] points lParam
//! at, and what the procedure writes there goes back to the sender.

use crate::display;
use crate::procs::{self, WM_GETTEXT, WM_SETTEXT, WM_SETTINGCHANGE};
use crate::sys::*;
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use opos_winabi::user as abi;

// ------------------------------------------- the same-thread fast path ----
//
// A message sent to a window of the calling thread goes straight to its
// procedure. Finding the procedure takes a system call; each thread keeps
// the last window it sent to and that window's procedure, so that a run of
// sends to one window makes none. The entry holds while PROC_GEN has not
// moved: user32 moves it whenever a thread of the process changes a
// window procedure or a window is freed (only the process itself can do
// either to its windows, and only the owning thread destroys a window).

/// Moves whenever a cached procedure may have become wrong.
static PROC_GEN: AtomicU64 = AtomicU64::new(1);
/// The TLS slot of each thread's [`Fast`] (u32::MAX: none).
static TLS: AtomicU32 = AtomicU32::new(u32::MAX);

#[derive(Clone, Copy, Default)]
struct Fast {
    hwnd: usize,
    proc_: usize,
    unicode: bool,
    epoch: u64,
    /// The thread's own DPI awareness context (dpi.rs); 0: the process's.
    dpi: usize,
}

/// Every cached procedure is to be looked up again.
pub fn invalidate() {
    PROC_GEN.fetch_add(1, Ordering::AcqRel);
}

/// The calling thread's entry, made on first use.
fn fast() -> Option<&'static mut Fast> {
    let i = TLS.load(Ordering::Relaxed);
    if i == u32::MAX {
        return None;
    }
    // SAFETY: the slot holds null or this thread's Fast.
    let p = unsafe { TlsGetValue2(i) } as *mut Fast;
    if !p.is_null() {
        // SAFETY: this thread's own entry.
        return Some(unsafe { &mut *p });
    }
    let b = Box::into_raw(Box::new(Fast::default()));
    // SAFETY: our own slot.
    if unsafe { TlsSetValue(i, b as usize) } == 0 {
        // SAFETY: not handed out.
        drop(unsafe { Box::from_raw(b) });
        return None;
    }
    // SAFETY: just made, this thread's.
    Some(unsafe { &mut *b })
}

/// The calling thread's own DPI awareness context (0: it has none).
pub fn thread_dpi() -> Option<usize> {
    fast().map(|f| f.dpi)
}

/// Sets it; the one before.
pub fn set_thread_dpi(c: usize) -> usize {
    fast().map_or(0, |f| core::mem::replace(&mut f.dpi, c))
}

/// DLL_PROCESS_ATTACH: the TLS slot.
pub fn process_attach() {
    // SAFETY: a plain call.
    let i = unsafe { TlsAlloc() };
    TLS.store(i, Ordering::Relaxed);
}

/// DLL_THREAD_DETACH: the thread's entry goes.
pub fn thread_detach() {
    let i = TLS.load(Ordering::Relaxed);
    if i == u32::MAX {
        return;
    }
    // SAFETY: the slot holds null or this thread's Fast.
    let p = unsafe { TlsGetValue2(i) } as *mut Fast;
    if !p.is_null() {
        // SAFETY: as above; nothing uses it after this.
        unsafe {
            TlsSetValue(i, 0);
            drop(Box::from_raw(p));
        }
    }
}

const WM_COPYDATA: u32 = 0x004A;
const WM_NCCALCSIZE: u32 = 0x0083;
const WM_QUIT: u32 = 0x0012;
const WM_TIMER: u32 = 0x0113;
pub const HWND_BROADCAST: usize = 0xFFFF;

/// MSG.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Msg {
    pub hwnd: usize,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub pt: [i32; 2],
    pub private: u32,
}

pub type SendAsyncProc = unsafe extern "system" fn(usize, u32, usize, isize);
pub type TimerProc = unsafe extern "system" fn(usize, u32, usize, u32) -> isize;

const CB_GETLBTEXT: u32 = 0x0148;
const CB_GETLBTEXTLEN: u32 = 0x0149;
const LB_GETTEXT: u32 = 0x0189;
const LB_GETTEXTLEN: u32 = 0x018A;
/// LBS_ or CBS_OWNERDRAWFIXED and _OWNERDRAWVARIABLE.
const OWNER_DRAWN: u32 = 0x30;

/// Bytes of the buffer for a marshaled message's data kept on the stack.
const SMALL: usize = 512;

/// A buffer for marshaled data: on the stack, or on the heap once a
/// message needs more. Not cleared: the kernel writes what it hands over
/// (`out_len` bytes) and nothing else is read.
struct Buffer {
    small: [core::mem::MaybeUninit<u64>; SMALL / 8],
    big: Vec<u64>,
}

impl Buffer {
    fn new() -> Self {
        Self { small: [const { core::mem::MaybeUninit::uninit() }; SMALL / 8], big: Vec::new() }
    }

    fn set(&mut self, c: &mut abi::MsgCall) {
        if self.big.is_empty() {
            c.buffer = self.small.as_mut_ptr() as u64;
            c.buffer_cap = SMALL as u32;
        } else {
            c.buffer = self.big.as_mut_ptr() as u64;
            c.buffer_cap = (self.big.len() * 8) as u32;
        }
    }

    fn grow(&mut self, need: usize) {
        self.big = vec![0u64; need / 8 + 1];
    }
}

/// Hands a message another thread sent to its window's procedure and
/// answers it.
///
/// # Safety
/// `c` is what the kernel filled in for a sent message.
unsafe fn incoming(c: &abi::MsgCall) {
    let unicode_proc = c.out_flags & abi::UNICODE != 0;
    let ansi = c.out_flags & abi::SEND_ANSI != 0;
    let m = c.msg;
    let (hwnd, msg, wp) = (m.hwnd as usize, m.message, m.wparam as usize);
    let call = |lp: isize| -> isize {
        // SAFETY: the kernel gave the procedure; lParam is valid in this
        // process (the sender's, or our copy).
        crate::hooks::around(hwnd, msg, wp, lp, true, || unsafe { procs::call(c.proc as usize, unicode_proc, hwnd, msg, wp, lp, !ansi) })
    };
    display::before(hwnd, msg, wp);
    let mut reply: Vec<u8> = Vec::new();
    let r = if c.out_flags & abi::MSG_MARSHALED != 0 {
        let buf = c.buffer as *mut u8;
        let len = c.out_len as usize;
        let cs = if ansi { 1 } else { 2 };
        match msg {
            WM_SETTEXT | WM_SETTINGCHANGE => call(if len == 0 { 0 } else { buf as isize }),
            LB_GETTEXT | CB_GETLBTEXT => {
                // The list says how long the item is (its length, or 8 for
                // the number of an item without a string).
                let ask = if msg == LB_GETTEXT { LB_GETTEXTLEN } else { CB_GETLBTEXTLEN };
                // SAFETY: a message without pointers for the same window.
                let n = unsafe { procs::call(c.proc as usize, unicode_proc, hwnd, ask, wp, 0, !ansi) };
                match usize::try_from(n).ok().and_then(|n| procs::text_room(n, 2)) {
                    Some(room) => {
                        let mut tmp = vec![0u8; room.max(16)];
                        let r = call(tmp.as_mut_ptr() as isize);
                        let strings = if msg == LB_GETTEXT { 0x40 } else { 0x200 };
                        let style = crate::controls::style(hwnd);
                        let number = style & OWNER_DRAWN != 0 && style & strings == 0;
                        let given = match r {
                            ..0 => 0,
                            _ if number => 8,
                            _ => (r as usize + 1).saturating_mul(cs),
                        };
                        tmp.truncate(given);
                        reply = tmp;
                        r
                    }
                    None => n.min(-1),
                }
            }
            WM_GETTEXT => match procs::text_room(wp, cs) {
                // The sender's wParam, whatever it is: a buffer larger than
                // a message can carry back is answered with 0, as Windows
                // does (it once wrapped to a few bytes the text overran).
                Some(room) => {
                    let mut tmp = vec![0u8; room];
                    let r = call(tmp.as_mut_ptr() as isize);
                    let n = ((r.max(0) as usize) + 1).min(wp);
                    tmp.truncate(n * cs);
                    reply = tmp;
                    r
                }
                None => 0,
            },
            WM_COPYDATA => {
                if len >= 24 {
                    // SAFETY: our copy: COPYDATASTRUCT, then the data.
                    unsafe {
                        let cb = (buf.add(8) as *const u32).read_unaligned();
                        let data = if cb > 0 { buf.add(24) as usize } else { 0 };
                        (buf.add(16) as *mut usize).write_unaligned(data);
                    }
                }
                call(buf as isize)
            }
            _ => {
                if msg == WM_NCCALCSIZE && wp != 0 && len >= 96 {
                    // SAFETY: our copy: NCCALCSIZE_PARAMS, then the WINDOWPOS.
                    unsafe { (buf.add(48) as *mut usize).write_unaligned(buf.add(56) as usize) };
                }
                let r = call(buf as isize);
                // SAFETY: `len` bytes of our copy.
                reply = unsafe { core::slice::from_raw_parts(buf, len) }.to_vec();
                r
            }
        }
    } else {
        call(m.lparam as isize)
    };
    if msg == crate::clipboard::WM_DESTROYCLIPBOARD {
        // Another thread is emptying the clipboard: what this process gave
        // it goes.
        crate::clipboard::destroyed();
    }
    // SAFETY: the reply's bytes.
    unsafe { NtUserReplyMessage(r as usize, reply.as_ptr() as usize, reply.len(), 0) };
}

/// SendMessage and its variants (`flags` are `SEND_*`).
///
/// # Safety
/// The message's pointers are valid for the message.
pub unsafe fn send(hwnd: usize, msg: u32, wp: usize, lp: isize, flags: u32, timeout: u32, cb: usize, cb_data: usize) -> Result<isize, ()> {
    if hwnd == HWND_BROADCAST || hwnd as u32 == u32::MAX {
        // SAFETY: as for the caller.
        unsafe { broadcast(msg, wp, lp, flags, timeout) };
        return Ok(1);
    }
    let ansi = flags & abi::SEND_ANSI != 0;
    let plain = flags & !abi::SEND_ANSI == 0;
    let epoch = PROC_GEN.load(Ordering::Acquire);
    if plain && hwnd != 0 {
        if let Some(f) = fast() {
            if f.hwnd == hwnd && f.epoch == epoch {
                let (p, u) = (f.proc_, f.unicode);
                // SAFETY: the window's procedure, with the caller's message.
                return Ok(crate::hooks::around(hwnd, msg, wp, lp, false, || unsafe { procs::call(p, u, hwnd, msg, wp, lp, !ansi) }));
            }
        }
    }
    let mut buf = Buffer::new();
    let mut c = abi::MsgCall { hwnd: hwnd as u64, message: msg, flags, wparam: wp as u64, lparam: lp as u64, timeout, callback: cb as u64, callback_data: cb_data as u64, ..Default::default() };
    buf.set(&mut c);
    loop {
        // SAFETY: a valid call block.
        let s = unsafe { NtUserSendMessage(&mut c as *mut _ as usize) };
        if s == STATUS_TOO_SMALL {
            buf.grow(c.out_len as usize);
            buf.set(&mut c);
            continue;
        }
        check(s)?;
        match c.kind {
            abi::MSG_SAME_THREAD => {
                let unicode = c.out_flags & abi::UNICODE != 0;
                if plain {
                    if let Some(f) = fast() {
                        *f = Fast { hwnd, proc_: c.proc as usize, unicode, epoch, ..*f };
                    }
                }
                display::before(hwnd, msg, wp);
                // SAFETY: the window's procedure, with the caller's message.
                let r = crate::hooks::around(hwnd, msg, wp, lp, false, || unsafe { procs::call(c.proc as usize, unicode, hwnd, msg, wp, lp, !ansi) });
                if flags & abi::SEND_CALLBACK != 0 && cb != 0 {
                    // SAFETY: the caller's callback.
                    unsafe { core::mem::transmute::<usize, SendAsyncProc>(cb)(hwnd, msg, cb_data, r) };
                }
                return Ok(r);
            }
            abi::MSG_DONE => return Ok(c.result as isize),
            abi::MSG_SENT => {
                // SAFETY: a message for this thread.
                unsafe { incoming(&c) };
                buf.set(&mut c);
            }
            _ => return Ok(0),
        }
    }
}

/// A message for every top-level window.
unsafe fn broadcast(msg: u32, wp: usize, lp: isize, flags: u32, timeout: u32) {
    for h in crate::window::list(0, 0, false) {
        // SAFETY: as for the caller.
        let _ = unsafe { send(h, msg, wp, lp, flags | abi::SEND_TIMEOUT | abi::SEND_ABORT_IF_HUNG, if flags & abi::SEND_TIMEOUT != 0 { timeout } else { 5000 }, 0, 0) };
    }
}

fn ansi_flag(ansi: bool) -> u32 {
    if ansi { abi::SEND_ANSI } else { 0 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SendMessageW(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: the caller's message.
    unsafe { send(hwnd, msg, wp, lp, 0, 0, 0, 0) }.unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SendMessageA(hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: the caller's message.
    unsafe { send(hwnd, msg, wp, lp, abi::SEND_ANSI, 0, 0, 0) }.unwrap_or(0)
}

const SMTO_BLOCK: u32 = 1;
const SMTO_ABORTIFHUNG: u32 = 2;
const SMTO_NOTIMEOUTIFNOTHUNG: u32 = 8;

unsafe fn send_timeout(hwnd: usize, msg: u32, wp: usize, lp: isize, smto: u32, ms: u32, result: *mut usize, ansi: bool) -> isize {
    let mut flags = abi::SEND_TIMEOUT | ansi_flag(ansi);
    if smto & SMTO_BLOCK != 0 {
        flags |= abi::SEND_BLOCK;
    }
    if smto & SMTO_ABORTIFHUNG != 0 {
        flags |= abi::SEND_ABORT_IF_HUNG;
    }
    if smto & SMTO_NOTIMEOUTIFNOTHUNG != 0 {
        flags |= abi::SEND_NO_TIMEOUT_IF_NOT_HUNG;
    }
    // SAFETY: the caller's message.
    let r = unsafe { send(hwnd, msg, wp, lp, flags, ms, 0, 0) };
    if !result.is_null() {
        // SAFETY: the caller's out value.
        unsafe { result.write(r.unwrap_or(0) as usize) };
    }
    isize::from(r.is_ok())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SendMessageTimeoutW(hwnd: usize, msg: u32, wp: usize, lp: isize, flags: u32, ms: u32, result: *mut usize) -> isize {
    // SAFETY: forwarded.
    unsafe { send_timeout(hwnd, msg, wp, lp, flags, ms, result, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SendMessageTimeoutA(hwnd: usize, msg: u32, wp: usize, lp: isize, flags: u32, ms: u32, result: *mut usize) -> isize {
    // SAFETY: forwarded.
    unsafe { send_timeout(hwnd, msg, wp, lp, flags, ms, result, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SendNotifyMessageW(hwnd: usize, msg: u32, wp: usize, lp: isize) -> i32 {
    // SAFETY: the caller's message.
    i32::from(unsafe { send(hwnd, msg, wp, lp, abi::SEND_NOTIFY, 0, 0, 0) }.is_ok())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SendNotifyMessageA(hwnd: usize, msg: u32, wp: usize, lp: isize) -> i32 {
    // SAFETY: the caller's message.
    i32::from(unsafe { send(hwnd, msg, wp, lp, abi::SEND_NOTIFY | abi::SEND_ANSI, 0, 0, 0) }.is_ok())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SendMessageCallbackW(hwnd: usize, msg: u32, wp: usize, lp: isize, cb: usize, data: usize) -> i32 {
    // SAFETY: the caller's message and callback.
    i32::from(unsafe { send(hwnd, msg, wp, lp, abi::SEND_CALLBACK, 0, cb, data) }.is_ok())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SendMessageCallbackA(hwnd: usize, msg: u32, wp: usize, lp: isize, cb: usize, data: usize) -> i32 {
    // SAFETY: the caller's message and callback.
    i32::from(unsafe { send(hwnd, msg, wp, lp, abi::SEND_CALLBACK | abi::SEND_ANSI, 0, cb, data) }.is_ok())
}

// ---------------------------------------------------------- posting ----

fn post(hwnd: usize, msg: u32, wp: usize, lp: isize, flags: u32) -> i32 {
    // SAFETY: plain values.
    let s = unsafe { NtUserPostMessage(hwnd, msg as usize, wp, lp as usize, flags as usize) };
    i32::from(check(s).is_ok())
}

#[unsafe(no_mangle)]
pub extern "system" fn PostMessageW(hwnd: usize, msg: u32, wp: usize, lp: isize) -> i32 {
    post(hwnd, msg, wp, lp, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn PostMessageA(hwnd: usize, msg: u32, wp: usize, lp: isize) -> i32 {
    post(hwnd, msg, wp, lp, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn PostThreadMessageW(tid: u32, msg: u32, wp: usize, lp: isize) -> i32 {
    post(tid as usize, msg, wp, lp, abi::POST_THREAD)
}

#[unsafe(no_mangle)]
pub extern "system" fn PostThreadMessageA(tid: u32, msg: u32, wp: usize, lp: isize) -> i32 {
    post(tid as usize, msg, wp, lp, abi::POST_THREAD)
}

#[unsafe(no_mangle)]
pub extern "system" fn PostQuitMessage(code: i32) {
    post(0, WM_QUIT, code as u32 as usize, 0, abi::POST_QUIT);
}

// ---------------------------------------------------------- looking ----

const PM_REMOVE: u32 = 1;

/// GetMessage/PeekMessage: Ok(Some(message)), Ok(None) if PeekMessage
/// found nothing, Err with the last error set.
///
/// # Safety
/// Sent messages are handed to window procedures.
unsafe fn look(hwnd: usize, min: u32, max: u32, flags: u32) -> Result<Option<Msg>, ()> {
    // What the thread drew goes to the compositor before it looks at (or
    // waits for) its messages.
    // SAFETY: a plain call.
    unsafe { crate::paint::GdiFlush() };
    let mut buf = Buffer::new();
    let mut c = abi::MsgCall { hwnd: hwnd as u64, min, max, flags, ..Default::default() };
    buf.set(&mut c);
    loop {
        // SAFETY: a valid call block.
        let s = unsafe { NtUserPeekMessage(&mut c as *mut _ as usize) };
        if s == STATUS_TOO_SMALL {
            buf.grow(c.out_len as usize);
            buf.set(&mut c);
            continue;
        }
        check(s)?;
        match c.kind {
            abi::MSG_NONE => return Ok(None),
            abi::MSG_POSTED => {
                let m = c.msg;
                let mut m = Msg { hwnd: m.hwnd as usize, message: m.message, wparam: m.wparam as usize, lparam: m.lparam as isize, time: m.time, pt: [m.pt_x, m.pt_y], private: 0 };
                crate::hooks::got(&mut m, flags & abi::PEEK_REMOVE != 0);
                return Ok(Some(m));
            }
            abi::MSG_SENT => {
                // SAFETY: a message for this thread.
                unsafe { incoming(&c) };
                buf.set(&mut c);
            }
            abi::MSG_CALLBACK => {
                if c.proc != 0 {
                    // SAFETY: the callback the sender gave.
                    unsafe { core::mem::transmute::<u64, SendAsyncProc>(c.proc)(c.msg.hwnd as usize, c.msg.message, c.msg.wparam as usize, c.result as isize) };
                }
            }
            abi::MSG_INPUT => {
                // SAFETY: window procedures are called.
                if let crate::input::Took::Msg(mut m) = unsafe { crate::input::take(&c) } {
                    let removed = c.out_flags & abi::INPUT_REMOVED != 0;
                    if !crate::hooks::input(&m, c.out_flags & abi::INPUT_MOUSE != 0, removed) {
                        crate::hooks::got(&mut m, removed);
                        return Ok(Some(m));
                    }
                }
                buf.set(&mut c);
            }
            abi::MSG_EVENT => {
                crate::focus::event(&c.msg);
                buf.set(&mut c);
            }
            _ => return Ok(None),
        }
    }
}

/// The thread's next message (GetMessage for modal loops); None if
/// looking failed.
pub fn next() -> Option<Msg> {
    // SAFETY: sent messages are handed to their procedures.
    unsafe { look(0, 0, 0, abi::PEEK_REMOVE | abi::PEEK_WAIT) }.ok().flatten()
}

unsafe fn get(out: *mut Msg, hwnd: usize, min: u32, max: u32) -> i32 {
    // SAFETY: as for `look`.
    match unsafe { look(hwnd, min, max, abi::PEEK_REMOVE | abi::PEEK_WAIT) } {
        Ok(Some(m)) => {
            // SAFETY: the caller's MSG.
            unsafe { out.write(m) };
            i32::from(m.message != WM_QUIT)
        }
        Ok(None) => 0,
        Err(()) => -1,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMessageW(out: *mut Msg, hwnd: usize, min: u32, max: u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { get(out, hwnd, min, max) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMessageA(out: *mut Msg, hwnd: usize, min: u32, max: u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { get(out, hwnd, min, max) }
}

unsafe fn peek(out: *mut Msg, hwnd: usize, min: u32, max: u32, pm: u32) -> i32 {
    let flags = (pm & PM_REMOVE) | (pm & 0xFFFF_0000);
    // SAFETY: as for `look`.
    match unsafe { look(hwnd, min, max, flags) } {
        Ok(Some(m)) => {
            // SAFETY: the caller's MSG.
            unsafe { out.write(m) };
            1
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PeekMessageW(out: *mut Msg, hwnd: usize, min: u32, max: u32, flags: u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { peek(out, hwnd, min, max, flags) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PeekMessageA(out: *mut Msg, hwnd: usize, min: u32, max: u32, flags: u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { peek(out, hwnd, min, max, flags) }
}

/// WaitMessage: returns once new input is in the queue.
#[unsafe(no_mangle)]
pub extern "system" fn WaitMessage() -> i32 {
    // SAFETY: nothing is taken from the queue.
    i32::from(unsafe { look(0, 0, 0, abi::PEEK_WAIT_ONLY) }.is_ok())
}

unsafe fn dispatch(m: *const Msg, ansi: bool) -> isize {
    if m.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's MSG.
    let m = unsafe { m.read() };
    if m.message == WM_TIMER && m.lparam != 0 {
        // Only a procedure a live SetTimer of this process was given is
        // called (as on Windows): anyone may post a WM_TIMER, with any
        // lParam.
        if !timer_proc_live(m.lparam as usize) {
            return 0;
        }
        // SAFETY: a timer procedure SetTimer was given.
        return unsafe { core::mem::transmute::<isize, TimerProc>(m.lparam)(m.hwnd, m.message, m.wparam, GetTickCount()) };
    }
    if m.hwnd == 0 {
        return 0;
    }
    let Some(w) = query(m.hwnd) else { return 0 };
    // SAFETY: the window's procedure.
    unsafe { procs::call(w.wndproc as usize, w.flags & abi::UNICODE != 0, m.hwnd, m.message, m.wparam, m.lparam, !ansi) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DispatchMessageW(m: *const Msg) -> isize {
    // SAFETY: forwarded.
    unsafe { dispatch(m, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DispatchMessageA(m: *const Msg) -> isize {
    // SAFETY: forwarded.
    unsafe { dispatch(m, true) }
}

// ----------------------------------------------------- queue state ----

fn queue_info(q: u32, a: usize) -> u64 {
    let mut v = 0u64;
    // SAFETY: a valid out value.
    unsafe { NtUserQueueInfo(q as usize, a, &mut v as *mut u64 as usize) };
    v
}

/// IsGUIThread: whether the thread has a message queue; `convert` gives it
/// one.
#[unsafe(no_mangle)]
pub extern "system" fn IsGUIThread(convert: i32) -> i32 {
    if convert != 0 {
        queue_info(abi::QUEUE_CREATE, 0);
        return 1;
    }
    queue_info(abi::QUEUE_THREAD_HAS_QUEUE, current_tid() as usize) as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetQueueStatus(flags: u32) -> u32 {
    queue_info(abi::QUEUE_STATUS, flags as usize) as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetInputState() -> i32 {
    i32::from(GetQueueStatus(abi::QS_KEY | abi::QS_MOUSEBUTTON) >> 16 != 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn InSendMessageEx(_reserved: usize) -> u32 {
    queue_info(abi::QUEUE_IN_SEND, 0) as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn InSendMessage() -> i32 {
    i32::from(InSendMessageEx(0) != 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn ReplyMessage(result: isize) -> i32 {
    // SAFETY: no data.
    i32::from(unsafe { NtUserReplyMessage(result as usize, 0, 0, abi::REPLY_EARLY as usize) } >= 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMessageTime() -> i32 {
    queue_info(abi::QUEUE_MESSAGE_TIME, 0) as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMessagePos() -> u32 {
    let v = queue_info(abi::QUEUE_MESSAGE_POS, 0);
    (v as u32 & 0xFFFF) | ((v >> 32) as u32 & 0xFFFF) << 16
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMessageExtraInfo() -> isize {
    0
}

// ----------------------------------------------------------- timers ----

/// The timers of this process that have a procedure: (window, id,
/// procedure). DispatchMessage calls a WM_TIMER's lParam only if it is
/// one of these procedures.
static TIMER_PROCS: Lock<Vec<(usize, usize, usize)>> = Lock::new(Vec::new());

fn timer_proc_live(p: usize) -> bool {
    TIMER_PROCS.with(|t| t.iter().any(|e| e.2 == p))
}

/// Forgets the timers of a window that is gone.
pub fn forget_timers(hwnd: usize) {
    TIMER_PROCS.with(|t| t.retain(|e| e.0 != hwnd));
}

#[unsafe(no_mangle)]
pub extern "system" fn SetTimer(hwnd: usize, id: usize, elapse: u32, proc_: usize) -> usize {
    let mut out = 0u64;
    // SAFETY: a valid out value.
    let s = unsafe { NtUserTimer(abi::TIMER_SET as usize, hwnd, id, elapse as usize, proc_, &mut out as *mut u64 as usize) };
    if check(s).is_err() {
        return 0;
    }
    // A thread timer's id is the one returned; a window's is its own.
    let tid = if hwnd == 0 { out as usize } else { id };
    TIMER_PROCS.with(|t| {
        t.retain(|e| (e.0, e.1) != (hwnd, tid));
        if proc_ != 0 {
            t.push((hwnd, tid, proc_));
        }
    });
    out as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn KillTimer(hwnd: usize, id: usize) -> i32 {
    let mut out = 0u64;
    // SAFETY: a valid out value.
    let s = unsafe { NtUserTimer(abi::TIMER_KILL as usize, hwnd, id, 0, 0, &mut out as *mut u64 as usize) };
    if check(s).is_err() {
        return 0;
    }
    if out != 0 {
        TIMER_PROCS.with(|t| t.retain(|e| (e.0, e.1) != (hwnd, id)));
    }
    out as i32
}

// ------------------------------------------------------------ waits ----

const INFINITE: u32 = u32::MAX;
const WAIT_FAILED: u32 = u32::MAX;
const STATUS_USER_APC: i32 = 0xC0;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MsgWaitForMultipleObjectsEx(count: u32, handles: *const usize, ms: u32, mask: u32, flags: u32) -> u32 {
    if count > 63 {
        set_error(ERROR_INVALID_PARAMETER);
        return WAIT_FAILED;
    }
    let mut own = [0usize; 64];
    for (i, slot) in own[..count as usize].iter_mut().enumerate() {
        // SAFETY: the caller's array of `count` handles.
        let h = unsafe { handles.add(i).read() };
        // STD_*_HANDLE numbers stand for the standard handles.
        *slot = if (h as u32 as i32) <= -10 && (h as u32 as i32) >= -12 && (h >> 32 == 0 || h >> 32 == 0xFFFF_FFFF) {
            // SAFETY: a plain call.
            unsafe { GetStdHandle(h as u32) }
        } else {
            h
        };
    }
    let timeout: i64 = -(i64::from(ms) * 10_000);
    let t = if ms == INFINITE { 0 } else { &timeout as *const i64 as usize };
    // SAFETY: `count` handles and the timeout.
    let s = unsafe { NtUserMsgWaitForMultipleObjects(count as usize, own.as_ptr() as usize, t, mask as usize, flags as usize) };
    if s < 0 {
        fail(s);
        return WAIT_FAILED;
    }
    if s == STATUS_USER_APC {
        return 0xC0;
    }
    s as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MsgWaitForMultipleObjects(count: u32, handles: *const usize, all: i32, ms: u32, mask: u32) -> u32 {
    // SAFETY: forwarded.
    unsafe { MsgWaitForMultipleObjectsEx(count, handles, ms, mask, if all != 0 { abi::MWMO_WAITALL } else { 0 }) }
}

// -------------------------------------------------- odds and ends ----

unsafe fn register_message(name: NameArg) -> u32 {
    let NameArg::Text(t) = &name else {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    if t.is_empty() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let mut out = 0u64;
    // SAFETY: the name's units.
    let s = unsafe { NtUserAtom(abi::ATOM_USER as usize, abi::ATOM_ADD as usize, t.as_ptr() as usize, t.len(), 0, &mut out as *mut u64 as usize) };
    if check(s).is_err() {
        return 0;
    }
    out as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterWindowMessageW(name: *const u16) -> u32 {
    if name.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's string.
    unsafe { register_message(NameArg::new(name as usize, false)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterWindowMessageA(name: *const u8) -> u32 {
    if name.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's string.
    unsafe { register_message(NameArg::new(name as usize, true)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CallWindowProcW(proc_: usize, hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let (p, u) = procs::real(proc_, true);
    // SAFETY: the caller's procedure and message.
    unsafe { procs::call(p, u, hwnd, msg, wp, lp, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CallWindowProcA(proc_: usize, hwnd: usize, msg: u32, wp: usize, lp: isize) -> isize {
    let (p, u) = procs::real(proc_, false);
    // SAFETY: the caller's procedure and message.
    unsafe { procs::call(p, u, hwnd, msg, wp, lp, false) }
}
