//! GetProperty and SetProperty. Which property a device, an axis or a key
//! has, and which error the others give, follows Windows 11
//! (`win/tests/c/diprops.c`); what controllers have beyond the mouse and
//! keyboard follows dinput.h's documentation.

use crate::abi::*;
use crate::device::Shared;
use alloc::string::String;
use alloc::sync::Arc;
use opos_com::{Guid, guid};
use opos_dinput::keyboard;
use opos_dinput::mouse::NOTCH;
use opos_dinput::object::{GUID_KEY, GUID_Z, Object};

const HEADER: u32 = size_of::<PropHeader>() as u32;
/// Dead zone, saturation and gain are parts of this.
const WHOLE: u32 = 10_000;
/// GUID_DEVCLASS_HIDCLASS, what DIPROP_GUIDANDPATH says of a controller.
const HID_CLASS: Guid = guid("745A17A0-74D3-11D0-B6FE-00A0C90F57DA");

/// The size of a property's structure; None: any, as the property is not
/// known (or never has a value here).
fn size(property: usize) -> Option<u32> {
    match property {
        prop::RANGE | prop::PHYSICALRANGE | prop::LOGICALRANGE | prop::APPDATA => Some(HEADER + 8),
        prop::KEYNAME | prop::INSTANCENAME | prop::PRODUCTNAME | prop::USERNAME => Some(HEADER + 2 * MAX_PATH as u32),
        prop::GUIDANDPATH => Some(HEADER + 16 + 2 * MAX_PATH as u32),
        prop::BUFFERSIZE | prop::AXISMODE | prop::GRANULARITY | prop::DEADZONE..=prop::CALIBRATIONMODE => Some(HEADER + 4),
        prop::JOYSTICKID | prop::SCANCODE | prop::VIDPID => Some(HEADER + 4),
        _ => None,
    }
}

/// What a property is asked of.
enum Of {
    Device,
    Object(usize),
}

/// Checks a header: what it is about.
///
/// # Safety
/// `header` is null or a DIPROPHEADER of the program's.
unsafe fn check(device: &Shared, property: usize, header: *const PropHeader) -> Result<Of, i32> {
    if header.is_null() {
        return Err(DIERR_INVALIDPARAM);
    }
    // SAFETY: the caller's contract.
    let h = unsafe { header.read() };
    if h.header_size != HEADER {
        return Err(DIERR_INVALIDPARAM);
    }
    let of = match h.how {
        DIPH_DEVICE if h.object == 0 => Ok(Of::Device),
        DIPH_BYOFFSET | DIPH_BYID => device.find_object(h.how, h.object).map(Of::Object).ok_or(DIERR_NOTFOUND),
        DIPH_BYUSAGE => match device.objects().iter().position(|o| u32::from(o.usage_page) << 16 | u32::from(o.usage) == h.object) {
            _ if device.source.system().is_some() => Err(E_NOTIMPL),
            found => found.map(Of::Object).ok_or(DIERR_NOTFOUND),
        },
        _ => Err(DIERR_INVALIDPARAM),
    }?;
    if size(property).is_some_and(|s| s != h.size) { Err(DIERR_INVALIDPARAM) } else { Ok(of) }
}

/// A property's value, which follows its header.
enum Value {
    Number(u32),
    Range((i32, i32)),
    Pointer(usize),
    Text(String),
    Path(String),
}

impl Value {
    /// # Safety
    /// `header` begins the structure of the property's size.
    unsafe fn write(&self, header: *mut PropHeader) {
        // SAFETY: the caller's contract: `size` gives each its room.
        unsafe {
            let to = header.add(1);
            match self {
                Value::Number(n) => to.cast::<u32>().write(*n),
                Value::Range((low, high)) => to.cast::<[i32; 2]>().write([*low, *high]),
                Value::Pointer(p) => to.cast::<usize>().write_unaligned(*p),
                Value::Text(text) => to.cast::<[u16; 260]>().write(u16::write(text)),
                Value::Path(path) => {
                    to.cast::<Guid>().write(HID_CLASS);
                    to.add(1).cast::<[u16; 260]>().write(u16::write(path));
                }
            }
        }
    }
}

