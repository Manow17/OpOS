//! What everything a device makes has in common: its counts, its device, what
//! programs keep with it; and how a program's pointer becomes an object again.

use crate::device::Device;
use core::ffi::c_void;
use opos_com::{E_INVALIDARG, Guid};
use opos_d3d_abi::{Counts, E_NOINTERFACE, E_POINTER, Face, Held, IID_IUNKNOWN, IUnknown, Object, S_OK};
use opos_d3d_common::Private;

/// The first field of every object that a device makes.
pub struct Child {
    counts: Counts,
    device: Held<Device>,
    pub(crate) data: Private,
}

impl Child {
    pub fn new(device: &Device) -> Child {
        Child { counts: Counts::new(), device: Held::of(device), data: Private::new() }
    }

    pub fn device(&self) -> &Device {
        &self.device
    }

    pub(crate) fn counts(&self) -> &Counts {
        &self.counts
    }

    /// Programs see each child they hold in the device's count.
    pub(crate) fn taken(&self) {
        self.device.give(&IID_IUNKNOWN);
    }

    pub(crate) fn released(&self) {
        if let Some(face) = self.device.query(&IID_IUNKNOWN) {
            // SAFETY: the count that `taken` took.
            unsafe { release(face) };
        }
    }

    /// # Safety
    /// `out` is null or takes a pointer.
    pub(crate) unsafe fn give_device(&self, iid: &Guid, out: *mut *mut c_void) {
        // SAFETY: the caller's word.
        unsafe { give(&self.device, iid, out) };
    }
}

/// A table's place, by which a class knows its own pointers.
pub trait Class: Object {
    fn is(table: *const c_void) -> bool;
}

/// Whether `table` is this one. (A table is a `static`: it has one place.)
pub(crate) fn same<T>(table: *const c_void, own: &'static T) -> bool {
    table == (&raw const *own).cast()
}

/// The object a program names; None for null and for an object of another
/// class or another maker.
///
/// # Safety
/// `pointer` is null or an interface of a living object.
pub unsafe fn of<'a, T: Class>(pointer: *mut c_void) -> Option<&'a T> {
    // SAFETY: the caller's word: it points to a table's address. If the table
    // is one of ours, it is a face.
    unsafe {
        let table = pointer.cast::<*const c_void>().as_ref()?;
        T::is(*table).then(|| &*(*pointer.cast::<Face<c_void>>()).object.cast())
    }
}

/// One count of a program less.
///
/// # Safety
/// `face` is an interface of a living object, with a count to give up.
pub unsafe fn release(face: *mut c_void) {
    // SAFETY: the caller's word.
    unsafe { ((**face.cast::<*const IUnknown::Table>()).Release)(face) };
}

/// Hands an object to the program.
///
/// # Safety
/// `out` is null or takes a pointer.
pub(crate) unsafe fn give<T: Object>(object: &Held<T>, iid: &Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    let Some(out) = (unsafe { out.as_mut() }) else { return E_POINTER };
    *out = object.give(iid).unwrap_or(core::ptr::null_mut());
    S_OK
}

/// The same for `Get` methods, where nothing may be there.
///
/// # Safety
/// `out` is null or takes a pointer.
pub unsafe fn give_some<T: Object>(object: Option<&Held<T>>, iid: &Guid, out: *mut *mut c_void) {
    // SAFETY: the caller's word.
    if let Some(out) = unsafe { out.as_mut() } {
        *out = object.and_then(|o| o.give(iid)).unwrap_or(core::ptr::null_mut());
    }
}

/// QueryInterface on an object of ours.
///
/// # Safety
/// `iid` and `out` are null or what QueryInterface takes.
pub(crate) unsafe fn ask<T: Object>(object: &T, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    let (iid, Some(out)) = (unsafe { iid.as_ref() }, unsafe { out.as_mut() }) else { return E_POINTER };
    *out = iid.and_then(|iid| Held::of(object).give(iid)).unwrap_or(core::ptr::null_mut());
    if out.is_null() { E_NOINTERFACE } else { S_OK }
}

/// Writes an answer, unless the program does not want it.
///
/// # Safety
/// `out` is null or takes a `T`.
pub(crate) unsafe fn put<T>(out: *mut T, value: T) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word; it need not lie on whole words.
    unsafe { out.write_unaligned(value) };
    S_OK
}

/// `child! { Class { face: Interface, ... } }`: an object with a field `child`
/// and these faces. `child! { Class }`: without `query`, which it writes.
macro_rules! child {
    ($class:ident { $( $face:ident: $interface:ident ),+ $(,)? }) => {
        impl opos_d3d_abi::Object for $class {
            fn query(&self, iid: &opos_com::Guid) -> Option<*mut core::ffi::c_void> {
                None $( .or_else(|| self.$face.answers(iid, $interface::IIDS)) )+
            }
            crate::child::counted!();
        }
        crate::child::child! { $class }
    };
    ($class:ident) => {
        impl opos_d3d_abi::d3d11::ID3D11DeviceChild::Methods for $class {
            unsafe fn GetDevice(&self, device: *mut *mut core::ffi::c_void) {
                // SAFETY: the program's pointer.
                unsafe { self.child.give_device(&opos_d3d_abi::d3d11::ID3D11Device::IIDS[0], device) };
            }
            crate::child::private_data!(self, self.child.data);
        }
    };
}

/// `Object`'s methods but `query`, over a field `child`.
macro_rules! counted {
    () => {
        fn counts(&self) -> &opos_d3d_abi::Counts {
            self.child.counts()
        }
        fn taken(&self) {
            self.child.taken();
        }
        fn released(&self) {
            self.child.released();
        }
    };
}

/// The three methods that Direct3D 11's and DXGI's objects share.
macro_rules! private_data {
    ($self:ident, $data:expr) => {
        unsafe fn GetPrivateData(&$self, name: *const opos_com::Guid, size: *mut u32, data: *mut core::ffi::c_void) -> i32 {
            // SAFETY: the program's pointers.
            unsafe { $data.get(name, size, data) }
        }
        unsafe fn SetPrivateData(&$self, name: *const opos_com::Guid, size: u32, data: *const core::ffi::c_void) -> i32 {
            // SAFETY: as above.
            unsafe { $data.set(name, size, data) }
        }
        unsafe fn SetPrivateDataInterface(&$self, name: *const opos_com::Guid, object: *const core::ffi::c_void) -> i32 {
            // SAFETY: as above.
            unsafe { $data.set_interface(name, object.cast_mut()) }
        }
    };
}

pub(crate) use {child, counted, private_data};
