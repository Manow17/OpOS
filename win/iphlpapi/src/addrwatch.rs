//! NotifyAddrChange and CancelIPChangeNotify: told once when an IPv4
//! address comes or goes.
//!
//! Measured on Windows 11 (`iphlpold.c`): with an OVERLAPPED the call gives
//! ERROR_IO_PENDING and a handle; the request ends, and its event is set,
//! with the first change or when it is cancelled; cancelling what is no
//! request is FALSE. Without one the call waits.

use crate::nt::{self, State};
use crate::*;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const STATUS_PENDING: usize = 0x103;
const STATUS_CANCELLED: usize = 0xC000_0120;

/// OVERLAPPED.
#[repr(C)]
pub struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u64,
    event: usize,
}

/// One request. Whoever takes it out of [`REQUESTS`] ends it: the
/// OVERLAPPED is the program's again after that.
struct Request {
    overlapped: usize,
    event: usize,
    ended: AtomicBool,
}

/// The requests that wait, behind a lock held for a few instructions.
struct Requests {
    locked: AtomicBool,
    list: core::cell::UnsafeCell<Vec<Arc<Request>>>,
}

// SAFETY: the list is used with `locked` taken only.
unsafe impl Sync for Requests {}

static REQUESTS: Requests = Requests { locked: AtomicBool::new(false), list: core::cell::UnsafeCell::new(Vec::new()) };

impl Requests {
    fn with<R>(&self, f: impl FnOnce(&mut Vec<Arc<Request>>) -> R) -> R {
        while self.locked.swap(true, Ordering::Acquire) {
            // SAFETY: a plain call.
            unsafe { nt::SwitchToThread() };
        }
        // SAFETY: the lock is ours.
        let r = f(unsafe { &mut *self.list.get() });
        self.locked.store(false, Ordering::Release);
        r
    }

    /// Takes the request that `wanted` names out of the list.
    fn take(&self, wanted: impl Fn(&Arc<Request>) -> bool) -> Option<Arc<Request>> {
        self.with(|l| l.iter().position(wanted).map(|k| l.swap_remove(k)))
    }
}

/// Ends a request taken out of the list.
fn end(r: &Request, status: usize) {
    r.ended.store(true, Ordering::Release);
    // SAFETY: the program keeps its OVERLAPPED until the request has ended,
    // which is told by the event, last.
    unsafe {
        let o = r.overlapped as *mut Overlapped;
        (&raw mut (*o).internal).write_volatile(status);
        if r.event != 0 {
            nt::SetEvent(r.event);
        }
        let own = own_event();
        if own != 0 {
            nt::SetEvent(own);
        }
    }
}

/// The handle the calls give: it is told when a request ends. One for the
/// whole program, which must not close it.
fn own_event() -> usize {
    static EVENT: AtomicUsize = AtomicUsize::new(0);
    match EVENT.load(Ordering::Acquire) {
        0 => {
            // SAFETY: plain calls: a manual-reset event of ours.
            let new = unsafe { nt::CreateEventW(0, 1, 0, core::ptr::null()) };
            match EVENT.compare_exchange(0, new, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => new,
                Err(other) => {
                    // SAFETY: the one just made, which nobody has.
                    unsafe { nt::CloseHandle(new) };
                    other
                }
            }
        }
        e => e,
    }
}

/// The IPv4 addresses, as far as a change of them counts.
fn addresses() -> Vec<(u32, [u8; 16], u8)> {
    let list = State::read().map(|s| s.addresses).unwrap_or_default();
    list.iter().filter(|a| u32::from(a.family) == AF_INET).map(|a| (a.iface, a.addr, a.prefix)).collect()
}

/// Waits until the addresses differ or `stop` says so; false if the kernel
/// tells no changes.
fn wait(stop: impl Fn() -> bool) -> bool {
    let (mut seen, before) = (nt::change_now(), addresses());
    while !stop() {
        let Some(now) = nt::wait_change(seen, 100) else { return false };
        if now != seen {
            seen = now;
            if addresses() != before {
                break;
            }
        }
    }
    true
}

unsafe extern "system" fn watcher(p: usize) -> u32 {
    // SAFETY: the reference NotifyAddrChange gave away.
    let r = unsafe { Arc::from_raw(p as *const Request) };
    wait(|| r.ended.load(Ordering::Acquire));
    if let Some(r) = REQUESTS.take(|x| Arc::ptr_eq(x, &r)) {
        end(&r, 0);
    }
    0
}

/// NotifyAddrChange.
///
/// # Safety
/// `handle` and `overlapped` are the caller's or both null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NotifyAddrChange(handle: *mut usize, overlapped: *mut Overlapped) -> u32 {
    if overlapped.is_null() || handle.is_null() {
        return if wait(|| false) { NO_ERROR } else { ERROR_NOT_SUPPORTED };
    }
    // SAFETY: the caller's structure; (an event's lowest bit only says that
    // no completion port is told).
    let event = unsafe {
        (&raw mut (*overlapped).internal).write_volatile(STATUS_PENDING);
        (&raw mut (*overlapped).internal_high).write_volatile(0);
        (*overlapped).event & !1
    };
    let r = Arc::new(Request { overlapped: overlapped as usize, event, ended: AtomicBool::new(false) });
    REQUESTS.with(|l| l.push(r.clone()));
    let own = own_event();
    let raw = Arc::into_raw(r) as usize;
    // SAFETY: plain calls; the thread takes over the reference.
    unsafe {
        nt::ResetEvent(own);
        if event != 0 {
            nt::ResetEvent(event);
        }
        let t = nt::CreateThread(0, 0, watcher, raw, 0, core::ptr::null_mut());
        if t == 0 {
            let r = Arc::from_raw(raw as *const Request);
            REQUESTS.take(|x| Arc::ptr_eq(x, &r));
            return ERROR_NOT_ENOUGH_MEMORY;
        }
        nt::CloseHandle(t);
        handle.write_unaligned(own);
    }
    ERROR_IO_PENDING
}

/// CancelIPChangeNotify.
#[unsafe(no_mangle)]
pub extern "system" fn CancelIPChangeNotify(overlapped: usize) -> i32 {
    match REQUESTS.take(|r| r.overlapped == overlapped) {
        Some(r) => {
            end(&r, STATUS_CANCELLED);
            1
        }
        None => {
            nt::set_error(NO_ERROR);
            0
        }
    }
}
