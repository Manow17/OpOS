//! Xbox 360 controllers (Microsoft's MS-XUSBI; interface class 0xFF,
//! subclass 0x5D, protocol 1), their packets read by `opos-xbox`. Phase 7
//! piece 10 writes the driver.

use super::{Device, Info, Interface, UsbError};
use alloc::sync::Arc;

/// A controller's reports, as its interrupt pipe's driver.
pub struct Pad;

impl Pad {
    /// A report arrived (interrupt context).
    pub fn report(&mut self, _dev: &Device, _data: &[u8]) {}
}

/// Starts the vendor-specific interface `_iface` if it is one of these
/// controllers; false if it is not.
pub fn attach(_dev: &Arc<Device>, _iface: &Interface, _info: &mut Info) -> Result<bool, UsbError> {
    Ok(false)
}

/// Gives the pads of `_dev` that came a slot and takes it from those that
/// went (from the USB thread); those of `gip.rs` too.
pub fn check(_dev: &Arc<Device>) {}

/// The device is gone (from the USB thread): its controllers go too, those
/// of `gip.rs` as well.
pub fn detach(_dev: &Arc<Device>) {}
