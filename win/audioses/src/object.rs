//! Making and reaching objects: a `#[repr(C)]` struct with a [`Head`], its
//! [`Face`]s and its own fields, in the process heap (see `opos_com`).

use alloc::boxed::Box;
use core::ffi::c_void;
use core::sync::atomic::AtomicU32;
use opos_com::{Face, Guid, Head, Kind, query, release};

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
    unsafe { &*((*(this as *const Face<opos_com::Unknown>)).object as *const T) }
}

/// Gives a new object's interface `iid` to a program, with the reference
/// its maker had; without that interface the object goes away here.
///
/// # Safety
/// `face` is a face of an object the caller has the only reference to;
/// `out` can be written.
pub unsafe fn give(face: *mut c_void, iid: &Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        let result = query(face, iid, out);
        release(face);
        result
    }
}

/// A counted reference to an interface a program gave (a callback).
pub struct Theirs(*mut c_void);

// SAFETY: WASAPI's callbacks are called from any thread, as documented.
unsafe impl Send for Theirs {}
// SAFETY: as above.
unsafe impl Sync for Theirs {}

impl Theirs {
    /// Takes a reference of its own.
    ///
    /// # Safety
    /// `p` is a living object's interface pointer.
    pub unsafe fn new(p: *mut c_void) -> Theirs {
        // SAFETY: every interface begins with IUnknown.
        unsafe { ((**(p as *const *const opos_com::Unknown)).add_ref)(p) };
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

impl Clone for Theirs {
    fn clone(&self) -> Theirs {
        // SAFETY: we hold a reference.
        unsafe { Theirs::new(self.0) }
    }
}

impl Drop for Theirs {
    fn drop(&mut self) {
        // SAFETY: the reference `new` took.
        unsafe { ((**(self.0 as *const *const opos_com::Unknown)).release)(self.0) };
    }
}
