//! `opos-xbox`: what Xbox controllers say on USB, as bytes to states and
//! back, written from Microsoft's Open Specifications alone.
//!
//! * [`xusb`]: Xbox 360 pads and their wireless receiver ([MS-XUSBI] 1.0).
//! * [`gip`]: Xbox One and Series pads, the Gaming Input Protocol
//!   ([MS-GIPUSB] 1.0): messages, and the host's side of the conversation
//!   that starts a pad.
//!
//! Everything a device sends is taken as hostile: no length it names is
//! believed before it is checked, nothing is allocated, and a report that
//! is not as the document has it is an [`Error`], never a guess. The
//! device's side is here too, for the tests and for the pads the test
//! harness plays. The drivers are `kernel/src/drivers/usb/{xusb,gip}.rs`.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod gip;
pub mod xusb;

#[cfg(test)]
mod tests;

/// What a gamepad's controls are at, in XInput's terms: the triggers rest
/// at 0, the sticks at 0 with right and up positive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// The bits of [`button`].
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub left_x: i16,
    pub left_y: i16,
    pub right_x: i16,
    pub right_y: i16,
}

/// The bits of [`State::buttons`]: XInput's, which are also those of an
/// Xbox 360 pad's report (MS-XUSBI 3.2.5.1.1).
pub mod button {
    pub const UP: u16 = 0x0001;
    pub const DOWN: u16 = 0x0002;
    pub const LEFT: u16 = 0x0004;
    pub const RIGHT: u16 = 0x0008;
    /// Start, or Menu.
    pub const START: u16 = 0x0010;
    /// Back, or View.
    pub const BACK: u16 = 0x0020;
    pub const LEFT_THUMB: u16 = 0x0040;
    pub const RIGHT_THUMB: u16 = 0x0080;
    pub const LEFT_SHOULDER: u16 = 0x0100;
    pub const RIGHT_SHOULDER: u16 = 0x0200;
    pub const GUIDE: u16 = 0x0400;
    pub const A: u16 = 0x1000;
    pub const B: u16 = 0x2000;
    pub const X: u16 = 0x4000;
    pub const Y: u16 = 0x8000;
    /// Every bit that is a button.
    pub const ALL: u16 = 0xF7FF;
}

/// Why a packet was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// It ends before what it announces.
    Short,
    /// A length in it is not the one its kind has.
    Length,
    /// A field holds a value the document does not allow.
    Value,
    /// Its kind is not one the document defines (or not this way round).
    Unknown,
}

/// The little-endian 16 bits at `at`, which the caller has checked.
fn word(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
