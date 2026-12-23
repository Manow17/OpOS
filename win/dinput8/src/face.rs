//! IDirectInputDevice8, in its A and W forms: one object with two faces,
//! whose methods check their arguments (in Windows's order) and leave the
//! rest to `device.rs`, `property.rs` and `effect.rs`.

use crate::abi::*;
use crate::device::Shared;
use crate::source::{Instance, Source};
use crate::sync::Lock;
use crate::{Alive, check_version, effect, pads, property, worker};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use core::sync::atomic::AtomicU32;
use opos_com::{Face, Guid, Head, Kind, UNKNOWN, Unknown};
use opos_dinput::format::Wanted;
use opos_dinput::object::{self, Object};

type This = *mut c_void;
/// The size of DIDEVICEOBJECTDATA, and the size a DirectX 3 program of 32
/// bits would give, which x64 refuses.
const OBJECT_DATA: u32 = size_of::<ObjectData>() as u32;

/// IDirectInputDevice8's methods after IUnknown's.
#[repr(C)]
pub struct Table {
    unknown: Unknown,
    capabilities: unsafe extern "system" fn(This, *mut DevCaps) -> i32,
    enum_objects: unsafe extern "system" fn(This, Option<ObjectCallback>, usize, u32) -> i32,
    get_property: unsafe extern "system" fn(This, usize, *mut PropHeader) -> i32,
    set_property: unsafe extern "system" fn(This, usize, *const PropHeader) -> i32,
    acquire: unsafe extern "system" fn(This) -> i32,
    unacquire: unsafe extern "system" fn(This) -> i32,
    state: unsafe extern "system" fn(This, u32, *mut u8) -> i32,
    data: unsafe extern "system" fn(This, u32, *mut ObjectData, *mut u32, u32) -> i32,
    set_format: unsafe extern "system" fn(This, *const DataFormat) -> i32,
    set_event: unsafe extern "system" fn(This, usize) -> i32,
    set_level: unsafe extern "system" fn(This, usize, u32) -> i32,
    object_info: unsafe extern "system" fn(This, *mut c_void, u32, u32) -> i32,
    device_info: unsafe extern "system" fn(This, *mut c_void) -> i32,
    control_panel: unsafe extern "system" fn(This, usize, u32) -> i32,
    initialize: unsafe extern "system" fn(This, usize, u32, *const Guid) -> i32,
    create_effect: unsafe extern "system" fn(This, *const Guid, *const effect::Parameters, *mut This, This) -> i32,
    enum_effects: unsafe extern "system" fn(This, Option<effect::InfoCallback>, usize, u32) -> i32,
    effect_info: unsafe extern "system" fn(This, *mut c_void, *const Guid) -> i32,
    force_state: unsafe extern "system" fn(This, *mut u32) -> i32,
    force_command: unsafe extern "system" fn(This, u32) -> i32,
    enum_created: unsafe extern "system" fn(This, Option<effect::CreatedCallback>, usize, u32) -> i32,
    escape: unsafe extern "system" fn(This, *mut u32) -> i32,
    poll: unsafe extern "system" fn(This) -> i32,
    send_data: unsafe extern "system" fn(This, u32, *const ObjectData, *mut u32, u32) -> i32,
    effects_in_file: unsafe extern "system" fn(This, usize, usize, usize, u32) -> i32,
    write_effects: unsafe extern "system" fn(This, usize, u32, usize, u32) -> i32,
    build_action_map: unsafe extern "system" fn(This, usize, usize, u32) -> i32,
    set_action_map: unsafe extern "system" fn(This, usize, usize, u32) -> i32,
    image_info: unsafe extern "system" fn(This, *mut u32) -> i32,
}

type ObjectCallback = unsafe extern "system" fn(*const c_void, usize) -> i32;

impl Table {
    const fn new<C: Text>() -> Table {
        Table {
            unknown: UNKNOWN,
            capabilities,
            enum_objects: enum_objects::<C>,
            get_property,
            set_property,
            acquire,
            unacquire,
            state,
            data,
            set_format,
            set_event,
            set_level,
            object_info: object_info::<C>,
            device_info: device_info::<C>,
            control_panel,
            initialize,
            create_effect,
            enum_effects: enum_effects::<C>,
            effect_info: effect_info::<C>,
            force_state,
            force_command,
            enum_created,
            escape,
            poll,
            send_data,
            effects_in_file,
            write_effects,
            build_action_map,
            set_action_map,
            image_info,
        }
    }
}

