//! dinput.h's structures, constants and results that the whole DLL uses
//! (effects have theirs in `effect.rs`).

use opos_com::{Guid, guid};

// ------------------------------------------------------------ results ----

pub const S_OK: i32 = 0;
pub const S_FALSE: i32 = 1;
/// The change had no effect (DI_NOEFFECT, DI_PROPNOEFFECT), some input was
/// lost (DI_BUFFEROVERFLOW), or the device is known but not there
/// (DI_NOTATTACHED).
pub const DI_NOEFFECT: i32 = 1;
pub const DI_BUFFEROVERFLOW: i32 = 1;
pub const DI_NOTATTACHED: i32 = 1;

const fn code(value: u32) -> i32 {
    value as i32
}
pub const E_NOTIMPL: i32 = code(0x8000_4001);
pub const E_POINTER: i32 = code(0x8000_4003);
pub const E_FAIL: i32 = code(0x8000_4005);
pub const E_HANDLE: i32 = code(0x8007_0006);
pub const DIERR_INVALIDPARAM: i32 = code(0x8007_0057);
pub const DIERR_UNSUPPORTED: i32 = E_NOTIMPL;
pub const DIERR_NOAGGREGATION: i32 = code(0x8004_0110);
pub const DIERR_DEVICENOTREG: i32 = code(0x8004_0154);
pub const DIERR_UNPLUGGED: i32 = code(0x8004_0209);
pub const DIERR_NOTFOUND: i32 = code(0x8007_0002);
/// Also DIERR_READONLY and DIERR_HANDLEEXISTS.
pub const DIERR_OTHERAPPHASPRIO: i32 = code(0x8007_0005);
pub const DIERR_READONLY: i32 = DIERR_OTHERAPPHASPRIO;
pub const DIERR_NOTACQUIRED: i32 = code(0x8007_000C);
pub const DIERR_NOTINITIALIZED: i32 = code(0x8007_0015);
pub const DIERR_INPUTLOST: i32 = code(0x8007_001E);
pub const DIERR_ACQUIRED: i32 = code(0x8007_00AA);
pub const DIERR_OLDDIRECTINPUTVERSION: i32 = code(0x8007_047E);
pub const DIERR_BETADIRECTINPUTVERSION: i32 = code(0x8007_0481);
pub const DIERR_NOTBUFFERED: i32 = code(0x8004_0207);
pub const DIERR_NOTEXCLUSIVEACQUIRED: i32 = code(0x8004_0205);

// ------------------------------------------------------- GUIDs, names ----

pub const CLSID_DIRECTINPUT8: Guid = guid("25E609E4-B259-11CF-BFC7-444553540000");
pub const CLSID_DIRECTINPUTDEVICE8: Guid = guid("25E609E5-B259-11CF-BFC7-444553540000");
pub const IID_DIRECTINPUT8A: Guid = guid("BF798030-483A-4DA2-AA99-5D64ED369700");
pub const IID_DIRECTINPUT8W: Guid = guid("BF798031-483A-4DA2-AA99-5D64ED369700");
pub const IID_DEVICE8A: Guid = guid("54D41080-DC15-4833-A41B-748F73A38179");
pub const IID_DEVICE8W: Guid = guid("54D41081-DC15-4833-A41B-748F73A38179");

pub const SYS_MOUSE: Guid = guid("6F1D2B60-D5A0-11CF-BFC7-444553540000");
pub const SYS_KEYBOARD: Guid = guid("6F1D2B61-D5A0-11CF-BFC7-444553540000");
pub const NO_GUID: Guid = Guid { a: 0, b: 0, c: 0, d: [0; 8] };

pub const DIRECTINPUT_VERSION: u32 = 0x0800;

pub const DEVCLASS_ALL: u32 = 0;
pub const DEVCLASS_DEVICE: u32 = 1;
pub const DEVCLASS_POINTER: u32 = 2;
pub const DEVCLASS_KEYBOARD: u32 = 3;
pub const DEVCLASS_GAMECTRL: u32 = 4;

pub const DIDC_ATTACHED: u32 = 0x1;
pub const DIDC_FORCEFEEDBACK: u32 = 0x100;

pub const DISCL_EXCLUSIVE: u32 = 0x1;
pub const DISCL_NONEXCLUSIVE: u32 = 0x2;
pub const DISCL_FOREGROUND: u32 = 0x4;
pub const DISCL_BACKGROUND: u32 = 0x8;
pub const DISCL_NOWINKEY: u32 = 0x10;

pub const DIPH_DEVICE: u32 = 0;
pub const DIPH_BYOFFSET: u32 = 1;
pub const DIPH_BYID: u32 = 2;
pub const DIPH_BYUSAGE: u32 = 3;

pub const DIGDD_PEEK: u32 = 1;

/// DIPROP_*: small numbers where a GUID's address is expected.
pub mod prop {
    pub const BUFFERSIZE: usize = 1;
    pub const AXISMODE: usize = 2;
    pub const GRANULARITY: usize = 3;
    pub const RANGE: usize = 4;
    pub const DEADZONE: usize = 5;
    pub const SATURATION: usize = 6;
    pub const FFGAIN: usize = 7;
    pub const FFLOAD: usize = 8;
    pub const AUTOCENTER: usize = 9;
    pub const CALIBRATIONMODE: usize = 10;
    pub const CALIBRATION: usize = 11;
    pub const GUIDANDPATH: usize = 12;
    pub const INSTANCENAME: usize = 13;
    pub const PRODUCTNAME: usize = 14;
    pub const JOYSTICKID: usize = 15;
    pub const PORTDISPLAYNAME: usize = 16;
    pub const PHYSICALRANGE: usize = 18;
    pub const LOGICALRANGE: usize = 19;
    pub const KEYNAME: usize = 20;
    pub const APPDATA: usize = 22;
    pub const SCANCODE: usize = 23;
    pub const VIDPID: usize = 24;
    pub const USERNAME: usize = 25;
    pub const TYPENAME: usize = 26;
}

