//! IDirectInput8, in its A and W forms: which devices there are.

use crate::abi::*;
use crate::face::{self, instance_of};
use crate::source::Instance;
use crate::{Alive, check_version, pads, sys, worker};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use opos_com::{Face, Guid, Head, Kind, UNKNOWN, Unknown};

type This = *mut c_void;
type DeviceCallback = unsafe extern "system" fn(*const c_void, usize) -> i32;

/// IDirectInput8's methods after IUnknown's.
#[repr(C)]
struct Table {
    unknown: Unknown,
    create_device: unsafe extern "system" fn(This, *const Guid, *mut This, This) -> i32,
    enum_devices: unsafe extern "system" fn(This, u32, Option<DeviceCallback>, usize, u32) -> i32,
    device_status: unsafe extern "system" fn(This, *const Guid) -> i32,
    control_panel: unsafe extern "system" fn(This, usize, u32) -> i32,
    initialize: unsafe extern "system" fn(This, usize, u32) -> i32,
    find_device: unsafe extern "system" fn(This, *const Guid, usize, *mut Guid) -> i32,
    by_semantics: unsafe extern "system" fn(This, usize, *const u32, usize, usize, u32) -> i32,
    configure: unsafe extern "system" fn(This, usize, *const u32, u32, usize) -> i32,
}

impl Table {
    const fn new<C: Text>() -> Table {
        Table {
            unknown: UNKNOWN,
            create_device: create_device::<C>,
            enum_devices: enum_devices::<C>,
            device_status,
            control_panel,
            initialize,
            find_device,
            by_semantics,
            configure,
        }
    }
}

static WIDE: Table = Table::new::<u16>();
static ANSI: Table = Table::new::<u8>();

#[repr(C)]
struct Direct {
    head: Head,
    wide: Face<Table>,
    ansi: Face<Table>,
    ready: AtomicBool,
    _alive: Alive,
}

static KIND: Kind = Kind { faces: &[(IID_DIRECTINPUT8W, offset_of!(Direct, wide)), (IID_DIRECTINPUT8A, offset_of!(Direct, ansi))], destroy };

unsafe fn destroy(head: *mut Head) {
    // SAFETY: made by `create`, and nobody refers to it any more.
    drop(unsafe { Box::from_raw(head.cast::<Direct>()) });
}

/// A new object; `ready`: DirectInput8Create has initialized it.
pub fn create(ready: bool, iid: &Guid, out: *mut This) -> i32 {
    let direct = Box::into_raw(Box::new(Direct {
        head: Head { refs: AtomicU32::new(1), kind: &KIND },
        wide: Face { table: &WIDE, object: null_mut() },
        ansi: Face { table: &ANSI, object: null_mut() },
        ready: AtomicBool::new(ready),
        _alive: Alive::new(),
    }));
    // SAFETY: the object just made; `query` takes the program's reference
    // and `release` gives back the first.
    unsafe {
        (*direct).wide.object = direct.cast();
        (*direct).ansi.object = direct.cast();
        let face: This = (&raw mut (*direct).wide).cast();
        let result = opos_com::query(face, iid, out);
        opos_com::release(face);
        result
    }
}

/// # Safety
/// `this` is a face of a living [`Direct`].
unsafe fn direct<'a>(this: This) -> &'a Direct {
    // SAFETY: the caller's contract.
    unsafe { &*(*this.cast::<Face<Table>>()).object.cast::<Direct>() }
}

/// Whether the object may be used yet.
///
/// # Safety
/// As [`direct`].
unsafe fn ready(this: This) -> bool {
    // SAFETY: the caller's contract.
    unsafe { direct(this) }.ready.load(Ordering::Acquire)
}

unsafe extern "system" fn initialize(this: This, module: usize, version: u32) -> i32 {
    let checked = check_version(module, version);
    if checked == S_OK {
        // SAFETY: COM's contract.
        unsafe { direct(this) }.ready.store(true, Ordering::Release);
    }
    checked
}

/// (Windows does not look at the outer object.)
unsafe extern "system" fn create_device<C: Text>(this: This, guid: *const Guid, out: *mut This, _outer: This) -> i32 {
    if out.is_null() || guid.is_null() {
        return E_POINTER;
    }
    // SAFETY: the program's pointers.
    unsafe {
        *out = null_mut();
        if !ready(this) {
            return DIERR_NOTINITIALIZED;
        }
        match face::open(&*guid) {
            Some(source) => face::create(Some(source), &C::DEVICE, out),
            None => DIERR_DEVICENOTREG,
        }
    }
}

const ATTACHEDONLY: u32 = 0x1;
const FORCEFEEDBACK: u32 = 0x100;
const INCLUDEALIASES: u32 = 0x1_0000;
const INCLUDEPHANTOMS: u32 = 0x2_0000;
const INCLUDEHIDDEN: u32 = 0x4_0000;