static WIDE: Table = Table::new::<u16>();
static ANSI: Table = Table::new::<u8>();

#[repr(C)]
struct Device {
    head: Head,
    wide: Face<Table>,
    ansi: Face<Table>,
    /// None until it is initialized.
    shared: Lock<Option<Arc<Shared>>>,
    _alive: Alive,
}

static KIND: Kind = Kind { faces: &[(IID_DEVICE8W, offset_of!(Device, wide)), (IID_DEVICE8A, offset_of!(Device, ansi))], destroy };

unsafe fn destroy(head: *mut Head) {
    // SAFETY: made by `create`, and nobody refers to it any more.
    let device = unsafe { Box::from_raw(head.cast::<Device>()) };
    if let Some(shared) = device.shared.lock().take() {
        shared.unacquire();
    }
}

/// A new device, the program's when `out` has the interface `iid`.
pub fn create(source: Option<Arc<dyn Source>>, iid: &Guid, out: *mut This) -> i32 {
    let device = Box::into_raw(Box::new(Device {
        head: Head { refs: AtomicU32::new(1), kind: &KIND },
        wide: Face { table: &WIDE, object: null_mut() },
        ansi: Face { table: &ANSI, object: null_mut() },
        shared: Lock::new(source.map(Shared::new)),
        _alive: Alive::new(),
    }));
    // SAFETY: the object just made; `query` takes the program's reference
    // and `release` gives back the first.
    unsafe {
        (*device).wide.object = device.cast();
        (*device).ansi.object = device.cast();
        let face: This = (&raw mut (*device).wide).cast();
        let result = opos_com::query(face, iid, out);
        opos_com::release(face);
        result
    }
}

/// The keyboard, the mouse or a controller with this GUID.
pub fn open(guid: &Guid) -> Option<Arc<dyn Source>> {
    worker::open(guid).or_else(|| pads::enumerate().into_iter().find(|p| [p.instance().instance, p.instance().product].contains(guid)))
}

/// The device behind an interface pointer, or the error of one that is not
/// initialized.
///
/// # Safety
/// `this` is a face of a living [`Device`].
unsafe fn shared(this: This) -> Result<Arc<Shared>, i32> {
    // SAFETY: the caller's contract.
    let device = unsafe { &*(*this.cast::<Face<Table>>()).object.cast::<Device>() };
    device.shared.lock().clone().ok_or(DIERR_NOTINITIALIZED)
}

macro_rules! shared {
    ($this:expr) => {
        // SAFETY: COM's contract: the program calls a living object.
        match unsafe { shared($this) } {
            Ok(shared) => shared,
            Err(e) => return e,
        }
    };
    // Another answer from a device that is not initialized.
    ($this:expr, $error:expr) => {
        // SAFETY: as above.
        match unsafe { shared($this) } {
            Ok(shared) => shared,
            Err(_) => return $error,
        }
    };
}

// ----------------------------------------------------- what it is ----

unsafe extern "system" fn capabilities(this: This, out: *mut DevCaps) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    let device = shared!(this);
    // SAFETY: the program's DIDEVCAPS, as large as it says.
    unsafe {
        let size = (*out).size;
        if size != DEVCAPS_DX3 && size as usize != size_of::<DevCaps>() {
            return DIERR_INVALIDPARAM;
        }
        let of = |kind: u32| device.objects().iter().filter(|o| o.kind & kind != 0).count() as u32;
        let caps = device.source.caps();
        let attached = if device.source.attached() { DIDC_ATTACHED } else { 0 };
        let whole = DevCaps {
            size,
            flags: caps.flags | attached,
            dev_type: device.source.instance().dev_type,
            axes: of(object::AXIS),
            buttons: of(object::BUTTON),
            povs: of(object::POV),
            ff_sample_period: caps.ff_sample_period,
            ff_min_time: caps.ff_min_time,
            firmware: caps.firmware,
            hardware: caps.hardware,
            ff_driver: caps.ff_driver,
        };
        core::ptr::copy_nonoverlapping((&raw const whole).cast::<u8>(), out.cast(), size as usize);
    }
    S_OK
}

