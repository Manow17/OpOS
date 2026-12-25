//! WSAAsyncSelect (Phase 6 piece 6): a helper thread of ws2_32 waits on
//! the kernel's POLL over every socket selected this way and posts the
//! window messages. Measured by `win/tests/c/sockasync.c`:
//!
//! * once posted, a message is not posted again until its re-enabling
//!   call: a receive for FD_READ (more data meanwhile posts nothing), an
//!   accept for FD_ACCEPT, a send that would block for FD_WRITE;
//!   FD_CONNECT and FD_CLOSE come once;
//! * WSAAsyncSelect itself re-enables everything (so data left unread is
//!   posted again), except FD_CONNECT, which comes once;
//! * the order is FD_CONNECT, FD_ACCEPT, FD_READ, FD_OOB, FD_WRITE,
//!   FD_CLOSE; FD_CLOSE's error is WSAECONNABORTED for a reset, a failed
//!   FD_CONNECT's the connection's error;
//! * a socket accepted from a selected listener is selected the same way;
//!   the socket stays non-blocking (the kernel keeps it so) after the
//!   selection ends; WSAEventSelect ends it, closesocket too;
//! * no window, a handle that is not a window, or events beyond
//!   FD_ALL_EVENTS is WSAEINVAL; a handle that is not a socket
//!   WSAENOTSOCK.
//!
//! The table of selected sockets is fixed (1024 sockets, as many as one
//! POLL takes); the window functions come from user32, loaded when first
//! needed.

use super::{CreateEventW, CreateThread, GetProcAddress, LoadLibraryW, NtCancelIoFileEx, NtDeviceIoControlFile, STATUS_PENDING, SetEvent, SwitchToThread, WaitForMultipleObjectsEx, WaitForSingleObject, abi, done, events, get, info, started, wsa};
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

/// Most sockets selected at once.
const MAX: usize = abi::MAX_POLL;

#[derive(Clone, Copy)]
struct Entry {
    s: usize,
    hwnd: usize,
    msg: u32,
    mask: u32,
    /// Events that may be posted (not posted since their re-enabling call).
    enabled: u32,
    /// Which selection this is (a poll's answer for an older one of the same
    /// socket is not applied to it).
    generation: u32,
}

const EMPTY: Entry = Entry { s: 0, hwnd: 0, msg: 0, mask: 0, enabled: 0, generation: 0 };

struct Table {
    lock: AtomicBool,
    entries: UnsafeCell<([Entry; MAX], usize)>,
}

// SAFETY: the entries are only reached under `lock`.
unsafe impl Sync for Table {}

static TABLE: Table = Table { lock: AtomicBool::new(false), entries: UnsafeCell::new(([EMPTY; MAX], 0)) };
/// Sockets selected (so the calls that re-enable events skip the table
/// when there are none).
static COUNT: AtomicUsize = AtomicUsize::new(0);
static GENERATION: AtomicU32 = AtomicU32::new(1);
/// The helper's wake-up event (auto-reset), once it runs.
static WAKE: AtomicUsize = AtomicUsize::new(0);
static HELPER: AtomicBool = AtomicBool::new(false);
static POST: AtomicUsize = AtomicUsize::new(0);
static IS_WINDOW: AtomicUsize = AtomicUsize::new(0);

fn with<R>(f: impl FnOnce(&mut [Entry; MAX], &mut usize) -> R) -> R {
    let mut spins = 0u32;
    while TABLE.lock.swap(true, Ordering::Acquire) {
        spins += 1;
        if spins > 64 {
            // SAFETY: a plain call.
            unsafe { SwitchToThread() };
        } else {
            core::hint::spin_loop();
        }
    }
    // SAFETY: the lock is held.
    let (entries, n) = unsafe { &mut *TABLE.entries.get() };
    let r = f(entries, n);
    COUNT.store(*n, Ordering::Release);
    TABLE.lock.store(false, Ordering::Release);
    r
}

fn wake() {
    let w = WAKE.load(Ordering::Acquire);
    if w != 0 {
        // SAFETY: the helper's event.
        unsafe { SetEvent(w) };
    }
}

