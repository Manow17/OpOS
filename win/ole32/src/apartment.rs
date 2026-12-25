//! Apartments: which one a thread is in.
//!
//! A thread enters the single-threaded apartment (STA) of its own or the
//! process's one multithreaded apartment (MTA) with CoInitializeEx, as
//! often as it likes, and leaves with as many CoUninitialize. While the MTA
//! exists, a thread that never entered one counts as in it. Measured on
//! Windows 11 (win/tests/c/comapart.c):
//!
//! * wrong flags or a reserved pointer give E_INVALIDARG before any
//!   IInitializeSpy hears of the call; the spies of a thread hear of every
//!   other CoInitializeEx and CoUninitialize, the last registered first, and
//!   what their PostInitialize answers is what the program gets;
//! * the first STA is the main one. When it goes the others stay what they
//!   were, and the next thread to enter an STA makes the new main one;
//! * a thread that ends without its CoUninitialize calls makes them then,
//!   spies included;
//! * OleInitialize counts apart: S_OK the first time even in an STA that
//!   CoInitialize made, and an OleUninitialize too many does nothing.
//!
//! What an apartment holds on to goes with it, in this order: the message
//! filter, interfaces in streams and tables (marshal.rs), class objects
//! (classes.rs).
//!
//! While the last thread leaves the MTA, Windows lets no other enter; here
//! one can, into a new MTA that has nothing to do with the one that ends.
//!
//! CoDecrementMTAUsage with a cookie used before hangs on Windows; here it
//! is E_INVALIDARG.

use crate::context::Context;
use crate::marshal;
use crate::sys::*;
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_com::{Guid, Unknown, guid};

const COINIT_APARTMENTTHREADED: u32 = 2;
/// COINIT_APARTMENTTHREADED, _DISABLE_OLE1DDE and _SPEED_OVER_MEMORY.
const COINIT_FLAGS: u32 = 0xE;

const APTTYPE_CURRENT: i32 = -1;
pub const APTTYPE_STA: i32 = 0;
pub const APTTYPE_MTA: i32 = 1;
pub const APTTYPE_MAINSTA: i32 = 3;
const APTTYPEQUALIFIER_IMPLICIT_MTA: i32 = 1;

const IID_IINITIALIZESPY: Guid = guid("00000034-0000-0000-C000-000000000046");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Apartment {
    /// A thread's own, by its thread ID.
    Sta(u32),
    Mta,
}

/// One life of an apartment, from its first thread to its last: numbers are
/// not used again. 0 is nobody's.
pub type Home = u64;

/// An apartment in one of its lives.
pub type Place = (Apartment, Home);

/// What COM keeps for a thread.
pub struct Thread {
    /// None if the thread is in no apartment, or in the MTA implicitly.
    apartment: Cell<Option<Place>>,
    /// CoInitializeEx calls not yet taken back.
    entered: Cell<u32>,
    /// OleInitialize calls not yet taken back.
    ole: Cell<u32>,
    /// Rc here and below: AddRef is the program's code, not for while the
    /// cell is borrowed.
    spies: RefCell<Vec<(u32, Rc<Com>)>>,
    /// The IMessageFilter of an STA.
    filter: Cell<Option<Com>>,
    /// The thread's name in chains of calls.
    pub logical: Cell<Guid>,
    /// The context of the call being served (CoSwitchCallContext).
    pub call: Cell<*mut c_void>,
    /// The ICancelMethodCalls of the call being made (CoSetCancelObject).
    pub cancel: RefCell<Option<Rc<Com>>>,
    /// CoEnableCallCancellation calls not yet taken back.
    pub cancellable: Cell<u32>,
}

/// The TLS slot of a thread's `Thread`.
static SLOT: AtomicU32 = AtomicU32::new(u32::MAX);

struct Sta {
    thread: u32,
    home: Home,
    context: Context,
}

/// The process's apartments.
struct Apartments {
    stas: Vec<Sta>,
    /// The main STA's thread.
    main: Option<u32>,
    /// Threads that entered the MTA, and those that hold it from outside.
    mta: u32,
    usages: Vec<usize>,
    mta_home: Home,
    mta_context: Context,
    /// The last number given to an apartment or a cookie.
    last: u64,
}

static APARTMENTS: Lock<Apartments> =
    Lock::new(Apartments { stas: Vec::new(), main: None, mta: 0, usages: Vec::new(), mta_home: 0, mta_context: Context::NONE, last: 0 });