/// Writes `value` as the program's structure of `size` bytes, if that is
/// the structure's size or an older version's, whose members come first.
///
/// # Safety
/// `out` is a structure of the size its first member says.
pub unsafe fn answer<T>(value: &T, older: usize, out: *mut c_void) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let size = out.cast::<u32>().read() as usize;
        if size != older && size != size_of::<T>() {
            return DIERR_INVALIDPARAM;
        }
        // All but the size, which is the program's.
        core::ptr::copy_nonoverlapping((value as *const T).cast::<u8>().add(4), out.cast::<u8>().add(4), size - 4);
    }
    S_OK
}

pub fn instance_of<C: Text>(i: &Instance) -> DeviceInstance<C> {
    DeviceInstance {
        size: size_of::<DeviceInstance<C>>() as u32,
        instance: i.instance,
        product: i.product,
        dev_type: i.dev_type,
        instance_name: C::write(&i.instance_name),
        product_name: C::write(&i.product_name),
        ff_driver: i.ff_driver,
        usage_page: i.usage_page,
        usage: i.usage,
    }
}

unsafe extern "system" fn device_info<C: Text>(this: This, out: *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    let device = shared!(this);
    let older = offset_of!(DeviceInstance<C>, ff_driver);
    // SAFETY: the program's DIDEVICEINSTANCE.
    unsafe { answer(&instance_of::<C>(device.source.instance()), older, out) }
}

fn object_of<C: Text>(o: &Object) -> ObjectInstance<C> {
    ObjectInstance {
        size: size_of::<ObjectInstance<C>>() as u32,
        guid: o.guid,
        offset: o.offset,
        kind: o.kind,
        flags: o.flags,
        name: C::write(&o.name),
        max_force: o.max_force,
        force_resolution: o.force_resolution,
        collection: o.collection,
        designator: 0,
        usage_page: o.usage_page,
        usage: o.usage,
        dimension: o.dimension,
        exponent: o.exponent,
        report_id: o.report_id,
    }
}

unsafe extern "system" fn object_info<C: Text>(this: This, out: *mut c_void, object: u32, how: u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    let device = shared!(this);
    let older = offset_of!(ObjectInstance<C>, max_force);
    // SAFETY: the program's DIDEVICEOBJECTINSTANCE begins with its size.
    let size = unsafe { out.cast::<u32>().read() } as usize;
    if size != older && size != size_of::<ObjectInstance<C>>() {
        return DIERR_INVALIDPARAM;
    }
    let found = match how {
        DIPH_BYOFFSET | DIPH_BYID => device.find_object(how, object),
        DIPH_BYUSAGE if device.source.system().is_some() => return E_NOTIMPL,
        DIPH_BYUSAGE => device.objects().iter().position(|o| u32::from(o.usage_page) << 16 | u32::from(o.usage) == object),
        _ => return DIERR_INVALIDPARAM,
    };
    // A key without a name is there for data formats only.
    match found.map(|i| &device.objects()[i]).filter(|o| !o.name.is_empty()) {
        // SAFETY: as above.
        Some(o) => unsafe { answer(&object_of::<C>(o), older, out) },
        None => DIERR_NOTFOUND,
    }
}

unsafe extern "system" fn enum_objects<C: Text>(this: This, callback: Option<ObjectCallback>, context: usize, flags: u32) -> i32 {
    /// The bits of DIDFT_* that exist.
    const KNOWN: u32 = 0x1FFF_FFDF;
    let device = shared!(this);
    let Some(callback) = callback.filter(|_| flags & !KNOWN == 0) else { return DIERR_INVALIDPARAM };
    let (kinds, collection) = (flags & 0xFF, flags & object::INSTANCE);
    // These two alone, which no object has, ask for all.
    let any = flags & !(object::VENDORDEFINED | object::ALIAS) == 0;
    let attributes = flags & (object::FFACTUATOR | object::FFEFFECTTRIGGER | object::OUTPUT);
    let wanted = |o: &&Object| {
        // DIDFT_ENUMCOLLECTION; the first collection's objects say 0, as
        // those do that are in none.
        let within = collection == 0 || collection == object::INSTANCE && o.collection == 0 || collection >> 8 == u32::from(o.collection) && o.collection != 0;
        !o.name.is_empty() && (any || (kinds & o.kind != 0 || kinds == 0 && attributes != 0) && within && attributes & !o.kind == 0)
    };
    for o in device.objects().iter().filter(wanted) {
        let object = object_of::<C>(o);
        // SAFETY: the program's callback; it may release the device, which
        // `device` keeps alive.
        if unsafe { callback((&raw const object).cast(), context) } == 0 {
            break;
        }
    }
    S_OK
}

// ----------------------------------------------------- setting up ----

