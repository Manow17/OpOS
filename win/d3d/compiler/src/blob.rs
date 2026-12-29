//! Blobs: bytes that a program holds, and may change.

use alloc::vec::Vec;
use core::ffi::c_void;
use opos_com::{E_OUTOFMEMORY, Guid};
use opos_d3d_abi::common::ID3D10Blob;
use opos_d3d_abi::d3d9::D3DERR_INVALIDCALL;
use opos_d3d_abi::{Counts, Face, Held, Object};

pub(crate) struct Blob {
    face: Face<ID3D10Blob::Table>,
    counts: Counts,
    /// Of `size` bytes, eight at a time so that numbers lie well in them; the
    /// program writes there.
    bytes: *mut u64,
    size: usize,
}

impl Object for Blob {
    fn counts(&self) -> &Counts {
        &self.counts
    }

    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        self.face.answers(iid, ID3D10Blob::IIDS)
    }
}

impl ID3D10Blob::Methods for Blob {
    unsafe fn GetBufferPointer(&self) -> *mut c_void {
        self.bytes.cast()
    }

    unsafe fn GetBufferSize(&self) -> usize {
        self.size
    }
}

impl Drop for Blob {
    fn drop(&mut self) {
        // SAFETY: made by `empty`, from a vector of this length and capacity.
        drop(unsafe { Vec::from_raw_parts(self.bytes, self.size.div_ceil(8), self.size.div_ceil(8)) });
    }
}

/// A blob of `size` zeros.
fn empty(size: usize) -> Result<Held<Blob>, i32> {
    let mut room: Vec<u64> = Vec::new();
    room.try_reserve_exact(size.div_ceil(8)).map_err(|_| E_OUTOFMEMORY)?;
    room.resize(size.div_ceil(8), 0);
    let bytes = alloc::boxed::Box::into_raw(room.into_boxed_slice()).cast();
    Ok(Held::new(|at| Blob { face: Face::new(&ID3D10Blob::Of::<Blob>::TABLE, at), counts: Counts::new(), bytes, size }))
}

/// Gives the program a blob of `made`, or takes away what stood in `out`.
///
/// # Safety
/// `out` is null or can be written.
pub(crate) unsafe fn give(out: *mut *mut c_void, made: impl FnOnce() -> Result<Vec<u8>, i32>) -> Result<(), i32> {
    // SAFETY: the caller's word.
    let out = unsafe { out.as_mut() }.ok_or(D3DERR_INVALIDCALL)?;
    *out = core::ptr::null_mut();
    *out = of(&made()?)?;
    Ok(())
}

/// A blob of these bytes, which the program holds.
pub(crate) fn of(bytes: &[u8]) -> Result<*mut c_void, i32> {
    let blob = empty(bytes.len())?;
    // SAFETY: as many bytes, new, that nobody else knows yet.
    unsafe { blob.bytes.cast::<u8>().copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
    Ok(blob.give(&ID3D10Blob::IIDS[0]).unwrap_or_default())
}

/// The bytes of a program's blob, ours or somebody else's.
///
/// # Safety
/// `blob` is null or an ID3D10Blob that lives as long as they are used.
pub(crate) unsafe fn bytes<'a>(blob: *mut c_void) -> Result<&'a [u8], i32> {
    if blob.is_null() {
        return Err(D3DERR_INVALIDCALL);
    }
    // SAFETY: an interface pointer points to its table.
    unsafe {
        let table = &**blob.cast::<*const ID3D10Blob::Table>();
        crate::given((table.GetBufferPointer)(blob).cast(), (table.GetBufferSize)(blob))
    }
}

/// D3DCreateBlob: `size` bytes, all 0.
///
/// # Safety
/// `out` is null or can be written.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DCreateBlob(size: usize, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    let Some(out) = (unsafe { out.as_mut() }) else { return D3DERR_INVALIDCALL };
    *out = core::ptr::null_mut();
    crate::code(empty(size).map(|blob| *out = blob.give(&ID3D10Blob::IIDS[0]).unwrap_or_default()))
}
