//! IStream over a [`Source`]: memory (`memory.rs`) or a file (`file.rs`).
//! What the two do differently is in them; here are the COM object and
//! CopyTo.

use crate::sys::give;
use alloc::boxed::Box;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use core::sync::atomic::AtomicU32;
use opos_com::{E_NOTIMPL, Face, Guid, Head, IID_IUNKNOWN, Kind, S_OK, UNKNOWN, Unknown, guid};

const IID_ISEQUENTIALSTREAM: Guid = guid("0C733A30-2A1C-11CE-ADE5-00AA0044773D");
const IID_ISTREAM: Guid = guid("0000000C-0000-0000-C000-000000000046");

pub const STG_E_INVALIDPOINTER: i32 = 0x8003_0009_u32 as i32;

/// STATSTG's kind of a stream, and STATFLAG_NONAME.
const STGTY_STREAM: u32 = 2;
const STATFLAG_NONAME: u32 = 1;

/// How much CopyTo copies at once.
const CHUNK: usize = 0x1_0000;

/// Where to seek from.
#[derive(Clone, Copy)]
pub enum Origin {
    Start,
    Here,
    End,
}

/// The bytes behind a stream, and the place in them. A method's error is an
/// HRESULT.
pub trait Source {
    /// Reads up to `to.len()` bytes: how many, and S_OK or S_FALSE.
    fn read(&self, to: &mut [u8]) -> Result<(usize, i32), i32>;
    fn write(&self, from: &[u8]) -> Result<usize, i32>;
    /// The new place; after an error the old one.
    fn seek(&self, offset: i64, from: Origin) -> Result<u64, i32>;
    /// The error for an origin that is none.
    fn bad_origin(&self) -> i32;
    fn set_size(&self, size: u64) -> Result<(), i32>;
    fn commit(&self) -> Result<(), i32>;
    /// Size, times and mode.
    fn stat(&self) -> Result<Stat, i32>;
    /// The name Stat gives, in task memory; 0 for none.
    fn name(&self) -> usize;
    /// Another stream over the same bytes, if there can be one.
    fn duplicate(&self) -> Option<Box<dyn Source>>;
}

/// IStream's table, ISequentialStream's at its head.
#[repr(C)]
pub struct StreamTable {
    pub unknown: Unknown,
    pub read: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *mut u32) -> i32,
    pub write: unsafe extern "system" fn(*mut c_void, *const c_void, u32, *mut u32) -> i32,
    pub seek: unsafe extern "system" fn(*mut c_void, i64, u32, *mut u64) -> i32,
    pub set_size: unsafe extern "system" fn(*mut c_void, u64) -> i32,
    pub copy_to: unsafe extern "system" fn(*mut c_void, *mut c_void, u64, *mut u64, *mut u64) -> i32,
    pub commit: unsafe extern "system" fn(*mut c_void, u32) -> i32,
    pub revert: unsafe extern "system" fn(*mut c_void) -> i32,
    pub lock_region: unsafe extern "system" fn(*mut c_void, u64, u64, u32) -> i32,
    pub unlock_region: unsafe extern "system" fn(*mut c_void, u64, u64, u32) -> i32,
    pub stat: unsafe extern "system" fn(*mut c_void, *mut Stat, u32) -> i32,
    pub clone: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32,
}

/// STATSTG.
#[repr(C)]
#[derive(Default)]
pub struct Stat {
    pub name: usize,
    pub kind: u32,
    pub size: u64,
    /// Changed, made, read: FILETIMEs.
    pub times: [u64; 3],
    pub mode: u32,
    pub locks: u32,
    pub class: [u64; 2],
    pub state: u32,
    pub reserved: u32,
}
const _: () = assert!(size_of::<Stat>() == 80);

static TABLE: StreamTable = StreamTable { unknown: UNKNOWN, read, write, seek, set_size, copy_to, commit, revert, lock_region, unlock_region: lock_region, stat, clone };

static KIND: Kind = Kind {
    faces: &[(IID_IUNKNOWN, offset_of!(Stream, face)), (IID_ISEQUENTIALSTREAM, offset_of!(Stream, face)), (IID_ISTREAM, offset_of!(Stream, face))],
    destroy,
};

#[repr(C)]
struct Stream {
    head: Head,
    face: Face<StreamTable>,
    source: Box<dyn Source>,
}

/// A stream over `source`, with one reference.
pub fn new(source: Box<dyn Source>) -> *mut c_void {
    let s = Box::into_raw(Box::new(Stream { head: Head { refs: AtomicU32::new(1), kind: &KIND }, face: Face { table: &TABLE, object: null_mut() }, source }));
    // SAFETY: nobody else has the new object.
    unsafe {
        (*s).face.object = s.cast();
        (&raw mut (*s).face).cast()
    }
}

unsafe fn destroy(object: *mut Head) {
    // SAFETY: made by `new`, and the last reference is gone.
    drop(unsafe { Box::from_raw(object.cast::<Stream>()) });
}

