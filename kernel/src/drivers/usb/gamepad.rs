//! USB gamepads and joysticks that describe themselves (HID), mapped to
//! XInput's layout. Phase 7 piece 9 writes the driver.

use super::{Device, Info, Interface, UsbError};
use alloc::sync::Arc;

/// A controller's reports, as its interrupt pipe's driver.
pub struct Gamepad;

impl Gamepad {
    /// A report arrived (interrupt context).
    pub fn report(&mut self, _data: &[u8]) {}
}

/// Starts the HID interface `_iface` if it is one of these
/// controllers; false if it is not.
pub fn attach(_dev: &Arc<Device>, _iface: &Interface, _info: &mut Info) -> Result<bool, UsbError> {
    Ok(false)
}

/// The device is gone (from the USB thread): its controller goes too.
pub fn detach(_dev: &Arc<Device>) {}