unsafe extern "system" fn initialize(this: This, module: usize, version: u32, guid: *const Guid) -> i32 {
    let checked = check_version(module, version);
    if checked != S_OK {
        return checked;
    }
    if guid.is_null() {
        return E_POINTER;
    }
    // SAFETY: the program's GUID.
    let Some(source) = open(unsafe { &*guid }) else { return DIERR_DEVICENOTREG };
    // SAFETY: COM's contract. A device may be made another.
    let device = unsafe { &*(*this.cast::<Face<Table>>()).object.cast::<Device>() };
    let before = device.shared.lock().replace(Shared::new(source));
    if let Some(before) = before {
        before.unacquire();
    }
    S_OK
}

unsafe extern "system" fn get_property(this: This, property: usize, header: *mut PropHeader) -> i32 {
    let device = shared!(this);
    // SAFETY: the program's structure.
    unsafe { property::get(&device, property, header) }
}

unsafe extern "system" fn set_property(this: This, property: usize, header: *const PropHeader) -> i32 {
    let device = shared!(this);
    // SAFETY: the program's structure.
    unsafe { property::set(&device, property, header) }
}

unsafe extern "system" fn set_format(this: This, format: *const DataFormat) -> i32 {
    if format.is_null() {
        return E_POINTER;
    }
    let device = shared!(this);
    if device.state().acquired() {
        return DIERR_ACQUIRED;
    }
    // SAFETY: the program's DIDATAFORMAT with its array.
    let (f, objects) = unsafe {
        let size = (*format).size;
        if size as usize != size_of::<DataFormat>() || (*format).object_size as usize != size_of::<ObjectDataFormat>() {
            return DIERR_INVALIDPARAM;
        }
        let f = *format;
        if f.objects.is_null() && f.count > 0 {
            return E_POINTER;
        }
        (f, if f.count == 0 { &[] } else { core::slice::from_raw_parts(f.objects, f.count as usize) })
    };
    // SAFETY: a GUID of the program's or none.
    let wanted: Vec<Wanted> = objects.iter().map(|o| Wanted { guid: unsafe { o.guid.as_ref() }.copied(), offset: o.offset, kind: o.kind, flags: o.flags }).collect();
    device.set_format(f.flags, f.data_size, &wanted)
}

unsafe extern "system" fn set_event(this: This, event: usize) -> i32 {
    shared!(this).set_event(event)
}

unsafe extern "system" fn set_level(this: This, window: usize, level: u32) -> i32 {
    shared!(this).set_level(window, level)
}

// -------------------------------------------------------- reading ----

unsafe extern "system" fn acquire(this: This) -> i32 {
    shared!(this, DIERR_INVALIDPARAM).acquire()
}

unsafe extern "system" fn unacquire(this: This) -> i32 {
    shared!(this, DI_NOEFFECT).unacquire()
}

unsafe extern "system" fn poll(this: This) -> i32 {
    shared!(this, DIERR_NOTACQUIRED).poll()
}

unsafe extern "system" fn state(this: This, size: u32, out: *mut u8) -> i32 {
    let device = shared!(this, DIERR_NOTACQUIRED);
    // SAFETY: the program's buffer of `size` bytes.
    unsafe { device.read(size, out) }
}

unsafe extern "system" fn data(this: This, size: u32, out: *mut ObjectData, count: *mut u32, flags: u32) -> i32 {
    /// Windows takes the bit beside DIGDD_PEEK, too, and does nothing
    /// with it.
    const KNOWN: u32 = 3;
    let device = shared!(this, DIERR_NOTBUFFERED);
    if size != OBJECT_DATA || flags & !KNOWN != 0 {
        return DIERR_INVALIDPARAM;
    }
    // SAFETY: the program's count, and as many structures unless it only
    // wants them counted or thrown away.
    unsafe {
        let each = |i: usize, e: &opos_dinput::buffer::Event| {
            if !out.is_null() {
                out.add(i).write(ObjectData { offset: e.offset, data: e.data, time: e.time, sequence: e.sequence, app_data: e.app_data });
            }
        };
        match device.data(*count, flags & DIGDD_PEEK != 0, each) {
            Ok((n, lost)) => {
                *count = n;
                if lost { DI_BUFFEROVERFLOW } else { S_OK }
            }
            Err(e) => e,
        }
    }
}

// ------------------------------------------------- force feedback ----