impl Apartments {
    fn next(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    /// One more holds the MTA.
    fn hold_mta(&mut self) -> Home {
        self.mta += 1;
        if self.mta == 1 {
            self.mta_home = self.next();
        }
        self.mta_home
    }

    /// One less holds the MTA; the home that ended, if it was the last.
    fn drop_mta(&mut self) -> Option<Home> {
        self.mta -= 1;
        (self.mta == 0).then(|| {
            self.mta_context = Context::NONE;
            core::mem::take(&mut self.mta_home)
        })
    }
}

/// The DLL is loaded.
pub fn start() -> bool {
    // SAFETY: a plain call.
    let slot = unsafe { TlsAlloc() };
    SLOT.store(slot, Ordering::Relaxed);
    slot != u32::MAX
}

/// What COM keeps for the calling thread, if it has anything yet.
pub fn known() -> Option<&'static Thread> {
    // SAFETY: a plain call; it leaves the last error at 0, so keep it. The
    // slot holds null or this thread's box, which lives until its end.
    unsafe {
        let last = GetLastError();
        let t = TlsGetValue(SLOT.load(Ordering::Relaxed)) as *const Thread;
        SetLastError(last);
        t.as_ref()
    }
}

/// What COM keeps for the calling thread.
pub fn thread() -> &'static Thread {
    if let Some(t) = known() {
        return t;
    }
    // SAFETY: plain calls.
    let (id, now) = unsafe { (GetCurrentThreadId(), GetTickCount64()) };
    let t = Box::leak(Box::new(Thread {
        apartment: Cell::new(None),
        entered: Cell::new(0),
        ole: Cell::new(0),
        spies: RefCell::new(Vec::new()),
        filter: Cell::new(None),
        logical: Cell::new(Guid { a: id, b: 0, c: 0, d: now.to_ne_bytes() }),
        call: Cell::new(null_mut()),
        cancel: RefCell::new(None),
        cancellable: Cell::new(0),
    }));
    // SAFETY: the slot is ole32's; `thread_ends` frees the box.
    unsafe { TlsSetValue(SLOT.load(Ordering::Relaxed), &raw const *t as usize) };
    t
}

/// The calling thread's apartment and its number; None before CoInitialize.
pub fn place() -> Option<Place> {
    if let Some(entered) = known().and_then(|t| t.apartment.get()) {
        return Some(entered);
    }
    let a = APARTMENTS.lock();
    (a.mta > 0).then_some((Apartment::Mta, a.mta_home))
}

/// The calling thread's apartment; None before CoInitialize.
pub fn current() -> Option<Apartment> {
    place().map(|(a, _)| a)
}

/// The calling thread's apartment as a number that is never used again.
pub fn home() -> Option<Home> {
    place().map(|(_, h)| h)
}

/// Whether that apartment is there: Some(true) for the MTA.
pub fn alive(home: Home) -> Option<bool> {
    let a = APARTMENTS.lock();
    if a.mta > 0 && a.mta_home == home { Some(true) } else { a.stas.iter().any(|s| s.home == home).then_some(false) }
}

/// APTTYPE of an apartment.
pub fn kind(apartment: Apartment) -> i32 {
    match apartment {
        Apartment::Mta => APTTYPE_MTA,
        Apartment::Sta(t) if APARTMENTS.lock().main == Some(t) => APTTYPE_MAINSTA,
        Apartment::Sta(_) => APTTYPE_STA,
    }
}

/// The main STA, if there is one.
pub fn main() -> Option<Apartment> {
    APARTMENTS.lock().main.map(Apartment::Sta)
}

/// Uses the context object of an apartment, if that is there.
pub fn with_context<R>(apartment: Apartment, use_it: impl FnOnce(&mut Context) -> R) -> Option<R> {
    let mut a = APARTMENTS.lock();
    match apartment {
        Apartment::Mta if a.mta == 0 => None,
        Apartment::Mta => Some(use_it(&mut a.mta_context)),
        Apartment::Sta(t) => a.stas.iter_mut().find(|s| s.thread == t).map(|s| use_it(&mut s.context)),
    }
}

// ---------------------------------------------------- in and out ----

#[unsafe(no_mangle)]
pub extern "system" fn CoInitialize(reserved: *mut c_void) -> i32 {
    CoInitializeEx(reserved, COINIT_APARTMENTTHREADED)
}

#[unsafe(no_mangle)]
pub extern "system" fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32 {
    if !reserved.is_null() || flags & !COINIT_FLAGS != 0 {
        return E_INVALIDARG;
    }
    let t = thread();
    // SAFETY: a spy's own functions, with what their contract says.
    t.tell(|spy, table| unsafe {
        (table.pre_initialize)(spy, flags, t.entered.get());
    });
    let mut status = enter(t, flags & COINIT_APARTMENTTHREADED != 0);
    // SAFETY: as above.
    t.tell(|spy, table| unsafe { status = (table.post_initialize)(spy, status, flags, t.entered.get()) });
    status
}

