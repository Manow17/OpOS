//! The HidP_* functions' core (`hid.dll` is a thin layer over it), and
//! controllers as HID devices.
//!
//! * [`pad`]: an Xbox or injected controller as a HID gamepad: its
//!   descriptor and its reports.
//! * [`preparsed`]: OpOS's preparsed data, one flat block made from a
//!   report descriptor, and its validation.
//! * [`caps`]: what a collection has: HIDP_CAPS, the link collections, the
//!   button and value capabilities.
//! * [`query`]: usages, values and data in reports.
//! * [`scan`]: keyboard usages as i8042 scan codes.
//!
//! What Windows leaves open is as measured on Windows 11 (the order of the
//! checks, what a list holds after an error, sign extension), except where a
//! comment says otherwise.
//!
//! Programs hand over blocks and reports they may have damaged: everything
//! read from either is checked, and nothing here panics on them.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod caps;
pub mod pad;
pub mod preparsed;
pub mod query;
pub mod scan;
#[cfg(test)]
mod tests;

/// An HIDP_STATUS_* code other than success.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Status(pub u32);

impl Status {
    /// The value in the report is a null value (a warning, not an error).
    pub const NULL: Status = Status(0x8011_0001);
    pub const INVALID_PREPARSED_DATA: Status = Status(0xC011_0001);
    pub const INVALID_REPORT_TYPE: Status = Status(0xC011_0002);
    pub const INVALID_REPORT_LENGTH: Status = Status(0xC011_0003);
    pub const USAGE_NOT_FOUND: Status = Status(0xC011_0004);
    pub const VALUE_OUT_OF_RANGE: Status = Status(0xC011_0005);
    pub const BAD_LOG_PHY_VALUES: Status = Status(0xC011_0006);
    pub const BUFFER_TOO_SMALL: Status = Status(0xC011_0007);
    pub const I8042_TRANS_UNKNOWN: Status = Status(0xC011_0009);
    pub const INCOMPATIBLE_REPORT_ID: Status = Status(0xC011_000A);
    pub const NOT_VALUE_ARRAY: Status = Status(0xC011_000B);
    pub const IS_VALUE_ARRAY: Status = Status(0xC011_000C);
    pub const DATA_INDEX_NOT_FOUND: Status = Status(0xC011_000D);
    pub const DATA_INDEX_OUT_OF_RANGE: Status = Status(0xC011_000E);
    pub const BUTTON_NOT_PRESSED: Status = Status(0xC011_000F);
    pub const REPORT_DOES_NOT_EXIST: Status = Status(0xC011_0010);
    pub const NOT_IMPLEMENTED: Status = Status(0xC011_0020);
    pub const NOT_BUTTON_ARRAY: Status = Status(0xC011_0021);
}
