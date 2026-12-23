//! Xbox controllers for the USB peer, from Microsoft's published protocols:
//! the Xbox 360 pad (MS-XUSBI) and the Xbox One and Series pads
//! (MS-GIPUSB). Piece 10 owns this file and writes them; until then asking
//! for one is an error.

use super::Device;

/// A wired Xbox 360 controller.
pub fn xbox_360() -> Result<Box<dyn Device>, String> {
    Err("the USB peer's Xbox 360 controller is not written yet (piece 10)".into())
}

/// An Xbox One or Series controller.
pub fn xbox_one() -> Result<Box<dyn Device>, String> {
    Err("the USB peer's Xbox One controller is not written yet (piece 10)".into())
}
