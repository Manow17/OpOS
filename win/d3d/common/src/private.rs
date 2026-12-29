//! What a program keeps with an object of ours, by GUID.

use crate::sync::Lock;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::replace;
use opos_com::{E_INVALIDARG, E_OUTOFMEMORY, Guid, S_FALSE, S_OK, Unknown};
use opos_d3d_abi::{d3d9, dxgi};

/// `SetPrivateData` and what belongs to it, as DXGI and Direct3D 9 to 12 have
/// it. What Windows does with odd arguments was measured with Direct3D 11.
pub struct Private {
    list: Lock<Vec<(Guid, Kept)>>,
    missing: i32,
    small: i32,
}

enum Kept {
    Bytes(Vec<u8>),
    /// With a count of ours; NULL is kept as well.
    Object(Interface),
}

struct Interface(*mut c_void);

// SAFETY: a counted COM pointer; objects a program gives to a device may be
// released on any thread that uses the device.
unsafe impl Send for Interface {}

impl Interface {
    /// A program's object has methods of its own.
    fn table(&self) -> Option<&Unknown> {
        // SAFETY: NULL, or a COM pointer with a count: it points to its table.
        unsafe { self.0.cast::<*const Unknown>().as_ref().map(|table| &**table) }
    }

    /// Another count, for whoever gets the pointer.
    fn count(&self) {
        if let Some(table) = self.table() {
            // SAFETY: the object lives.
            unsafe { (table.add_ref)(self.0) };
        }
    }
}

impl Drop for Interface {
    fn drop(&mut self) {
        if let Some(table) = self.table() {
            // SAFETY: the count that `set_interface` took.
            unsafe { (table.release)(self.0) };
        }
    }
}

impl Private {
    /// With DXGI's errors, which Direct3D 10 to 12 have too.
    pub const fn new() -> Private {
        Private { list: Lock::new(Vec::new()), missing: dxgi::DXGI_ERROR_NOT_FOUND, small: dxgi::DXGI_ERROR_MORE_DATA }
    }

    /// With Direct3D 9's.
    pub const fn nine() -> Private {
        Private { list: Lock::new(Vec::new()), missing: d3d9::D3DERR_NOTFOUND, small: d3d9::D3DERR_MOREDATA }
    }

    /// No data takes the entry away, whatever `size` says; a size of 0 with
    /// data makes an empty one.
    ///
    /// # Safety
    /// `name` is NULL or a GUID, `data` NULL or `size` bytes.
    pub unsafe fn set(&self, name: *const Guid, size: u32, data: *const c_void) -> i32 {
        // SAFETY: the caller's word.
        let Some(name) = (unsafe { name.as_ref() }) else { return E_INVALIDARG };
        if data.is_null() {
            return self.remove(name);
        }
        let mut bytes = Vec::new();
        if bytes.try_reserve_exact(size as usize).is_err() {
            return E_OUTOFMEMORY;
        }
        // SAFETY: the caller's word.
        bytes.extend_from_slice(unsafe { core::slice::from_raw_parts(data.cast(), size as usize) });
        self.put(name, Kept::Bytes(bytes))
    }

    /// Takes a count of `object`, until it is replaced, removed or this goes.
    ///
    /// # Safety
    /// `name` is NULL or a GUID, `object` NULL or an interface pointer.
    pub unsafe fn set_interface(&self, name: *const Guid, object: *mut c_void) -> i32 {
        // SAFETY: the caller's word.
        let Some(name) = (unsafe { name.as_ref() }) else { return E_INVALIDARG };
        let object = Interface(object);
        object.count();
        self.put(name, Kept::Object(object))
    }

