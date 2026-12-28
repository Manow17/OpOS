//! An interface pointer of the program's, with a count of ours.

use core::ffi::c_void;
use core::ptr::NonNull;
use opos_com::{Guid, S_OK, Unknown};

pub struct Com(NonNull<c_void>);

// SAFETY: a counted COM pointer. Devices may be used from any thread, and
// nothing but devices is kept in one.
unsafe impl Send for Com {}
// SAFETY: as above.
unsafe impl Sync for Com {}

impl Com {
    /// Takes over a count the caller has.
    ///
    /// # Safety
    /// `pointer` is null or an interface pointer with a count to give.
    pub unsafe fn owned(pointer: *mut c_void) -> Option<Com> {
        NonNull::new(pointer).map(Com)
    }

    /// Asks an object for an interface.
    ///
    /// # Safety
    /// `pointer` is null or an interface pointer.
    pub unsafe fn ask(pointer: *mut c_void, iid: &Guid) -> Result<Com, i32> {
        let mut out = core::ptr::null_mut();
        // SAFETY: the caller's word: it points to its table.
        let answer = match unsafe { pointer.cast::<*const Unknown>().as_ref() } {
            // SAFETY: as above.
            Some(table) => unsafe { ((**table).query)(pointer, iid, &mut out) },
            None => opos_com::E_POINTER,
        };
        // SAFETY: a success gives a pointer with a count.
        unsafe { Com::owned(out) }.filter(|_| answer == S_OK).ok_or(answer)
    }

    pub fn pointer(&self) -> *mut c_void {
        self.0.as_ptr()
    }

    /// QueryInterface for the program: null where it is refused.
    ///
    /// # Safety
    /// `iid` is null or a GUID, `out` can be written.
    pub unsafe fn give(&self, iid: *const Guid, out: *mut *mut c_void) -> i32 {
        // SAFETY: the caller's word, and our count keeps the object alive.
        unsafe { (self.table().query)(self.pointer(), iid, out) }
    }

    fn table(&self) -> &Unknown {
        // SAFETY: an interface pointer points to its table; we hold a count.
        unsafe { &**self.0.as_ptr().cast::<*const Unknown>() }
    }
}

impl Clone for Com {
    fn clone(&self) -> Com {
        // SAFETY: the object lives.
        unsafe { (self.table().add_ref)(self.pointer()) };
        Com(self.0)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: the count that is ours.
        unsafe { (self.table().release)(self.pointer()) };
    }
}
