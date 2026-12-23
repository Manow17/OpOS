//! Making and reaching objects: a `#[repr(C)]` struct with a [`Head`], its
//! [`Face`]s and its own fields, in the process heap (see `opos_com`).

use alloc::boxed::Box;
use core::ffi::c_void;
use core::sync::atomic::AtomicU32;
use opos_com::{Face, Head, Kind, Unknown};

/// The head of a new object: one reference, its maker's.
pub fn head(kind: &'static Kind) -> Head {
    Head { refs: AtomicU32::new(1), kind }
}

/// Makes an object where it stays: `make` is told the address, for its
/// faces ([`face`]).
pub fn new<T>(make: impl FnOnce(*const Head) -> T) -> *mut T {
    let at = Box::into_raw(Box::<T>::new_uninit()) as *mut T;
    // SAFETY: new memory for a T, written whole before anything reads it.
    unsafe { at.write(make(at as *const Head)) };
    at
}

pub fn face<V>(table: &'static V, object: *const Head) -> Face<V> {
    Face { table, object }
}

/// [`Kind::destroy`] of an object made by [`new`].
///
/// # Safety
/// `head` is a `T` from `new` whose count is 0.
pub unsafe fn destroy<T>(head: *mut Head) {
    // SAFETY: the caller's word.
    drop(unsafe { Box::from_raw(head as *mut T) });
}

/// The object `this` is a face of.
///
/// # Safety
/// `this` is an interface pointer to a living `T`, which outlives `'a`: a
/// caller holds a reference for the length of its call.
pub unsafe fn of<'a, T>(this: *mut c_void) -> &'a T {
    // SAFETY: every face has the object's address in its second word.
    unsafe { &*((*(this as *const Face<Unknown>)).object as *const T) }
}

/// A counted reference to an interface of somebody else's object.
pub struct Theirs(*mut c_void);

// SAFETY: only what may be called from any thread is kept here: completion
// handlers that said they are agile, and WASAPI's own objects.
unsafe impl Send for Theirs {}
// SAFETY: as above.
unsafe impl Sync for Theirs {}

impl Theirs {
    /// Takes over a reference the caller has.
    ///
    /// # Safety
    /// `p` is a living object's interface pointer.
    pub unsafe fn adopt(p: *mut c_void) -> Theirs {
        Theirs(p)
    }

    pub fn raw(&self) -> *mut c_void {
        self.0
    }

    /// The interface's table.
    ///
    /// # Safety
    /// `V` is the table of the interface it was made from.
    pub unsafe fn table<V>(&self) -> &V {
        // SAFETY: the caller's word; we hold a reference.
        unsafe { &**(self.0 as *const *const V) }
    }
}

impl Drop for Theirs {
    fn drop(&mut self) {
        // SAFETY: every interface begins with IUnknown; the reference is ours
        // to give back.
        unsafe { (self.table::<Unknown>().release)(self.0) };
    }
}
