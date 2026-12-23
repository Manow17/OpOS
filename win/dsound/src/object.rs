//! DirectSound's COM objects: one shape for all of them.
//!
//! `opos-com`'s objects have one count. DirectSound's have one for every
//! interface, which programs see in what AddRef and Release return: a
//! buffer's Release gives 0 while its 3D interface lives on, and
//! QueryInterface then gives the same buffer back with a count of 1. So
//! these bring their own IUnknown. IUnknown itself is an interface apart,
//! never the same pointer as another.
//!
//! An object holds what it is and a key into [`crate::engine::STATE`],
//! where everything that can change lies. A buffer whose device is gone
//! finds nothing there, and its calls say so instead of reading freed
//! memory.

use crate::buffer::{NOTIFY, SOUND};
use crate::capture::{CAPTURE, DUPLEX};
use crate::device::DEVICE;
use crate::engine::{self, STATE};
use crate::factory::FACTORY;
use crate::primary::PRIMARY;
use crate::properties::PROPERTIES;
use crate::spatial::{BUFFER3D, LISTENER};
use crate::*;
use alloc::boxed::Box;
use core::ffi::c_void;
use core::sync::atomic::{AtomicU32, Ordering::*};
use opos_com::{IID_ICLASSFACTORY, IID_IUNKNOWN, Unknown};

/// What an object is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// IDirectSound; `eight`: IDirectSound8 too.
    Device { eight: bool },
    /// A secondary buffer; `eight`: IDirectSoundBuffer8 too.
    Sound { eight: bool },
    /// A device's primary buffer. The device keeps it: it lives on without
    /// a reference, and the next one asked for is the same.
    Primary,
    /// The class factory of `factory::CLASSES[class]`.
    Factory { class: usize },
    Capture,
    Duplex,
}

/// What an interface pointer points to.
#[repr(C)]
struct Face {
    table: *const c_void,
    object: *const Object,
    refs: AtomicU32,
}

/// The faces of an object, by place.
const UNKNOWN: usize = 0;
const MAIN: usize = 1;
const EVENTS: usize = 2;
const SPACE: usize = 3;
const SETS: usize = 4;

pub struct Object {
    pub kind: Kind,
    /// Of the device or the sound in the state; 0 for a device before
    /// Initialize. The primary buffer has its device's.
    pub key: AtomicU32,
    /// DSBCAPS_* of a buffer.
    pub flags: AtomicU32,
    /// All faces' references together.
    total: AtomicU32,
    faces: [Face; 5],
}

/// Objects alive, for DllCanUnloadNow.
pub static ALIVE: AtomicU32 = AtomicU32::new(0);

static BARE: Unknown = IUNKNOWN;
pub const IUNKNOWN: Unknown = Unknown { query, add_ref, release };

impl Object {
    /// A new object without references: [`Object::take`] gives the first.
    pub fn new(kind: Kind, key: u32, flags: u32) -> *const Object {
        let main = match kind {
            Kind::Device { .. } => &raw const DEVICE as *const c_void,
            Kind::Sound { .. } => &raw const SOUND as *const c_void,
            Kind::Primary => &raw const PRIMARY as *const c_void,
            Kind::Factory { .. } => &raw const FACTORY as *const c_void,
            Kind::Capture => &raw const CAPTURE as *const c_void,
            Kind::Duplex => &raw const DUPLEX as *const c_void,
        };
        let space = if kind == Kind::Primary { &raw const LISTENER as *const c_void } else { &raw const BUFFER3D as *const c_void };
        let tables = [&raw const BARE as *const c_void, main, &raw const NOTIFY as *const c_void, space, &raw const PROPERTIES as *const c_void];
        ALIVE.fetch_add(1, Relaxed);
        let object = Box::into_raw(Box::new(Object {
            kind,
            key: AtomicU32::new(key),
            flags: AtomicU32::new(flags),
            total: AtomicU32::new(0),
            faces: tables.map(|table| Face { table, object: core::ptr::null(), refs: AtomicU32::new(0) }),
        }));
        // SAFETY: new memory nobody else knows yet.
        unsafe { (*object).faces.iter_mut().for_each(|f| f.object = object) };
        object
    }

    /// Whether nobody holds any of its interfaces.
    pub fn idle(&self) -> bool {
        self.total.load(Acquire) == 0
    }

    /// A reference to its main interface.
    pub fn take(&self) -> *mut c_void {
        self.reference(MAIN)
    }

    fn reference(&self, face: usize) -> *mut c_void {
        self.total.fetch_add(1, Relaxed);
        self.faces[face].refs.fetch_add(1, Relaxed);
        &raw const self.faces[face] as *mut c_void
    }

