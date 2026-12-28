//! What Direct3D 10 to 12 and DXGI know of each other's objects.
//!
//! * A program gives a factory its device, or a queue of Direct3D 12's. Both
//!   answer [`IDrawsSource`], which leads to their [`Draws`].
//! * A program gives a device's maker an adapter: [`adapter`] is ours, and
//!   [`default_adapter`] stands in where it gives none.
//! * [`Settings`] are IDXGIDevice1's, which every device keeps.
//!
//! **Around a present:** `Draws::finish` leaves each back buffer in
//! `Use::Common` before it calls `last`, and finds it so afterwards. The list
//! holds what `last` names until it is over (`Hold::Everything`).

use crate::adapter::{Adapter, OWN_ADAPTER};
use crate::com::Com;
use crate::factory::Factory;
use crate::{Draws, code};
use alloc::sync::Arc;
use core::ffi::c_void;
use core::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use opos_com::{E_INVALIDARG, Guid, S_OK, guid};
use opos_d3d_abi::dxgi::{DXGI_ERROR_INVALID_CALL, DXGI_ERROR_NOT_FOUND, DXGI_ERROR_UNSUPPORTED, IDXGIDevice};
use opos_d3d_abi::{Held, IUnknown, interface};
use opos_d3d_common::Gpu;

/// Whom a swap chain draws with.
pub struct Source {
    pub draws: Arc<dyn Draws>,
    pub settings: Arc<Settings>,
    /// The device's IUnknown with a count, which the chain keeps; a queue
    /// gives its device's.
    pub device: Com,
    /// A queue of Direct3D 12's: flip chains only.
    pub queue: bool,
}

interface! {
    /// Ours alone, for devices and queues.
    IDrawsSource: IUnknown = guid("6f704f53-0d13-4d5e-9c1a-5d4758490001"); {
        fn Source(out: *mut Option<Source>) -> i32;
    }
}

/// The program's device or queue. A device that knows nothing of chains is
/// DXGI_ERROR_UNSUPPORTED, everything else is not even one.
///
/// # Safety
/// `device` is null or an interface pointer.
pub(crate) unsafe fn source(device: *mut c_void) -> Result<Source, i32> {
    // SAFETY: the caller's word.
    let Ok(face) = (unsafe { Com::ask(device, &IDrawsSource::IIDS[0]) }) else {
        // SAFETY: as above.
        let is_device = unsafe { Com::ask(device, &IDXGIDevice::IIDS[0]) }.is_ok();
        return Err(if is_device { DXGI_ERROR_UNSUPPORTED } else { DXGI_ERROR_INVALID_CALL });
    };
    let mut out = None;
    // SAFETY: only our own classes answer that IID.
    unsafe { ((**face.pointer().cast::<*const IDrawsSource::Table>()).Source)(face.pointer(), &mut out) };
    out.ok_or(DXGI_ERROR_UNSUPPORTED)
}

/// What IDXGIDevice1 keeps.
pub struct Settings {
    latency: AtomicU32,
    priority: AtomicI32,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { latency: AtomicU32::new(3), priority: AtomicI32::new(0) }
    }
}

impl Settings {
    /// Pictures that may be on their way to the screen; 0: as at first.
    pub fn set_latency(&self, most: u32) -> i32 {
        if most > 16 {
            return DXGI_ERROR_INVALID_CALL;
        }
        self.latency.store(most, Ordering::Relaxed);
        S_OK
    }

    pub fn latency(&self) -> u32 {
        self.latency.load(Ordering::Relaxed)
    }

    pub fn set_priority(&self, level: i32) -> i32 {
        if !(-7..=7).contains(&level) {
            return E_INVALIDARG;
        }
        self.priority.store(level, Ordering::Relaxed);
        S_OK
    }

    pub fn priority(&self) -> i32 {
        self.priority.load(Ordering::Relaxed)
    }
}

/// The adapter a program made a device with, if it is one of ours.
///
/// # Safety
/// `pointer` is null or an interface pointer.
pub unsafe fn adapter(pointer: *mut c_void) -> Option<Held<Adapter>> {
    // SAFETY: the caller's word.
    let face = unsafe { Com::ask(pointer, &OWN_ADAPTER) }.ok()?;
    // SAFETY: only our adapters answer that IID, with their one face.
    Some(unsafe { Held::of(opos_d3d_abi::object::<Adapter>(face.pointer())) })
}

/// The adapter of a device made without one: the first, or WARP's.
pub fn default_adapter(warp: bool) -> Result<Held<Adapter>, i32> {
    let factory = Factory::new(0, false);
    if warp { factory.warp() } else { factory.adapter(0) }.ok_or(DXGI_ERROR_NOT_FOUND)
}

impl Adapter {
    /// The process's opening of it.
    pub fn gpu(&self) -> Result<Arc<Gpu>, i32> {
        opos_d3d_common::gpu(self.id()).map_err(code)
    }

    /// The program's pointer to it, with a count.
    pub fn give(&self, iid: &Guid) -> Option<*mut c_void> {
        Held::of(self).give(iid)
    }
}