/// Whether a device is of the class EnumDevices was asked for: one of
/// DI8DEVCLASS_*, one of DI8DEVTYPE_* or DIDEVTYPE_HID. None: there is no
/// such class.
fn in_class(class: u32, dev_type: u32) -> Option<bool> {
    const HID: u32 = 0x1_0000;
    let kind = dev_type & 0xFF;
    Some(match class {
        DEVCLASS_ALL => true,
        DEVCLASS_DEVICE => matches!(kind, 0x11 | 0x19..=0x1C),
        DEVCLASS_POINTER => matches!(kind, 0x12 | 0x1A),
        DEVCLASS_KEYBOARD => kind == 0x13,
        DEVCLASS_GAMECTRL => matches!(kind, 0x14..=0x18),
        0x11..=0x1C => kind == class,
        HID => dev_type & HID != 0,
        _ => return None,
    })
}

unsafe extern "system" fn enum_devices<C: Text>(this: This, class: u32, callback: Option<DeviceCallback>, context: usize, flags: u32) -> i32 {
    const KNOWN: u32 = ATTACHEDONLY | FORCEFEEDBACK | INCLUDEALIASES | INCLUDEPHANTOMS | INCLUDEHIDDEN;
    let Some(callback) = callback.filter(|_| flags & !KNOWN == 0 && in_class(class, 0).is_some()) else { return DIERR_INVALIDPARAM };
    // SAFETY: COM's contract.
    if !unsafe { ready(this) } {
        return DIERR_NOTINITIALIZED;
    }
    let system = worker::names().filter(|&(_, alias)| flags & FORCEFEEDBACK == 0 && (!alias || flags & INCLUDEALIASES != 0)).map(|(i, _)| i);
    let pads = pads::enumerate().into_iter().filter(|p| flags & FORCEFEEDBACK == 0 || p.caps().flags & DIDC_FORCEFEEDBACK != 0).map(|p| p.instance().clone());
    let found: Vec<Instance> = system.chain(pads).filter(|i| in_class(class, i.dev_type) == Some(true)).collect();
    for i in &found {
        let instance = instance_of::<C>(i);
        // SAFETY: the program's callback.
        if unsafe { callback((&raw const instance).cast(), context) } == 0 {
            break;
        }
    }
    S_OK
}

unsafe extern "system" fn device_status(this: This, guid: *const Guid) -> i32 {
    if guid.is_null() {
        return E_POINTER;
    }
    // SAFETY: COM's contract and the program's GUID.
    let (ready, guid) = unsafe { (ready(this), &*guid) };
    if !ready {
        return DIERR_NOTINITIALIZED;
    }
    match worker::names().find(|(i, _)| i.instance == *guid) {
        // An alias is never attached itself.
        Some((_, true)) => DI_NOTATTACHED,
        Some(_) => S_OK,
        None => face::open(guid).map_or(DIERR_DEVICENOTREG, |_| S_OK),
    }
}

/// FindDevice asks for what a name of the device manager stands for.
unsafe extern "system" fn find_device(_this: This, class: *const Guid, name: usize, out: *mut Guid) -> i32 {
    if class.is_null() || out.is_null() {
        E_POINTER
    } else if name == 0 {
        DIERR_INVALIDPARAM
    } else {
        DIERR_DEVICENOTREG
    }
}

/// RunControlPanel, here and for a device: there is no such page in OpOS.
pub fn panel(window: usize, flags: u32) -> i32 {
    if flags != 0 {
        DIERR_INVALIDPARAM
    // SAFETY: a plain call with any value.
    } else if window != 0 && unsafe { sys::IsWindow(window) } == 0 {
        E_HANDLE
    } else {
        E_NOTIMPL
    }
}

unsafe extern "system" fn control_panel(this: This, window: usize, flags: u32) -> i32 {
    // SAFETY: COM's contract.
    if flags == 0 && !unsafe { ready(this) } { DIERR_NOTINITIALIZED } else { panel(window, flags) }
}

/// Action mapping is not built: no device suits any semantics.
unsafe extern "system" fn by_semantics(this: This, _user: usize, format: *const u32, callback: usize, _context: usize, flags: u32) -> i32 {
    /// DIACTIONFORMATA and W on x64.
    const SIZES: [u32; 2] = [344, 600];
    /// DIEDBSFL_*.
    const KNOWN: u32 = 0x1111F;
    // SAFETY: the program's structure begins with its size.
    if format.is_null() || callback == 0 || flags & !KNOWN != 0 || !SIZES.contains(unsafe { &*format }) {
        return DIERR_INVALIDPARAM;
    }
    // SAFETY: COM's contract.
    if unsafe { ready(this) } { S_OK } else { DIERR_NOTINITIALIZED }
}

unsafe extern "system" fn configure(_this: This, _callback: usize, parameters: *const u32, _flags: u32, _context: usize) -> i32 {
    if parameters.is_null() {
        return E_POINTER;
    }
    // SAFETY: the program's structure begins with its size.
    if unsafe { *parameters } == 0 { DIERR_INVALIDPARAM } else { E_NOTIMPL }
}