fn enter(t: &Thread, sta: bool) -> i32 {
    if let Some((apartment, _)) = t.apartment.get() {
        if (apartment != Apartment::Mta) != sta {
            return RPC_E_CHANGED_MODE;
        }
        t.entered.set(t.entered.get() + 1);
        return S_FALSE;
    }
    let mut a = APARTMENTS.lock();
    let place = if sta {
        // SAFETY: a plain call.
        let thread = unsafe { GetCurrentThreadId() };
        let home = a.next();
        a.stas.push(Sta { thread, home, context: Context::NONE });
        a.main.get_or_insert(thread);
        (Apartment::Sta(thread), home)
    } else {
        (Apartment::Mta, a.hold_mta())
    };
    drop(a);
    t.apartment.set(Some(place));
    t.entered.set(1);
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoUninitialize() {
    let Some(t) = known() else { return };
    // SAFETY: a spy's own functions, with what their contract says.
    t.tell(|spy, table| unsafe {
        (table.pre_uninitialize)(spy, t.entered.get());
    });
    match t.entered.get() {
        0 => {}
        1 => leave(t),
        n => t.entered.set(n - 1),
    }
    // SAFETY: as above.
    t.tell(|spy, table| unsafe {
        (table.post_uninitialize)(spy, t.entered.get());
    });
}

/// The thread's last CoUninitialize. It is still in its apartment while
/// that ends, so that what it gives back can use COM.
fn leave(t: &Thread) {
    let Some((apartment, _)) = t.apartment.get() else { return };
    let ended = match apartment {
        Apartment::Mta => APARTMENTS.lock().drop_mta(),
        Apartment::Sta(_) => t.apartment.get().map(|(_, home)| home),
    };
    drop(t.filter.take());
    if let Some(home) = ended {
        apartment_ends(apartment, home);
    }
    if let Apartment::Sta(id) = apartment {
        let mut a = APARTMENTS.lock();
        a.stas.retain(|s| s.thread != id);
        a.main = a.main.filter(|m| *m != id);
        drop(a);
        // What others dropped until just now.
        marshal::sweep();
    }
    t.entered.set(0);
    t.apartment.set(None);
    process_ends();
}

fn apartment_ends(apartment: Apartment, home: Home) {
    marshal::apartment_ends(home);
    crate::classes::apartment_ends((apartment, home));
}

/// What ends with the last apartment, if that was it: another thread may have
/// come in while it ended.
fn process_ends() {
    let a = APARTMENTS.lock();
    if !a.stas.is_empty() || a.mta > 0 {
        return;
    }
    crate::context::process_ends();
    drop(a);
    marshal::process_ends();
    crate::classes::process_ends();
}

/// A thread ends, perhaps without its CoUninitialize.
pub fn thread_ends() {
    let Some(t) = known() else { return };
    while t.entered.get() > 0 {
        CoUninitialize();
    }
    for spy in t.spies.take().into_iter().rev() {
        drop(spy);
    }
    drop(t.cancel.take());
    // SAFETY: the box `thread` made, empty of anything that could come back.
    unsafe {
        TlsSetValue(SLOT.load(Ordering::Relaxed), 0);
        drop(Box::from_raw((&raw const *t).cast_mut()));
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn OleInitialize(reserved: *mut c_void) -> i32 {
    let status = CoInitializeEx(reserved, COINIT_APARTMENTTHREADED);
    if status < 0 {
        return status;
    }
    let ole = &thread().ole;
    ole.set(ole.get() + 1);
    if ole.get() == 1 { S_OK } else { S_FALSE }
}

/// Whether the thread is between OleInitialize and OleUninitialize.
pub fn has_ole() -> bool {
    known().is_some_and(|t| t.ole.get() > 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn OleUninitialize() {
    if let Some(t) = known().filter(|t| t.ole.get() > 0) {
        t.ole.set(t.ole.get() - 1);
        CoUninitialize();
    }
}

/// CoGetApartmentType.
///
/// # Safety
/// `kind_out` and `qualifier` are null or take a number each.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetApartmentType(kind_out: *mut i32, qualifier: *mut i32) -> i32 {
    if kind_out.is_null() || qualifier.is_null() {
        return E_INVALIDARG;
    }
    let apartment = current();
    let implicit = apartment.is_some() && known().is_none_or(|t| t.apartment.get().is_none());
    // SAFETY: the caller's contract.
    unsafe {
        kind_out.write(apartment.map_or(APTTYPE_CURRENT, kind));
        qualifier.write(if implicit { APTTYPEQUALIFIER_IMPLICIT_MTA } else { 0 });
    }
    if apartment.is_some() { S_OK } else { CO_E_NOTINITIALIZED }
}

/// CoIncrementMTAUsage: the MTA exists until the cookie is given back.
///
/// # Safety
/// `cookie` is null or takes a cookie.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoIncrementMTAUsage(cookie: *mut usize) -> i32 {
    if cookie.is_null() {
        return E_INVALIDARG;
    }
    let mut a = APARTMENTS.lock();
    a.hold_mta();
    let usage = a.next() as usize;
    a.usages.push(usage);
    // SAFETY: the caller's contract.
    unsafe { cookie.write(usage) };
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoDecrementMTAUsage(cookie: usize) -> i32 {
    let mut a = APARTMENTS.lock();
    let Some(i) = a.usages.iter().position(|u| *u == cookie) else { return E_INVALIDARG };
    a.usages.swap_remove(i);
    let ended = a.drop_mta();
    drop(a);
    if let Some(home) = ended {
        apartment_ends(Apartment::Mta, home);
        process_ends();
    }
    S_OK
}

// ---------------------------------------------------------- spies ----

/// IInitializeSpy's table.
#[repr(C)]
struct SpyTable {
    unknown: Unknown,
    pre_initialize: unsafe extern "system" fn(*mut c_void, u32, u32) -> i32,
    post_initialize: unsafe extern "system" fn(*mut c_void, i32, u32, u32) -> i32,
    pre_uninitialize: unsafe extern "system" fn(*mut c_void, u32) -> i32,
    post_uninitialize: unsafe extern "system" fn(*mut c_void, u32) -> i32,
}

impl Thread {
    /// Calls each spy, the last registered first. One that another spy
    /// takes away meanwhile is not called any more.
    fn tell(&self, mut call: impl FnMut(*mut c_void, &SpyTable)) {
        let mut below = u32::MAX;
        loop {
            let next = self.spies.borrow().iter().rev().find(|(n, _)| *n < below).cloned();
            let Some((n, spy)) = next else { return };
            below = n;
            let spy = Com::clone(&spy);
            // SAFETY: an IInitializeSpy.
            call(spy.raw(), unsafe { spy.table() });
        }
    }
}

/// CoRegisterInitializeSpy: for this thread. The cookie is the thread's ID
/// above the spy's number, as Windows's is.
///
/// # Safety
/// `spy` is null or an object; `cookie` is null or takes a cookie.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoRegisterInitializeSpy(spy: *mut c_void, cookie: *mut u64) -> i32 {
    if spy.is_null() || cookie.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's object.
    let spy = match unsafe { Com::ask(spy, &IID_IINITIALIZESPY) } {
        Ok(spy) => spy,
        Err(status) => return status,
    };
    let mut spies = thread().spies.borrow_mut();
    let number = spies.last().map_or(0, |(n, _)| n + 1);
    spies.push((number, Rc::new(spy)));
    // SAFETY: the caller's contract; a plain call.
    unsafe { cookie.write(u64::from(GetCurrentThreadId()) << 32 | u64::from(number)) };
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoRevokeInitializeSpy(cookie: u64) -> i32 {
    // SAFETY: a plain call.
    let own = cookie >> 32 == u64::from(unsafe { GetCurrentThreadId() });
    let Some(t) = known().filter(|_| own) else { return E_INVALIDARG };
    let mut spies = t.spies.borrow_mut();
    let Some(i) = spies.iter().position(|(n, _)| *n == cookie as u32) else { return E_INVALIDARG };
    let spy = spies.remove(i);
    drop(spies);
    drop(spy);
    S_OK
}

/// CoRegisterMessageFilter: kept for the STA, and given back. Nothing asks
/// it, since only calls between apartments would.
///
/// # Safety
/// `filter` is null or an IMessageFilter; `old` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoRegisterMessageFilter(filter: *mut c_void, old: *mut *mut c_void) -> i32 {
    if !matches!(current(), Some(Apartment::Sta(_))) {
        return CO_E_NOT_SUPPORTED;
    }
    // SAFETY: the caller's contract; the reference to the old one goes with it.
    unsafe {
        let before = thread().filter.replace(Com::share(filter));
        if !old.is_null() {
            old.write(before.map_or(null_mut(), Com::give));
        }
    }
    S_OK
}
