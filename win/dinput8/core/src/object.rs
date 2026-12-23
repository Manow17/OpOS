//! A device's objects: its axes, buttons, POVs, keys and collections, as
//! EnumObjects lists them, and the names dinput.h gives their kinds.

use alloc::string::String;
use opos_com::{Guid, guid};

// ------------------------------------------------- DIDFT_*: the type ----

pub const RELAXIS: u32 = 0x1;
pub const ABSAXIS: u32 = 0x2;
pub const AXIS: u32 = 0x3;
pub const PSHBUTTON: u32 = 0x4;
pub const TGLBUTTON: u32 = 0x8;
pub const BUTTON: u32 = 0xC;
pub const POV: u32 = 0x10;
pub const COLLECTION: u32 = 0x40;
pub const NODATA: u32 = 0x80;
/// The object's number among those of its kind, in bits 8 to 23.
pub const INSTANCE: u32 = 0x00FF_FF00;
pub const FFACTUATOR: u32 = 0x0100_0000;
pub const FFEFFECTTRIGGER: u32 = 0x0200_0000;
pub const VENDORDEFINED: u32 = 0x0400_0000;
pub const ALIAS: u32 = 0x0800_0000;
pub const OUTPUT: u32 = 0x1000_0000;
/// In a data format: the object may be missing.
pub const OPTIONAL: u32 = 0x8000_0000;

// ------------------------------------------------ DIDOI_*: the flags ----

pub const DOI_FFACTUATOR: u32 = 0x1;
pub const DOI_FFEFFECTTRIGGER: u32 = 0x2;
pub const DOI_POLLED: u32 = 0x8000;
pub const DOI_ASPECTPOSITION: u32 = 0x100;
pub const DOI_ASPECTMASK: u32 = 0xF00;
pub const DOI_GUIDISUSAGE: u32 = 0x1_0000;

// --------------------------------------------------- what they are ----

pub const GUID_X: Guid = guid("A36D02E0-C9F3-11CF-BFC7-444553540000");
pub const GUID_Y: Guid = guid("A36D02E1-C9F3-11CF-BFC7-444553540000");
pub const GUID_Z: Guid = guid("A36D02E2-C9F3-11CF-BFC7-444553540000");
pub const GUID_RZ: Guid = guid("A36D02E3-C9F3-11CF-BFC7-444553540000");
pub const GUID_SLIDER: Guid = guid("A36D02E4-C9F3-11CF-BFC7-444553540000");
pub const GUID_BUTTON: Guid = guid("A36D02F0-C9F3-11CF-BFC7-444553540000");
pub const GUID_POV: Guid = guid("A36D02F2-C9F3-11CF-BFC7-444553540000");
pub const GUID_UNKNOWN: Guid = guid("A36D02F3-C9F3-11CF-BFC7-444553540000");
pub const GUID_RX: Guid = guid("A36D02F4-C9F3-11CF-BFC7-444553540000");
pub const GUID_RY: Guid = guid("A36D02F5-C9F3-11CF-BFC7-444553540000");
pub const GUID_KEY: Guid = guid("55728220-D33C-11CF-BFC7-444553540000");

/// One object of a device. Its value is an `i32` in the device's own
/// terms: an axis's logical value (or motion since the last one), a
/// button's 0 or 1, a hat's logical value.
#[derive(Clone)]
pub struct Object {
    pub guid: Guid,
    /// Its place in the device's own data format.
    pub offset: u32,
    /// DIDFT_* with its instance.
    pub kind: u32,
    /// DIDOI_*.
    pub flags: u32,
    pub name: String,
    pub usage_page: u16,
    pub usage: u16,
    /// The link collection it belongs to.
    pub collection: u16,
    pub report_id: u16,
    /// The HID unit and its exponent.
    pub dimension: u32,
    pub exponent: u16,
    /// Of a force feedback actuator.
    pub max_force: u32,
    pub force_resolution: u32,
    /// The lowest and highest value it takes; for a hat, its positions.
    pub logical: (i32, i32),
    pub physical: (i32, i32),
}

impl Object {
    pub fn instance(&self) -> u32 {
        (self.kind & INSTANCE) >> 8
    }
    pub fn is_axis(&self) -> bool {
        self.kind & AXIS != 0
    }
    pub fn is_button(&self) -> bool {
        self.kind & BUTTON != 0
    }
    pub fn is_pov(&self) -> bool {
        self.kind & POV != 0
    }
}