/// # Safety
/// `header` is null or a property's structure, as its sizes say.
pub unsafe fn get(device: &Arc<Shared>, property: usize, header: *mut PropHeader) -> i32 {
    // SAFETY: the caller's contract.
    let value = unsafe { check(device, property, header) }.and_then(|of| match of {
        Of::Device => of_device(device, property),
        Of::Object(i) => of_object(device, property, i),
    });
    match value {
        Ok(value) => {
            // SAFETY: `check` has compared the structure's size.
            unsafe { value.write(header) };
            // A device belongs to no user.
            if property == prop::USERNAME { S_FALSE } else { S_OK }
        }
        Err(e) => e,
    }
}

fn of_device(device: &Shared, property: usize) -> Result<Value, i32> {
    let state = device.state();
    Ok(match property {
        prop::BUFFERSIZE => Value::Number(state.buffer.size()),
        prop::AXISMODE => Value::Number(u32::from(state.relative)),
        prop::FFGAIN => Value::Number(state.gain),
        prop::USERNAME => Value::Text(String::new()),
        prop::KEYNAME | prop::SCANCODE => return Err(DIERR_INVALIDPARAM),
        _ => {
            let hid = device.source.hid().ok_or(E_NOTIMPL)?;
            match property {
                prop::GUIDANDPATH => Value::Path(hid.path),
                prop::INSTANCENAME => Value::Text(device.source.instance().instance_name.clone()),
                prop::PRODUCTNAME => Value::Text(device.source.instance().product_name.clone()),
                prop::JOYSTICKID => Value::Number(hid.number),
                prop::VIDPID => Value::Number(u32::from(hid.product) << 16 | u32::from(hid.vendor)),
                prop::AUTOCENTER if device.motors().is_some() => Value::Number(u32::from(state.autocenter)),
                _ => return Err(E_NOTIMPL),
            }
        }
    })
}

fn of_object(device: &Shared, property: usize, i: usize) -> Result<Value, i32> {
    let state = device.state();
    let object: &Object = &device.objects()[i];
    let system = device.source.system().is_some();
    let axis = &state.axes[i];
    Ok(match property {
        prop::APPDATA if state.has_format() => Value::Pointer(state.app_data[i]),
        prop::APPDATA => return Err(DIERR_NOTINITIALIZED),
        prop::KEYNAME if object.guid == GUID_KEY && object.name.is_empty() => return Err(DIERR_NOTFOUND),
        prop::KEYNAME if object.guid == GUID_KEY => Value::Text(object.name.clone()),
        prop::SCANCODE if object.guid == GUID_KEY => Value::Number(keyboard::scan_code(object.offset)),
        prop::GRANULARITY if object.is_axis() => Value::Number(if system && object.guid == GUID_Z { NOTCH as u32 } else { 1 }),
        prop::RANGE if object.is_axis() => Value::Range(if system { object.logical } else { axis.range }),
        _ if system || !object.is_axis() => return Err(E_NOTIMPL),
        prop::DEADZONE => Value::Number(axis.deadzone),
        prop::SATURATION => Value::Number(axis.saturation),
        prop::CALIBRATIONMODE => Value::Number(u32::from(axis.raw)),
        prop::LOGICALRANGE => Value::Range(object.logical),
        prop::PHYSICALRANGE => Value::Range(object.physical),
        _ => return Err(E_NOTIMPL),
    })
}