    /// `size` becomes what there is, 0 if nothing is. An object comes with a
    /// count for the caller.
    ///
    /// # Safety
    /// `name` is NULL or a GUID, `size` NULL or a number, `data` NULL or as
    /// many bytes as it says.
    pub unsafe fn get(&self, name: *const Guid, size: *mut u32, data: *mut c_void) -> i32 {
        // SAFETY: the caller's word.
        let (Some(name), false) = (unsafe { name.as_ref() }, size.is_null()) else { return E_INVALIDARG };
        let list = self.list.lock();
        let kept = list.iter().find(|(n, _)| n == name).map(|(_, kept)| kept);
        let pointer;
        let bytes: &[u8] = match kept {
            None => &[],
            Some(Kept::Bytes(bytes)) => bytes,
            Some(Kept::Object(object)) => {
                pointer = (object.0 as usize).to_ne_bytes();
                &pointer
            }
        };
        // SAFETY: the caller's word; it need not lie on whole words.
        let room = unsafe { size.read_unaligned() } as usize;
        // SAFETY: as above.
        unsafe { size.write_unaligned(bytes.len() as u32) };
        if kept.is_none() {
            return self.missing;
        }
        if data.is_null() {
            return S_OK;
        }
        if room < bytes.len() {
            return self.small;
        }
        // SAFETY: the caller has `room` bytes there.
        unsafe { data.cast::<u8>().copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
        if let Some(Kept::Object(object)) = kept {
            object.count();
        }
        S_OK
    }

    /// Direct3D 9's `FreePrivateData`.
    ///
    /// # Safety
    /// `name` is NULL or a GUID.
    pub unsafe fn free(&self, name: *const Guid) -> i32 {
        // SAFETY: the caller's word.
        match unsafe { name.as_ref() } {
            Some(name) if self.remove(name) == S_OK => S_OK,
            Some(_) => self.missing,
            None => E_INVALIDARG,
        }
    }

    // What is replaced or removed ends without the lock: the last count of an
    // object may run the program's code, which may come back here.

    fn put(&self, name: &Guid, new: Kept) -> i32 {
        let mut list = self.list.lock();
        let old = match list.iter_mut().find(|(n, _)| n == name) {
            Some((_, kept)) => Some(replace(kept, new)),
            None => {
                list.push((*name, new));
                None
            }
        };
        drop(list);
        drop(old);
        S_OK
    }

    fn remove(&self, name: &Guid) -> i32 {
        let mut list = self.list.lock();
        let old = list.iter().position(|(n, _)| n == name).map(|at| list.swap_remove(at));
        drop(list);
        if old.is_some() { S_OK } else { S_FALSE }
    }
}

impl Default for Private {
    fn default() -> Private {
        Private::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ptr::{null, null_mut};
    use opos_com::{Face, Head, Kind, UNKNOWN};
    use std::boxed::Box;
    use std::sync::atomic::{AtomicU32, Ordering};

    const A: Guid = Guid { a: 1, ..IID };
    const B: Guid = Guid { a: 2, ..IID };
    const IID: Guid = opos_com::IID_IUNKNOWN;

    /// The order and the answers are those of a program run on WARP.
    #[test]
    fn data_is_kept_as_windows_does() {
        let p = Private::new();
        let (missing, small) = (0x887A_0002_u32 as i32, 0x887A_0003_u32 as i32);
        let set = |size, data: Option<&[u8]>| unsafe { p.set(&A, size, data.map_or(null(), |d| d.as_ptr().cast())) };
        let get = |name: &Guid, room: u32, to: Option<&mut [u8]>| {
            let mut size = room;
            let answer = unsafe { p.get(name, &mut size, to.map_or(null_mut(), |t| t.as_mut_ptr().cast())) };
            (answer, size)
        };
        let mut to = [0_u8; 32];
        assert_eq!((get(&A, 7, None), get(&A, 32, Some(&mut to))), ((missing, 0), (missing, 0)));
        assert_eq!((set(4, None), set(0, Some(b"x"))), (S_FALSE, S_OK));
        assert_eq!(get(&A, 9, None), (S_OK, 0));
        assert_eq!(set(3, Some(b"ab\0")), S_OK);
        assert_eq!((get(&A, 0, None), get(&A, 2, Some(&mut to)), to[0]), ((S_OK, 3), (small, 3), 0));
        assert_eq!((get(&A, 9, Some(&mut to)), &to[..4]), ((S_OK, 3), &b"ab\0\0"[..]));
        unsafe {
            assert_eq!((p.get(&A, null_mut(), to.as_mut_ptr().cast()), p.set(null(), 0, null()), p.set_interface(null(), null_mut())), (E_INVALIDARG, E_INVALIDARG, E_INVALIDARG));
        }
        assert_eq!((set(4, None), get(&A, 9, Some(&mut to))), (S_OK, (missing, 0)));

        unsafe {
            assert_eq!(p.set_interface(&B, null_mut()), S_OK);
            let (mut size, mut there) = (8, 1_usize);
            assert_eq!((p.get(&B, &mut size, (&raw mut there).cast()), size, there), (S_OK, 8, 0));
        }
        assert_eq!((set(0, None), set(0, None)), (S_FALSE, S_FALSE));
        let nine = Private::nine();
        unsafe {
            assert_eq!((nine.free(&A), nine.free(null()), nine.set(&A, 1, b"x".as_ptr().cast()), nine.free(&A)), (0x8876_0866_u32 as i32, E_INVALIDARG, S_OK, S_OK));
        }
    }

    #[repr(C)]
    struct Thing {
        head: Head,
        face: Face<opos_com::Unknown>,
    }
    static GONE: AtomicU32 = AtomicU32::new(0);
    unsafe fn destroy(head: *mut Head) {
        GONE.fetch_add(1, Ordering::Relaxed);
        drop(unsafe { Box::from_raw(head.cast::<Thing>()) });
    }
    static KIND: Kind = Kind { faces: &[(IID, core::mem::offset_of!(Thing, face))], destroy };

    #[test]
    fn objects_are_counted() {
        let thing = Box::into_raw(Box::new(Thing { head: Head { refs: AtomicU32::new(1), kind: &KIND }, face: Face { table: &UNKNOWN, object: null() } }));
        unsafe {
            (*thing).face.object = thing.cast();
            let object: *mut c_void = (&raw mut (*thing).face).cast();
            let refs = || (*thing).head.refs.load(Ordering::Relaxed);
            let p = Private::default();
            assert_eq!((p.set_interface(&A, object), refs()), (S_OK, 2));
            let (mut size, mut there) = (0, null_mut::<c_void>());
            assert_eq!((p.get(&A, &mut size, null_mut()), size, refs()), (S_OK, 8, 2));
            assert_eq!((p.get(&A, &mut size, (&raw mut there).cast()), there, refs()), (S_OK, object, 3));
            size = 4;
            assert_eq!((p.get(&A, &mut size, (&raw mut there).cast()), size, refs()), (0x887A_0003_u32 as i32, 8, 3));
            // Over itself, then bytes over it, then NULL.
            assert_eq!((p.set_interface(&A, object), refs()), (S_OK, 3));
            assert_eq!((p.set(&A, 1, b"z".as_ptr().cast()), refs()), (S_OK, 2));
            assert_eq!((p.set_interface(&A, object), p.set_interface(&A, null_mut()), refs()), (S_OK, S_OK, 2));
            assert_eq!((p.set_interface(&A, object), p.set(&A, 0, null()), refs()), (S_OK, S_OK, 2));
            // The last count is the list's.
            assert_eq!((p.set_interface(&B, object), refs()), (S_OK, 3));
            opos_com::release(object);
            opos_com::release(object);
            assert_eq!((refs(), GONE.load(Ordering::Relaxed)), (1, 0));
            drop(p);
            assert_eq!(GONE.load(Ordering::Relaxed), 1);
        }
    }
}
