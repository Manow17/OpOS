//! Objects that programs hold: two counts, and faces for their interfaces.
//!
//! What a program releases for the last time lives on while a context has it
//! bound or a view shows it; `Get` then gives the same pointer again, with a
//! count of 1. So the program's count and our own are two numbers. As long as
//! the program's is not 0 it is one of ours too, and the object goes when
//! ours reaches 0.

use crate::{Guid, IID_IUNKNOWN};
use alloc::boxed::Box;
use core::ffi::c_void;
use core::mem::MaybeUninit;
use core::ops::Deref;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_com::{E_INVALIDARG, E_NOINTERFACE, S_OK};

/// `refs` is what programs see; `holds` is what keeps the object alive: each
/// [`Held`], and one for the program while `refs` is not 0.
#[repr(C)]
pub struct Counts {
    pub refs: AtomicU32,
    pub holds: AtomicU32,
}

impl Counts {
    /// Of a new object, which its maker holds.
    pub const fn new() -> Counts {
        Counts { refs: AtomicU32::new(0), holds: AtomicU32::new(1) }
    }
}

impl Default for Counts {
    fn default() -> Counts {
        Counts::new()
    }
}

/// An object that programs hold, made by [`Held::new`].
pub trait Object: Sized + 'static {
    fn counts(&self) -> &Counts;
    /// The face for an interface. IUnknown always gets the same one.
    fn query(&self, iid: &Guid) -> Option<*mut c_void>;
    /// The program's count reached 0, or left it again.
    fn released(&self) {}
    fn taken(&self) {}
}

/// What an interface pointer points to.
#[repr(C)]
pub struct Face<T: 'static> {
    pub table: &'static T,
    pub object: *const c_void,
}

// SAFETY: a table and an address, which nobody changes.
unsafe impl<T: Sync> Send for Face<T> {}
// SAFETY: as above.
unsafe impl<T: Sync> Sync for Face<T> {}

impl<T> Face<T> {
    /// `object`: the address [`Held::new`] tells.
    pub const fn new(table: &'static T, object: *const c_void) -> Face<T> {
        Face { table, object }
    }

    /// This face if `iid` is one of `iids`, or IUnknown's.
    pub fn answers(&self, iid: &Guid, iids: &[Guid]) -> Option<*mut c_void> {
        (iids.contains(iid) || *iid == IID_IUNKNOWN).then_some((&raw const *self).cast_mut().cast())
    }
}

/// QueryInterface; `out` can be written.
pub unsafe fn answer<T: Object>(object: &T, iid: Option<&Guid>, out: *mut *mut c_void) -> i32 {
    let face = iid.and_then(|iid| object.query(iid));
    // SAFETY: the caller's word.
    unsafe { out.write(face.unwrap_or(core::ptr::null_mut())) };
    match (iid, face) {
        (None, _) => E_INVALIDARG,
        (_, None) => E_NOINTERFACE,
        _ => {
            take(object);
            S_OK
        }
    }
}

/// AddRef: the program's new count.
pub fn take<T: Object>(object: &T) -> u32 {
    let counts = object.counts();
    let before = counts.refs.fetch_add(1, Ordering::Relaxed);
    if before == 0 {
        counts.holds.fetch_add(1, Ordering::Relaxed);
        object.taken();
    }
    before + 1
}

/// Release: the program's new count. One release too many changes nothing
/// while something of ours still holds the object.
///
/// # Safety
/// The object lives; nobody uses `object` afterwards if it was the last hold.
pub unsafe fn give_up<T: Object>(object: &T) -> u32 {
    let refs = &object.counts().refs;
    let Ok(before) = refs.try_update(Ordering::AcqRel, Ordering::Relaxed, |n| n.checked_sub(1)) else { return 0 };
    if before == 1 {
        object.released();
        // SAFETY: the program's hold ends here.
        unsafe { let_go(NonNull::from(object)) };
    }
    before - 1
}

/// Ends one hold; the last one frees the object.
unsafe fn let_go<T: Object>(object: NonNull<T>) {
    // SAFETY: the caller has a hold, so the object lives until here. Whoever
    // takes the count to 0 is the last to know it (AcqRel).
    unsafe {
        if object.as_ref().counts().holds.fetch_sub(1, Ordering::AcqRel) == 1 {
            drop(Box::from_raw(object.as_ptr()));
        }
    }
}

/// A hold on an object; `Clone` and `Drop` count.
pub struct Held<T: Object>(NonNull<T>);

// SAFETY: a counted pointer to an object that may be shared.
unsafe impl<T: Object + Send + Sync> Send for Held<T> {}
// SAFETY: as above.
unsafe impl<T: Object + Send + Sync> Sync for Held<T> {}

impl<T: Object> Held<T> {
    /// Makes an object: `make` gets the address it will have, for its faces,
    /// and may not look there. Its [`Counts`] are new ones.
    pub fn new(make: impl FnOnce(*const c_void) -> T) -> Held<T> {
        let mut place: Box<MaybeUninit<T>> = Box::new(MaybeUninit::uninit());
        let made = make(place.as_ptr().cast());
        place.write(made);
        Held(NonNull::from(Box::leak(place)).cast())
    }

    /// Another hold on an object at hand.
    pub fn of(object: &T) -> Held<T> {
        object.counts().holds.fetch_add(1, Ordering::Relaxed);
        Held(NonNull::from(object))
    }

    /// Gives the program the object as an interface: a count for it.
    pub fn give(&self, iid: &Guid) -> Option<*mut c_void> {
        let face = self.query(iid)?;
        take(&**self);
        Some(face)
    }
}

impl<T: Object> Deref for Held<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: held, so it lives.
        unsafe { self.0.as_ref() }
    }
}

impl<T: Object> Clone for Held<T> {
    fn clone(&self) -> Held<T> {
        Held::of(self)
    }
}

impl<T: Object> Drop for Held<T> {
    fn drop(&mut self) {
        // SAFETY: this hold ends here.
        unsafe { let_go(self.0) };
    }
}