/// # Safety
/// `header` is null or a property's structure, as its sizes say.
pub unsafe fn set(device: &Arc<Shared>, property: usize, header: *const PropHeader) -> i32 {
    // SAFETY: the caller's contract.
    let of = match unsafe { check(device, property, header) } {
        Ok(of) => of,
        Err(e) => return e,
    };
    let known = matches!(property, prop::BUFFERSIZE..=prop::PORTDISPLAYNAME | prop::PHYSICALRANGE..=prop::TYPENAME) && property != prop::CALIBRATION;
    let on_device = matches!(of, Of::Device);
    let state = device.state();
    match property {
        prop::GRANULARITY | prop::FFLOAD | prop::GUIDANDPATH | prop::PORTDISPLAYNAME | prop::VIDPID | prop::USERNAME => return DIERR_READONLY,
        prop::KEYNAME | prop::SCANCODE if on_device => return DIERR_INVALIDPARAM,
        _ if !known => return E_NOTIMPL,
        // The gain alone changes while a device is in use.
        _ if state.acquired() && property != prop::FFGAIN => return DIERR_ACQUIRED,
        _ => {}
    }
    drop(state);
    // SAFETY: `check` has compared the structure's size; a number is the
    // first member of every value.
    let (number, range, pointer) = unsafe {
        let value = header.add(1);
        let wide = size(property) == Some(HEADER + 8);
        (value.cast::<u32>().read(), if wide { value.cast::<[i32; 2]>().read() } else { [0; 2] }, if wide { value.cast::<usize>().read_unaligned() } else { 0 })
    };
    match of {
        Of::Device => set_device(device, property, number, range),
        Of::Object(i) if property == prop::APPDATA => {
            device.state().app_data[i] = pointer;
            S_OK
        }
        Of::Object(i) if device.source.system().is_none() && device.objects()[i].is_axis() => set_axis(device, property, i, number, range),
        Of::Object(_) => E_NOTIMPL,
    }
}

fn set_device(device: &Arc<Shared>, property: usize, number: u32, range: [i32; 2]) -> i32 {
    let system = device.source.system().is_some();
    match property {
        prop::BUFFERSIZE => device.state().buffer.set_size(number),
        prop::AXISMODE if number > 1 => return DIERR_INVALIDPARAM,
        prop::AXISMODE => {
            device.state().relative = number != 0;
            // (Kept for a device without axes, too.)
            if !device.objects().iter().any(Object::is_axis) {
                return DI_NOEFFECT;
            }
        }
        prop::FFGAIN => device.state().gain = number,
        prop::AUTOCENTER if number > 1 => return DIERR_INVALIDPARAM,
        // The motors have no springs: the wish is remembered.
        prop::AUTOCENTER if device.motors().is_some() => device.state().autocenter = number != 0,
        // Accepted for the mouse and keyboard, where they do nothing.
        prop::DEADZONE | prop::SATURATION | prop::CALIBRATIONMODE if system => {}
        prop::DEADZONE | prop::SATURATION | prop::CALIBRATIONMODE | prop::RANGE if !system => {
            let axes = (0..device.objects().len()).filter(|&i| device.objects()[i].is_axis());
            return axes.map(|i| set_axis(device, property, i, number, range)).find(|&s| s != S_OK).unwrap_or(S_OK);
        }
        _ => return E_NOTIMPL,
    }
    S_OK
}

/// A controller's axis.
fn set_axis(device: &Shared, property: usize, i: usize, number: u32, [low, high]: [i32; 2]) -> i32 {
    let mut state = device.state();
    let axis = &mut state.axes[i];
    match property {
        prop::RANGE if low > high => return DIERR_INVALIDPARAM,
        prop::RANGE => axis.range = (low, high),
        prop::DEADZONE | prop::SATURATION if number > WHOLE => return DIERR_INVALIDPARAM,
        prop::DEADZONE => axis.deadzone = number,
        prop::SATURATION => axis.saturation = number,
        prop::CALIBRATIONMODE if number > 1 => return DIERR_INVALIDPARAM,
        prop::CALIBRATIONMODE => axis.raw = number != 0,
        _ => return E_NOTIMPL,
    }
    S_OK
}