    /// The face that answers `iid`.
    fn face(&self, iid: &Guid) -> Option<usize> {
        let flags = self.flags.load(Relaxed);
        let buffer = matches!(self.kind, Kind::Sound { .. } | Kind::Primary);
        let main = match self.kind {
            Kind::Device { eight } => *iid == IID_DIRECT_SOUND || eight && *iid == IID_DIRECT_SOUND8,
            Kind::Sound { eight } => *iid == IID_BUFFER || eight && *iid == IID_BUFFER8,
            Kind::Primary => *iid == IID_BUFFER,
            Kind::Factory { .. } => *iid == IID_ICLASSFACTORY,
            Kind::Capture => *iid == IID_CAPTURE,
            Kind::Duplex => *iid == IID_FULL_DUPLEX,
        };
        let space = if self.kind == Kind::Primary { IID_LISTENER } else { IID_BUFFER3D };
        match () {
            () if main => Some(MAIN),
            () if *iid == IID_IUNKNOWN => Some(UNKNOWN),
            () if buffer && *iid == IID_PROPERTY_SET => Some(SETS),
            () if buffer && flags & DSBCAPS_CTRL3D != 0 && *iid == space => Some(SPACE),
            () if flags & DSBCAPS_CTRLPOSITIONNOTIFY != 0 && *iid == IID_NOTIFY => Some(EVENTS),
            () => None,
        }
    }
}

/// Frees an object nobody refers to.
///
/// # Safety
/// `object` came from [`Object::new`] and is never used again.
pub unsafe fn free(object: *const Object) {
    // SAFETY: the caller's word.
    drop(unsafe { Box::from_raw(object.cast_mut()) });
    ALIVE.fetch_sub(1, Release);
}

/// The object that interface pointer `this` is a face of.
///
/// # Safety
/// `this` is an interface pointer of this DLL that its caller holds; the
/// object lives as long as that reference does.
pub unsafe fn of<'a>(this: *mut c_void) -> &'a Object {
    // SAFETY: the caller's word.
    unsafe { &*(*(this as *const Face)).object }
}

/// Gives interface `iid` of `object` with a reference of its own.
///
/// # Safety
/// `out` is writable.
pub unsafe fn give(object: &Object, iid: &Guid, out: *mut *mut c_void) -> i32 {
    let face = object.face(iid);
    // SAFETY: the caller's word.
    unsafe { out.write(face.map_or(core::ptr::null_mut(), |f| object.reference(f))) };
    if face.is_some() { S_OK } else { E_NOINTERFACE }
}

unsafe extern "system" fn query(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if iid.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: COM's rules for the caller, and the check above.
    unsafe { give(of(this), &*iid, out) }
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    // SAFETY: COM's rules for the caller.
    let object = unsafe { of(this) };
    object.total.fetch_add(1, Relaxed);
    // SAFETY: as above.
    unsafe { (*(this as *const Face)).refs.fetch_add(1, Relaxed) + 1 }
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    // SAFETY: COM's rules for the caller: the reference it gives up keeps
    // the object alive up to here.
    unsafe {
        let (object, face) = (of(this), &*(this as *const Face));
        // The device frees its idle primary buffer under the state's lock,
        // so the last reference is given up under it too.
        let state = (object.kind == Kind::Primary).then(|| STATE.hold());
        let left = face.refs.fetch_sub(1, AcqRel) - 1;
        if object.total.fetch_sub(1, AcqRel) == 1 {
            let key = object.key.load(Relaxed);
            match object.kind {
                Kind::Primary if state.is_some_and(|s| s.devices.contains_key(&key)) => return left,
                Kind::Device { .. } => engine::remove_device(key),
                Kind::Sound { .. } => STATE.hold().remove_sound(key),
                _ => {}
            }
            free(object);
        }
        left
    }
}

/// The HRESULT of a method's body.
pub fn result(r: Result<(), i32>) -> i32 {
    r.err().unwrap_or(S_OK)
}

/// Whether a method's argument was given.
pub fn given<T>(p: *const T) -> Result<(), i32> {
    if p.is_null() { Err(E_INVALIDARG) } else { Ok(()) }
}

/// Stores a method's result where the caller wants it.
///
/// # Safety
/// `out` is null or writable.
pub unsafe fn put<T>(out: *mut T, value: T) -> Result<(), i32> {
    given(out)?;
    // SAFETY: the caller's word, and not null.
    unsafe { out.write_unaligned(value) };
    Ok(())
}
