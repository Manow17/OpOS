//! ID3D11Multithread: a lock that a thread may take several times.

use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, Ordering};

/// A CRITICAL_SECTION, which stays where it is once it is made.
#[repr(C, align(8))]
struct Section([u8; 40]);

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn InitializeCriticalSection(section: *mut c_void);
    fn EnterCriticalSection(section: *mut c_void);
    fn LeaveCriticalSection(section: *mut c_void);
    fn DeleteCriticalSection(section: *mut c_void);
}

/// The device's: contexts take it for each call while a program wants it.
pub struct Guard {
    section: alloc::boxed::Box<UnsafeCell<Section>>,
    on: AtomicBool,
}

// SAFETY: a critical section is made for many threads.
unsafe impl Send for Guard {}
// SAFETY: as above.
unsafe impl Sync for Guard {}

/// Ends with the call it guards.
pub struct Guarded<'a>(&'a Guard);

impl Guard {
    pub fn new(on: bool) -> Guard {
        let section = alloc::boxed::Box::new(UnsafeCell::new(Section([0; 40])));
        // SAFETY: room for one, in a place of its own.
        unsafe { InitializeCriticalSection(section.get().cast()) };
        Guard { section, on: AtomicBool::new(on) }
    }

    /// Locks if the program asked for it.
    pub fn call(&self) -> Option<Guarded<'_>> {
        self.on().then(|| {
            self.enter();
            Guarded(self)
        })
    }

    pub fn on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    /// What it was before.
    pub fn set(&self, on: bool) -> bool {
        self.on.swap(on, Ordering::Relaxed)
    }

    pub fn enter(&self) {
        // SAFETY: made in `new`.
        unsafe { EnterCriticalSection(self.section.get().cast()) };
    }

    /// One `enter` of this thread less.
    pub fn leave(&self) {
        // SAFETY: as above.
        unsafe { LeaveCriticalSection(self.section.get().cast()) };
    }
}

impl Drop for Guarded<'_> {
    fn drop(&mut self) {
        self.0.leave();
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        // SAFETY: made in `new`; nobody is in it any more.
        unsafe { DeleteCriticalSection(self.section.get().cast()) };
    }
}

/// The interface, for whoever reaches a guard by `guard()`.
macro_rules! multithread {
    ($class:ident) => {
        impl opos_d3d_abi::d3d11::ID3D11Multithread::Methods for $class {
            unsafe fn Enter(&self) {
                self.guard().enter();
            }
            unsafe fn Leave(&self) {
                self.guard().leave();
            }
            unsafe fn SetMultithreadProtected(&self, on: opos_d3d_abi::BOOL) -> opos_d3d_abi::BOOL {
                self.guard().set(on.is()).into()
            }
            unsafe fn GetMultithreadProtected(&self) -> opos_d3d_abi::BOOL {
                self.guard().on().into()
            }
        }
    };
}
pub(crate) use multithread;
