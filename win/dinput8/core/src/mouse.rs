//! The system mouse's objects, as Windows 11 lists them: three relative
//! axes and eight buttons, at DIMOUSESTATE2's offsets.

use crate::object::*;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use opos_com::Guid;

pub const AXES: usize = 3;
pub const BUTTONS: usize = 8;
/// What one notch of the wheel moves its axis (DIPROP_GRANULARITY).
pub const NOTCH: i32 = 120;

pub fn objects() -> Vec<Object> {
    let axes = [(GUID_X, "X-axis"), (GUID_Y, "Y-axis"), (GUID_Z, "Wheel")];
    let axes = axes.into_iter().enumerate().map(|(i, (guid, name))| object(guid, i as u32 * 4, (i as u32) << 8 | RELAXIS, DOI_ASPECTPOSITION, name.into()));
    // A button's instance goes on from the axes', as on Windows.
    let buttons = (0..BUTTONS as u32).map(|n| object(GUID_BUTTON, 12 + n, (AXES as u32 + n) << 8 | PSHBUTTON, 0, format!("Button {n}")));
    axes.chain(buttons).collect()
}

/// An object of a device that is not HID.
pub(crate) fn object(guid: Guid, offset: u32, kind: u32, flags: u32, name: String) -> Object {
    Object {
        guid,
        offset,
        kind,
        flags,
        name,
        usage_page: 0,
        usage: 0,
        collection: 0,
        report_id: 0,
        dimension: 0,
        exponent: 0,
        max_force: 0,
        force_resolution: 0,
        logical: (i32::MIN, i32::MAX),
        physical: (i32::MIN, i32::MAX),
    }
}