/// The source behind interface pointer `this`.
unsafe fn source<'a>(this: *mut c_void) -> &'a dyn Source {
    // SAFETY: the callers pass a living Stream's face.
    unsafe { &*(*(*this.cast::<Face<StreamTable>>()).object.cast::<Stream>()).source }
}

/// S_OK or the error.
fn status<T>(r: Result<T, i32>) -> i32 {
    r.err().unwrap_or(S_OK)
}

unsafe extern "system" fn read(this: *mut c_void, to: *mut c_void, n: u32, count: *mut u32) -> i32 {
    if n == 0 {
        // SAFETY: the caller's pointer.
        unsafe { give(count, 0) };
        return S_OK;
    }
    if to.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    // SAFETY: the caller's pointers; `to` takes `n` bytes.
    unsafe {
        match source(this).read(core::slice::from_raw_parts_mut(to.cast(), n as usize)) {
            Ok((got, status)) => {
                give(count, got as u32);
                status
            }
            Err(e) => e,
        }
    }
}

unsafe extern "system" fn write(this: *mut c_void, from: *const c_void, n: u32, count: *mut u32) -> i32 {
    if from.is_null() && n != 0 {
        return STG_E_INVALIDPOINTER;
    }
    // SAFETY: the caller's pointers; `from` has `n` bytes.
    unsafe {
        let bytes: &[u8] = if n == 0 { &[] } else { core::slice::from_raw_parts(from.cast(), n as usize) };
        match source(this).write(bytes) {
            Ok(put) => {
                give(count, put as u32);
                S_OK
            }
            Err(e) => e,
        }
    }
}

unsafe extern "system" fn seek(this: *mut c_void, offset: i64, origin: u32, place: *mut u64) -> i32 {
    // SAFETY: the caller's pointers.
    unsafe {
        let s = source(this);
        let from = match origin {
            0 => Origin::Start,
            1 => Origin::Here,
            2 => Origin::End,
            _ => return s.bad_origin(),
        };
        match s.seek(offset, from) {
            Ok(at) => {
                give(place, at);
                S_OK
            }
            Err(e) => e,
        }
    }
}

unsafe extern "system" fn set_size(this: *mut c_void, size: u64) -> i32 {
    // SAFETY: the caller's stream.
    status(unsafe { source(this) }.set_size(size))
}

/// CopyTo: piece by piece, until `most` bytes, this stream's end or an
/// error.
unsafe extern "system" fn copy_to(this: *mut c_void, to: *mut c_void, most: u64, read: *mut u64, written: *mut u64) -> i32 {
    if to.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    let (mut got, mut put, mut result) = (0u64, 0u64, S_OK);
    let mut piece = alloc::vec![0u8; most.min(CHUNK as u64) as usize];
    // SAFETY: the caller's pointers; `to` is an IStream.
    unsafe {
        while got < most {
            let want = piece.len().min((most - got).min(CHUNK as u64) as usize);
            let n = match source(this).read(&mut piece[..want]) {
                Ok((n, _)) => n,
                Err(e) => {
                    result = e;
                    0
                }
            };
            if n == 0 {
                break;
            }
            got += n as u64;
            let mut wrote = 0;
            result = ((*to.cast::<Face<StreamTable>>()).table.write)(to, piece.as_ptr().cast(), n as u32, &mut wrote);
            put += u64::from(wrote);
            if result < 0 || wrote as usize != n {
                break;
            }
        }
        give(read, got);
        give(written, put);
    }
    result
}

unsafe extern "system" fn commit(this: *mut c_void, _flags: u32) -> i32 {
    // SAFETY: the caller's stream.
    status(unsafe { source(this) }.commit())
}

/// Revert: what is written is written.
unsafe extern "system" fn revert(_this: *mut c_void) -> i32 {
    E_NOTIMPL
}

/// LockRegion and UnlockRegion: OpOS's files have no locks on parts of them.
unsafe extern "system" fn lock_region(_this: *mut c_void, _at: u64, _n: u64, _kind: u32) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn stat(this: *mut c_void, out: *mut Stat, flags: u32) -> i32 {
    if out.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    // SAFETY: the caller's pointers.
    unsafe {
        let s = source(this);
        match s.stat() {
            Ok(stat) => {
                let name = if flags & STATFLAG_NONAME == 0 { s.name() } else { 0 };
                out.write(Stat { name, kind: STGTY_STREAM, ..stat });
                S_OK
            }
            Err(e) => e,
        }
    }
}

unsafe extern "system" fn clone(this: *mut c_void, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return STG_E_INVALIDPOINTER;
    }
    // SAFETY: the caller's pointers.
    unsafe {
        let twin = source(this).duplicate();
        let failed = twin.is_none();
        out.write(twin.map_or(null_mut(), new));
        if failed { E_NOTIMPL } else { S_OK }
    }
}