unsafe extern "system" fn create_effect(this: This, guid: *const Guid, parameters: *const effect::Parameters, out: *mut This, outer: This) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the program's pointer.
    unsafe { *out = null_mut() };
    let device = shared!(this);
    // SAFETY: the program's pointers, which `effect` checks.
    unsafe { effect::create(&device, guid, parameters, out, outer) }
}

unsafe extern "system" fn enum_effects<C: Text>(this: This, callback: Option<effect::InfoCallback>, context: usize, kind: u32) -> i32 {
    let device = shared!(this);
    // SAFETY: the program's callback.
    unsafe { effect::enum_effects::<C>(&device, callback, context, kind) }
}

unsafe extern "system" fn effect_info<C: Text>(this: This, out: *mut c_void, guid: *const Guid) -> i32 {
    let device = shared!(this);
    // SAFETY: the program's structure.
    unsafe { effect::effect_info::<C>(&device, out, guid) }
}

unsafe extern "system" fn force_state(this: This, out: *mut u32) -> i32 {
    let device = shared!(this);
    // SAFETY: the program's pointer.
    unsafe { effect::state(&device, out) }
}

unsafe extern "system" fn force_command(this: This, command: u32) -> i32 {
    effect::command(&shared!(this), command)
}

unsafe extern "system" fn enum_created(this: This, callback: Option<effect::CreatedCallback>, context: usize, flags: u32) -> i32 {
    let device = shared!(this);
    // SAFETY: the program's callback.
    unsafe { effect::enum_created(&device, callback, context, flags) }
}

// ------------------------------------ what no device of OpOS has ----

/// Escape speaks to a manufacturer's driver.
unsafe extern "system" fn escape(this: This, escape: *mut u32) -> i32 {
    const SIZE: u32 = 40;
    if escape.is_null() {
        return E_POINTER;
    }
    let _ = shared!(this);
    // SAFETY: the program's DIEFFESCAPE begins with its size.
    if unsafe { *escape } != SIZE { DIERR_INVALIDPARAM } else { E_NOTIMPL }
}

/// SendDeviceData: no device has output objects.
unsafe extern "system" fn send_data(this: This, size: u32, _data: *const ObjectData, count: *mut u32, flags: u32) -> i32 {
    /// DISDD_CONTINUE.
    const KNOWN: u32 = 1;
    let device = shared!(this);
    if size != OBJECT_DATA || flags & !KNOWN != 0 {
        return DIERR_INVALIDPARAM;
    }
    if !device.state().acquired() {
        return DIERR_NOTACQUIRED;
    }
    // SAFETY: the program's count: none were sent.
    unsafe { *count = 0 };
    E_NOTIMPL
}

/// EnumEffectsInFile: files of effects (.ffe) are not read.
unsafe extern "system" fn effects_in_file(this: This, file: usize, callback: usize, _context: usize, flags: u32) -> i32 {
    /// DIFEF_INCLUDENONSTANDARD and DIFEF_MODIFYIFNEEDED.
    const KNOWN: u32 = 0x11;
    let _ = shared!(this);
    if file == 0 || callback == 0 || flags & !KNOWN != 0 { DIERR_INVALIDPARAM } else { DIERR_NOTFOUND }
}

unsafe extern "system" fn write_effects(this: This, file: usize, _count: u32, effects: usize, _flags: u32) -> i32 {
    let _ = shared!(this);
    if file == 0 || effects == 0 { DIERR_INVALIDPARAM } else { E_NOTIMPL }
}

/// RunControlPanel: there is no page for a device.
unsafe extern "system" fn control_panel(this: This, window: usize, flags: u32) -> i32 {
    let _ = shared!(this);
    crate::direct::panel(window, flags)
}

/// Action mapping (`dwSemantic`s for a genre of games) is not built.
unsafe extern "system" fn build_action_map(this: This, format: usize, _user: usize, _flags: u32) -> i32 {
    let _ = shared!(this);
    if format == 0 { DIERR_INVALIDPARAM } else { E_NOTIMPL }
}

unsafe extern "system" fn set_action_map(this: This, format: usize, _user: usize, _flags: u32) -> i32 {
    let _ = shared!(this);
    if format == 0 { DIERR_INVALIDPARAM } else { E_NOTIMPL }
}

/// GetImageInfo: no device has pictures.
unsafe extern "system" fn image_info(this: This, header: *mut u32) -> i32 {
    let _ = shared!(this);
    if header.is_null() { E_POINTER } else { DIERR_NOTFOUND }
}