/// `s` is no longer selected this way (closed, or WSAEventSelect).
pub(crate) fn forget(s: usize) {
    if COUNT.load(Ordering::Acquire) == 0 {
        return;
    }
    let found = with(|e, n| match e[..*n].iter().position(|x| x.s == s) {
        Some(k) => {
            e[k] = e[*n - 1];
            *n -= 1;
            true
        }
        None => false,
    });
    if found {
        wake();
    }
}

/// A re-enabling call on `s` for `bits`.
pub(crate) fn reenable(s: usize, bits: u32) {
    if COUNT.load(Ordering::Acquire) == 0 {
        return;
    }
    let changed = with(|e, n| match e[..*n].iter_mut().find(|x| x.s == s) {
        Some(x) if x.mask & bits & !x.enabled != 0 => {
            x.enabled |= x.mask & bits;
            true
        }
        _ => false,
    });
    if changed {
        wake();
    }
}

/// `child` was accepted from `listener`: it is selected as the listener is.
pub(crate) fn inherit(listener: usize, child: usize) {
    if COUNT.load(Ordering::Acquire) == 0 {
        return;
    }
    let added = with(|e, n| {
        let Some(l) = e[..*n].iter().find(|x| x.s == listener).copied() else { return false };
        if *n == MAX {
            return false;
        }
        e[*n] = Entry { s: child, enabled: l.mask & !abi::FD_CONNECT, generation: GENERATION.fetch_add(1, Ordering::Relaxed), ..l };
        *n += 1;
        true
    });
    if added {
        wake();
    }
}

/// Posts a message to a program's window.
pub(crate) fn post(hwnd: usize, msg: u32, wp: usize, lp: isize) {
    if let Some((post, _)) = window_functions() {
        // SAFETY: PostMessageW(HWND, UINT, WPARAM, LPARAM).
        let post: extern "system" fn(usize, u32, usize, isize) -> i32 = unsafe { core::mem::transmute(post) };
        post(hwnd, msg, wp, lp);
    }
}

/// user32's PostMessageW and IsWindow.
fn window_functions() -> Option<(usize, usize)> {
    if POST.load(Ordering::Acquire) == 0 {
        let name: [u16; 11] = [b'u' as u16, b's' as u16, b'e' as u16, b'r' as u16, b'3' as u16, b'2' as u16, b'.' as u16, b'd' as u16, b'l' as u16, b'l' as u16, 0];
        // SAFETY: a NUL-terminated name.
        let m = unsafe { LoadLibraryW(name.as_ptr()) };
        if m == 0 {
            return None;
        }
        // SAFETY: NUL-terminated names.
        let (post, is) = unsafe { (GetProcAddress(m, b"PostMessageW\0".as_ptr()), GetProcAddress(m, b"IsWindow\0".as_ptr())) };
        if post == 0 || is == 0 {
            return None;
        }
        IS_WINDOW.store(is, Ordering::Release);
        POST.store(post, Ordering::Release);
    }
    Some((POST.load(Ordering::Acquire), IS_WINDOW.load(Ordering::Acquire)))
}

fn start_helper() -> Result<(), i32> {
    if HELPER.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    // SAFETY: a new auto-reset event, not signaled.
    let w = unsafe { CreateEventW(0, 0, 0, 0) };
    if w == 0 {
        HELPER.store(false, Ordering::Release);
        return Err(wsa::WSAENOBUFS);
    }
    WAKE.store(w, Ordering::Release);
    // SAFETY: the helper's entry point.
    let t = unsafe { CreateThread(0, 0, helper as *const () as usize, 0, 0, core::ptr::null_mut()) };
    if t == 0 {
        // No helper: the next WSAAsyncSelect tries again.
        WAKE.store(0, Ordering::Release);
        // SAFETY: our event, which no helper waits on.
        unsafe { super::CloseHandle(w) };
        HELPER.store(false, Ordering::Release);
        return Err(wsa::WSAENOBUFS);
    }
    // SAFETY: our handle to the thread (it runs on).
    unsafe { super::CloseHandle(t) };
    Ok(())
}