// ---------------------------------------------------------- structures ----

pub const MAX_PATH: usize = 260;

/// The two alphabets of the API: a structure's text field and how it is
/// filled.
pub trait Text: Copy + 'static {
    /// IDirectInputDevice8 in this alphabet.
    const DEVICE: Guid;
    /// `text`, cut to the field and zero-terminated.
    fn write(text: &str) -> [Self; MAX_PATH];
}
impl Text for u8 {
    const DEVICE: Guid = IID_DEVICE8A;
    /// Names are ASCII; anything else is '?', as an A call would give for
    /// a character its code page does not have.
    fn write(text: &str) -> [u8; MAX_PATH] {
        let mut out = [0; MAX_PATH];
        for (to, c) in out[..MAX_PATH - 1].iter_mut().zip(text.chars()) {
            *to = if c.is_ascii() { c as u8 } else { b'?' };
        }
        out
    }
}
impl Text for u16 {
    const DEVICE: Guid = IID_DEVICE8W;
    fn write(text: &str) -> [u16; MAX_PATH] {
        let mut out = [0; MAX_PATH];
        for (to, c) in out[..MAX_PATH - 1].iter_mut().zip(text.encode_utf16()) {
            *to = c;
        }
        out
    }
}

/// DIDEVCAPS; its first 24 bytes are DirectX 3's.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DevCaps {
    pub size: u32,
    pub flags: u32,
    pub dev_type: u32,
    pub axes: u32,
    pub buttons: u32,
    pub povs: u32,
    pub ff_sample_period: u32,
    pub ff_min_time: u32,
    pub firmware: u32,
    pub hardware: u32,
    pub ff_driver: u32,
}
pub const DEVCAPS_DX3: u32 = 24;

/// DIDEVICEINSTANCE; DirectX 3's ends before `ff_driver`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DeviceInstance<C: Text> {
    pub size: u32,
    pub instance: Guid,
    pub product: Guid,
    pub dev_type: u32,
    pub instance_name: [C; MAX_PATH],
    pub product_name: [C; MAX_PATH],
    pub ff_driver: Guid,
    pub usage_page: u16,
    pub usage: u16,
}

/// DIDEVICEOBJECTINSTANCE; DirectX 3's ends after `name`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ObjectInstance<C: Text> {
    pub size: u32,
    pub guid: Guid,
    pub offset: u32,
    pub kind: u32,
    pub flags: u32,
    pub name: [C; MAX_PATH],
    pub max_force: u32,
    pub force_resolution: u32,
    pub collection: u16,
    pub designator: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub dimension: u32,
    pub exponent: u16,
    pub report_id: u16,
}

/// DIPROPHEADER, before every property's value.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PropHeader {
    pub size: u32,
    pub header_size: u32,
    pub object: u32,
    pub how: u32,
}

/// DIOBJECTDATAFORMAT.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ObjectDataFormat {
    pub guid: *const Guid,
    pub offset: u32,
    pub kind: u32,
    pub flags: u32,
}

/// DIDATAFORMAT.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DataFormat {
    pub size: u32,
    pub object_size: u32,
    pub flags: u32,
    pub data_size: u32,
    pub count: u32,
    pub objects: *const ObjectDataFormat,
}

/// DIDEVICEOBJECTDATA; DirectX 3's has no `app_data`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ObjectData {
    pub offset: u32,
    pub data: u32,
    pub time: u32,
    pub sequence: u32,
    pub app_data: usize,
}

// ----------------------------------------------- DIJOYSTATE's format ----

// SAFETY: the pointers are to constants.
unsafe impl Sync for DataFormat {}
// SAFETY: as above.
unsafe impl Sync for ObjectDataFormat {}

const JOYSTICK_OBJECTS: usize = 8 + 4 + 32;

/// c_dfDIJoystick: eight axes, four POVs and 32 buttons, all optional.
pub static JOYSTICK_FORMAT: DataFormat = DataFormat {
    size: size_of::<DataFormat>() as u32,
    object_size: size_of::<ObjectDataFormat>() as u32,
    flags: 1, // DIDF_ABSAXIS
    data_size: 80,
    count: JOYSTICK_OBJECTS as u32,
    objects: (&raw const JOYSTICK_PLACES).cast(),
};

static JOYSTICK_PLACES: [ObjectDataFormat; JOYSTICK_OBJECTS] = {
    use opos_dinput::object as o;
    const AXES: [&Guid; 8] = [&o::GUID_X, &o::GUID_Y, &o::GUID_Z, &o::GUID_RX, &o::GUID_RY, &o::GUID_RZ, &o::GUID_SLIDER, &o::GUID_SLIDER];
    const ANY: u32 = o::OPTIONAL | o::INSTANCE;
    let mut all = [ObjectDataFormat { guid: core::ptr::null(), offset: 0, kind: ANY | o::BUTTON, flags: 0 }; JOYSTICK_OBJECTS];
    let mut i = 0;
    while i < JOYSTICK_OBJECTS {
        all[i].offset = if i < 12 { i as u32 * 4 } else { 48 + (i as u32 - 12) };
        if i < 8 {
            all[i].guid = AXES[i];
            all[i].kind = ANY | o::AXIS;
            all[i].flags = o::DOI_ASPECTPOSITION;
        } else if i < 12 {
            all[i].guid = &o::GUID_POV;
            all[i].kind = ANY | o::POV;
        }
        i += 1;
    }
    all
};
