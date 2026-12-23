//! Apartments: which threads may use COM, and how.
//!
//! A thread enters an apartment with CoInitialize(Ex), as often as it
//! likes, and leaves it with as many CoUninitialize. A thread that entered
//! none still counts as one of the multithreaded apartment while any other
//! thread is in that. The interfaces between apartments are piece 8's.

use crate::nt;
use core::ffi::c_void;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_com::{CO_E_NOTINITIALIZED, E_INVALIDARG, RPC_E_CHANGED_MODE, S_FALSE, S_OK};

const COINIT_APARTMENTTHREADED: u32 = 2;
const COINIT_DISABLE_OLE1DDE: u32 = 4;
const COINIT_SPEED_OVER_MEMORY: u32 = 8;

const TLS_OUT_OF_INDEXES: u32 = u32::MAX;

/// The TLS slot with each thread's [`Entered`] (made in DllMain, before any
/// other thread can call).
static SLOT: AtomicU32 = AtomicU32::new(TLS_OUT_OF_INDEXES);

/// How many threads are in the multithreaded apartment.
static MULTITHREADED: AtomicU32 = AtomicU32::new(0);

/// The apartment a thread is in: how often it entered (0: it is in none),
/// and whether it is the multithreaded one.
#[derive(Clone, Copy)]
struct Entered {
    times: usize,
    multithreaded: bool,
}

impl Entered {
    /// This thread's. The slot holds it whole, so there is nothing to free.
    fn get() -> Entered {
        // SAFETY: a plain call.
        let v = unsafe { nt::TlsGetValue2(SLOT.load(Ordering::Relaxed)) };
        Entered { times: v >> 1, multithreaded: v & 1 != 0 }
    }

    fn set(self) {
        // SAFETY: a plain call with the slot of `attach`.
        unsafe { nt::TlsSetValue(SLOT.load(Ordering::Relaxed), self.times << 1 | usize::from(self.multithreaded)) };
    }
}

/// Prepares the process; false when it has no TLS slot left.
pub fn attach() -> bool {
    // SAFETY: a plain call.
    let slot = unsafe { nt::TlsAlloc() };
    SLOT.store(slot, Ordering::Relaxed);
    slot != TLS_OUT_OF_INDEXES
}

/// A thread that ends leaves its apartment.
pub fn thread_ends() {
    let now = Entered::get();
    if now.times > 0 {
        leave(now);
    }
}

/// Whether this thread may use COM.
pub fn initialized() -> bool {
    Entered::get().times > 0 || MULTITHREADED.load(Ordering::Acquire) > 0
}

/// Takes this thread out of the apartment it is in.
fn leave(now: Entered) {
    Entered { times: 0, multithreaded: false }.set();
    if now.multithreaded {
        MULTITHREADED.fetch_sub(1, Ordering::AcqRel);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CoInitialize(reserved: *mut c_void) -> i32 {
    CoInitializeEx(reserved, COINIT_APARTMENTTHREADED)
}

#[unsafe(no_mangle)]
pub extern "system" fn CoInitializeEx(reserved: *mut c_void, how: u32) -> i32 {
    if !reserved.is_null() || how & !(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE | COINIT_SPEED_OVER_MEMORY) != 0 {
        return E_INVALIDARG;
    }
    let multithreaded = how & COINIT_APARTMENTTHREADED == 0;
    let now = Entered::get();
    if now.times == 0 {
        if multithreaded {
            MULTITHREADED.fetch_add(1, Ordering::AcqRel);
        }
        Entered { times: 1, multithreaded }.set();
        S_OK
    } else if now.multithreaded == multithreaded {
        Entered { times: now.times + 1, ..now }.set();
        S_FALSE
    } else {
        RPC_E_CHANGED_MODE
    }
}

/// Once too often does nothing.
#[unsafe(no_mangle)]
pub extern "system" fn CoUninitialize() {
    let now = Entered::get();
    match now.times {
        0 => {}
        1 => leave(now),
        times => Entered { times: times - 1, ..now }.set(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn OleInitialize(reserved: *mut c_void) -> i32 {
    CoInitializeEx(reserved, COINIT_APARTMENTTHREADED)
}

#[unsafe(no_mangle)]
pub extern "system" fn OleUninitialize() {
    CoUninitialize();
}

/// Accepted: there are no other processes to guard against.
#[unsafe(no_mangle)]
pub extern "system" fn CoInitializeSecurity(
    _descriptor: *mut c_void,
    _count: i32,
    _services: *mut c_void,
    _reserved1: *mut c_void,
    _authentication: u32,
    _impersonation: u32,
    _list: *mut c_void,
    _capabilities: u32,
    _reserved2: *mut c_void,
) -> i32 {
    if initialized() { S_OK } else { CO_E_NOTINITIALIZED }
}