#[unsafe(no_mangle)]
pub extern "system" fn WSAAsyncSelect(s: usize, hwnd: usize, msg: u32, mask: i32) -> i32 {
    done((|| {
        started()?;
        let state = info(s)?.state;
        let mask = mask as u32;
        let (_, is_window) = window_functions().ok_or(wsa::WSAEINVAL)?;
        // SAFETY: IsWindow(HWND).
        let is_window: extern "system" fn(usize) -> i32 = unsafe { core::mem::transmute(is_window) };
        if mask & !abi::FD_ALL != 0 || hwnd == 0 || is_window(hwnd) == 0 {
            return Err(wsa::WSAEINVAL);
        }
        if mask == 0 {
            forget(s);
            events::select(s, 0, 0, 0)?;
            return Ok(0);
        }
        events::select(s, 0, mask, abi::SELECT_ASYNC)?;
        start_helper()?;
        let generation = GENERATION.fetch_add(1, Ordering::Relaxed);
        // FD_CONNECT comes once, when a connect ends: not for a socket
        // whose connect has already ended.
        let connecting = matches!(state, abi::STATE_OPEN | abi::STATE_BOUND | abi::STATE_CONNECTING);
        let enabled = if connecting { mask } else { mask & !abi::FD_CONNECT };
        let entry = Entry { s, hwnd, msg, mask, enabled, generation };
        let ok = with(|e, n| {
            if let Some(x) = e[..*n].iter_mut().find(|x| x.s == s) {
                *x = entry;
                return true;
            }
            if *n == MAX {
                return false;
            }
            e[*n] = entry;
            *n += 1;
            true
        });
        if !ok {
            return Err(wsa::WSAENOBUFS);
        }
        wake();
        Ok(0)
    })())
}

/// The POLL events that tell whether the FD_* events in `fd` happened.
fn poll_events(fd: u32) -> u32 {
    let mut e = 0;
    if fd & abi::FD_READ != 0 {
        e |= abi::EV_RECEIVE;
    }
    if fd & abi::FD_OOB != 0 {
        e |= abi::EV_OOB;
    }
    if fd & abi::FD_WRITE != 0 {
        e |= abi::EV_SEND;
    }
    if fd & abi::FD_ACCEPT != 0 {
        e |= abi::EV_ACCEPT;
    }
    if fd & abi::FD_CONNECT != 0 {
        e |= abi::EV_CONNECT | abi::EV_CONNECT_FAIL;
    }
    if fd & abi::FD_CLOSE != 0 {
        e |= abi::EV_DISCONNECT | abi::EV_ABORT;
    }
    e
}

/// The messages for what a poll found on `x`, in Windows's order: the
/// events and their errors.
fn messages(x: &Entry, ev: u32, out: &mut [(u32, i32); 6]) -> usize {
    let on = x.mask & x.enabled;
    let mut n = 0;
    let mut add = |fd: u32, err: i32| {
        out[n] = (fd, err);
        n += 1;
    };
    if on & abi::FD_CONNECT != 0 && ev & (abi::EV_CONNECT | abi::EV_CONNECT_FAIL) != 0 {
        let err = if ev & abi::EV_CONNECT_FAIL != 0 { get(x.s, abi::OPT_ERROR).unwrap_or(wsa::WSAECONNREFUSED) } else { 0 };
        add(abi::FD_CONNECT, err);
    }
    if on & abi::FD_ACCEPT != 0 && ev & abi::EV_ACCEPT != 0 {
        add(abi::FD_ACCEPT, 0);
    }
    if on & abi::FD_READ != 0 && ev & abi::EV_RECEIVE != 0 {
        add(abi::FD_READ, 0);
    }
    if on & abi::FD_OOB != 0 && ev & abi::EV_OOB != 0 {
        add(abi::FD_OOB, 0);
    }
    if on & abi::FD_WRITE != 0 && ev & abi::EV_SEND != 0 && ev & abi::EV_CONNECT_FAIL == 0 {
        add(abi::FD_WRITE, 0);
    }
    if on & abi::FD_CLOSE != 0 && ev & (abi::EV_DISCONNECT | abi::EV_ABORT) != 0 {
        add(abi::FD_CLOSE, if ev & abi::EV_ABORT != 0 { wsa::WSAECONNABORTED } else { 0 });
    }
    n
}

/// The helper thread: polls the selected sockets, posts what happened,
/// starts again when the table changes.
extern "system" fn helper(_arg: usize) -> u32 {
    // SAFETY: a new manual-reset event for the polls.
    let done_ev = unsafe { CreateEventW(0, 1, 0, 0) };
    let wake_ev = WAKE.load(Ordering::Acquire);
    let mut req = [0u8; 8 + 16 * MAX];
    let mut ans = [0u8; 8 + 16 * MAX];
    // Each request entry's table entry (socket and generation).
    let mut who = [(0usize, 0u32); MAX];
    loop {
        let (n, carrier) = with(|e, count| {
            let mut n = 0;
            for x in e[..*count].iter() {
                let want = poll_events(x.mask & x.enabled);
                if want == 0 {
                    continue;
                }
                req[8 + 16 * n..16 + 16 * n].copy_from_slice(&(x.s as u64).to_le_bytes());
                req[16 + 16 * n..20 + 16 * n].copy_from_slice(&want.to_le_bytes());
                req[20 + 16 * n..24 + 16 * n].copy_from_slice(&0u32.to_le_bytes());
                who[n] = (x.s, x.generation);
                n += 1;
            }
            (n, if n > 0 { who[0].0 } else { 0 })
        });
        if n == 0 {
            // SAFETY: our event.
            unsafe { WaitForSingleObject(wake_ev, u32::MAX) };
            continue;
        }
        req[0..4].copy_from_slice(&(abi::POLL_WAIT | abi::POLL_INVALID).to_le_bytes());
        req[4..8].copy_from_slice(&(n as u32).to_le_bytes());
        let len = 8 + 16 * n;
        let mut iosb = [0u64; 2];
        // SAFETY: our buffers and status block, which live until the
        // request completes (waited for below).
        let r = unsafe { NtDeviceIoControlFile(carrier, done_ev, 0, 0, &mut iosb, abi::POLL, req.as_ptr(), len as u32, ans.as_mut_ptr(), len as u32) };
        let status = if r == STATUS_PENDING {
            let both = [done_ev, wake_ev];
            // SAFETY: our events.
            let w = unsafe { WaitForMultipleObjectsEx(2, both.as_ptr(), 0, u32::MAX, 0) };
            if w == 1 {
                let mut i2 = [0u64; 2];
                // SAFETY: our request; then it completes.
                unsafe {
                    NtCancelIoFileEx(carrier, &mut iosb, &mut i2);
                    WaitForSingleObject(done_ev, u32::MAX);
                }
            }
            // SAFETY: written before the event was set.
            unsafe { core::ptr::read_volatile(&iosb[0]) as u32 as i32 }
        } else {
            r
        };
        if status < 0 {
            if status != abi::status::CANCELLED {
                // The carrier (or every socket) is gone: drop what is no
                // longer a socket.
                for &(s, _) in &who[..n] {
                    if info(s).is_err() {
                        forget(s);
                    }
                }
            }
            continue;
        }
        let (post, _) = window_functions().unwrap_or((0, 0));
        // SAFETY: PostMessageW(HWND, UINT, WPARAM, LPARAM).
        let post: Option<extern "system" fn(usize, u32, usize, isize) -> i32> = (post != 0).then(|| unsafe { core::mem::transmute(post) });
        with(|e, count| {
            for k in 0..n {
                let ev = u32::from_le_bytes(ans[20 + 16 * k..24 + 16 * k].try_into().unwrap_or([0; 4]));
                if ev == 0 {
                    continue;
                }
                let (s, generation) = who[k];
                let Some(j) = e[..*count].iter().position(|x| x.s == s && x.generation == generation) else { continue };
                if ev & (abi::EV_INVALID | abi::EV_CLOSE) != 0 {
                    e[j] = e[*count - 1];
                    *count -= 1;
                    continue;
                }
                let mut msgs = [(0u32, 0i32); 6];
                let m = messages(&e[j], ev, &mut msgs);
                for &(fd, err) in &msgs[..m] {
                    e[j].enabled &= !fd;
                    if let Some(post) = post {
                        let lparam = ((err as u32 & 0xFFFF) << 16 | fd) as isize;
                        post(e[j].hwnd, e[j].msg, s, lparam);
                    }
                }
            }
        });
    }
}
