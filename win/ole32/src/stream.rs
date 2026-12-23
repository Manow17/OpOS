//! CreateStreamOnHGlobal: an IStream over a block of global memory.
//!
//! The block and its size belong to a stream and all its clones; each has a
//! position of its own. Measured on Windows 11 (win/tests/c/comstream.c):
//!
//! * the size is the stream's own number: GlobalSize when it is made, then
//!   what Write and SetSize make of it, whatever else the program does with
//!   the handle. New bytes are 0. A size of 0 leaves a block of 1 byte, whose
//!   old byte is there again when the stream grows;
//! * sizes and positions have 32 bits: Seek takes the low half of its offset
//!   as a signed number, SetSize the low half of its size. A position before
//!   the start or beyond 4 GB fails with STG_E_SEEKERROR and stays; beyond
//!   the end is fine, and even a Write of 0 bytes there makes the stream
//!   longer;
//! * CopyTo gives the rest of the stream, up to the size asked for, to one
//!   Write of the destination, and moves its own position afterwards whatever
//!   became of that: a copy to itself moves it twice;
//! * QueryInterface knows IUnknown, ISequentialStream and IStream. The stream
//!   does not marshal itself (no IMarshal, no IAgileObject).
//!
//! Where Windows crashes with a null buffer or destination, this gives
//! STG_E_INVALIDPOINTER; where it reads past a block that the program made
//! smaller itself, STG_E_READFAULT; where it copies from memory it has just
//! freed (CopyTo a clone that makes the block longer), the right bytes.

use crate::sys::*;
use alloc::boxed::Box;
use alloc::sync::Arc;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_com::{Face, Guid, Head, IID_IUNKNOWN, Kind, UNKNOWN, Unknown, guid};

pub const IID_ISEQUENTIALSTREAM: Guid = guid("0C733A30-2A1C-11CE-ADE5-00AA0044773D");
pub const IID_ISTREAM: Guid = guid("0000000C-0000-0000-C000-000000000046");

const GMEM_MOVEABLE: u32 = 0x2;
const GMEM_ZEROINIT: u32 = 0x40;
const GMEM_SHARE: u32 = 0x2000;

const STGTY_STREAM: u32 = 2;
const STREAM_SEEK_SET: u32 = 0;
const STREAM_SEEK_CUR: u32 = 1;
const STREAM_SEEK_END: u32 = 2;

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

static TABLE: StreamTable = StreamTable {
    unknown: Unknown { query, ..UNKNOWN },
    read,
    write,
    seek,
    set_size,
    copy_to,
    commit,
    revert,
    lock_region,
    unlock_region: lock_region,
    stat,
    clone,
};

static KIND: Kind = Kind {
    faces: &[(IID_IUNKNOWN, offset_of!(Stream, face)), (IID_ISEQUENTIALSTREAM, offset_of!(Stream, face)), (IID_ISTREAM, offset_of!(Stream, face))],
    destroy,
};

#[repr(C)]
struct Stream {
    head: Head,
    face: Face<StreamTable>,
    memory: Arc<Memory>,
    /// The position; it changes only while the memory's block is locked.
    at: AtomicU32,
}

/// What a stream and its clones share.
struct Memory {
    block: Lock<Block>,
    free_at_end: bool,
}

struct Block {
    handle: usize,
    size: u32,
}

impl Drop for Memory {
    fn drop(&mut self) {
        if self.free_at_end {
            // SAFETY: a plain call; the program gave the block to the stream.
            unsafe { GlobalFree(self.block.lock().handle) };
        }
    }
}

impl Block {
    /// Makes the block `size` bytes long; false if there is no memory.
    fn resize(&mut self, size: u32) -> bool {
        if size == self.size {
            return true;
        }
        // SAFETY: a plain call; a bad handle gives 0.
        let handle = unsafe { GlobalReAlloc(self.handle, size.max(1) as usize, GMEM_MOVEABLE | GMEM_ZEROINIT) };
        if handle == 0 {
            return false;
        }
        *self = Self { handle, size };
        true
    }

    /// Runs `f` with the `n` bytes at `at`; None if the memory is not there.
    fn with<R>(&self, at: u32, n: u32, f: impl FnOnce(*mut u8) -> R) -> Option<R> {
        // SAFETY: plain calls; the bytes are within the block, which stays
        // where it is until the unlock.
        unsafe {
            let p = GlobalLock(self.handle) as *mut u8;
            if p.is_null() {
                return None;
            }
            let there = at as usize + n as usize <= GlobalSize(self.handle);
            let r = there.then(|| f(p.add(at as usize)));
            GlobalUnlock(self.handle);
            r
        }
    }
}

/// A new stream at position `at`, with one reference.
fn new(memory: Arc<Memory>, at: u32) -> *mut c_void {
    let s = Box::into_raw(Box::new(Stream { head: Head { refs: AtomicU32::new(1), kind: &KIND }, face: Face { table: &TABLE, object: null_mut() }, memory, at: AtomicU32::new(at) }));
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

/// The stream behind interface pointer `this`.
unsafe fn stream<'a>(this: *mut c_void) -> &'a Stream {
    // SAFETY: the callers pass a living Stream's face.
    unsafe { &*(*this.cast::<Face<StreamTable>>()).object.cast::<Stream>() }
}

/// Stores through an optional pointer of the caller's.
unsafe fn give<T>(to: *mut T, value: T) {
    if !to.is_null() {
        // SAFETY: the caller's pointer.
        unsafe { to.write(value) };
    }
}

unsafe extern "system" fn query(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's pointers.
    if out.is_null() { E_INVALIDARG } else { unsafe { opos_com::query(this, iid, out) } }
}

unsafe extern "system" fn read(this: *mut c_void, to: *mut c_void, n: u32, count: *mut u32) -> i32 {
    if to.is_null() && n != 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers; `to` takes `n` bytes.
    unsafe {
        give(count, 0);
        let s = stream(this);
        let block = s.memory.block.lock();
        let at = s.at.load(Ordering::Relaxed);
        let n = n.min(block.size.saturating_sub(at));
        if n == 0 {
            return S_OK;
        }
        if block.with(at, n, |p| p.copy_to(to.cast(), n as usize)).is_none() {
            return STG_E_READFAULT;
        }
        s.at.store(at + n, Ordering::Relaxed);
        give(count, n);
    }
    S_OK
}

unsafe extern "system" fn write(this: *mut c_void, from: *const c_void, n: u32, count: *mut u32) -> i32 {
    // SAFETY: the caller's pointers; `from` has `n` bytes.
    unsafe {
        give(count, 0);
        if from.is_null() && n != 0 {
            return STG_E_INVALIDPOINTER;
        }
        let s = stream(this);
        let mut block = s.memory.block.lock();
        let at = s.at.load(Ordering::Relaxed);
        let Some(end) = at.checked_add(n) else { return STG_E_WRITEFAULT };
        if end > block.size && !block.resize(end) {
            return E_OUTOFMEMORY;
        }
        if n != 0 && block.with(at, n, |p| p.copy_from(from.cast(), n as usize)).is_none() {
            return STG_E_WRITEFAULT;
        }
        s.at.store(end, Ordering::Relaxed);
        give(count, n);
    }
    S_OK
}

unsafe extern "system" fn seek(this: *mut c_void, offset: i64, origin: u32, position: *mut u64) -> i32 {
    // SAFETY: the caller's pointers.
    unsafe {
        let s = stream(this);
        let block = s.memory.block.lock();
        let at = s.at.load(Ordering::Relaxed);
        let from = match origin {
            STREAM_SEEK_SET => Some(0),
            STREAM_SEEK_CUR => Some(at),
            STREAM_SEEK_END => Some(block.size),
            _ => None,
        };
        let to = from.and_then(|f| f.checked_add_signed(offset as i32));
        s.at.store(to.unwrap_or(at), Ordering::Relaxed);
        give(position, u64::from(to.unwrap_or(at)));
        if to.is_some() { S_OK } else { STG_E_SEEKERROR }
    }
}

unsafe extern "system" fn set_size(this: *mut c_void, size: u64) -> i32 {
    // SAFETY: the caller's stream.
    if unsafe { stream(this) }.memory.block.lock().resize(size as u32) { S_OK } else { E_OUTOFMEMORY }
}

unsafe extern "system" fn copy_to(this: *mut c_void, to: *mut c_void, most: u64, read: *mut u64, written: *mut u64) -> i32 {
    // SAFETY: the caller's pointers. The bytes go through a copy, since the
    // destination may be this stream, a clone of it or a program's object,
    // and may move the block.
    unsafe {
        let s = stream(this);
        let block = s.memory.block.lock();
        let at = s.at.load(Ordering::Relaxed);
        let left = block.size.checked_sub(at);
        let n = left.unwrap_or(0).min(most.min(u64::from(u32::MAX)) as u32);
        if n == 0 {
            give(read, 0);
            give(written, 0);
            return if left.is_some() { S_OK } else { STG_E_SEEKERROR };
        }
        if to.is_null() {
            return STG_E_INVALIDPOINTER;
        }
        let copy = opos_com::alloc(n as usize);
        if copy.is_null() || block.with(at, n, |p| p.copy_to(copy.cast(), n as usize)).is_none() {
            opos_com::free(copy);
            return STG_E_INSUFFICIENTMEMORY;
        }
        drop(block);
        let mut wrote = 0;
        let status = ((*to.cast::<Face<StreamTable>>()).table.write)(to, copy, n, &mut wrote);
        opos_com::free(copy);
        let block = s.memory.block.lock();
        s.at.store(s.at.load(Ordering::Relaxed).saturating_add(n), Ordering::Relaxed);
        drop(block);
        give(read, u64::from(n));
        give(written, u64::from(wrote));
        status
    }
}

unsafe extern "system" fn commit(_this: *mut c_void, _flags: u32) -> i32 {
    S_OK
}

unsafe extern "system" fn revert(_this: *mut c_void) -> i32 {
    S_OK
}

/// LockRegion and UnlockRegion: this kind of stream has no locks.
unsafe extern "system" fn lock_region(_this: *mut c_void, _at: u64, _n: u64, _kind: u32) -> i32 {
    STG_E_INVALIDFUNCTION
}

/// Stat: the kind and the size; the stream has no name in any case.
unsafe extern "system" fn stat(this: *mut c_void, out: *mut Stat, _flags: u32) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers.
    unsafe {
        let size = u64::from(stream(this).memory.block.lock().size);
        out.write(Stat { kind: STGTY_STREAM, size, ..Stat::default() });
    }
    S_OK
}

unsafe extern "system" fn clone(this: *mut c_void, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointers.
    unsafe {
        let s = stream(this);
        out.write(new(s.memory.clone(), s.at.load(Ordering::Relaxed)));
    }
    S_OK
}

/// CreateStreamOnHGlobal.
///
/// # Safety
/// `handle` is 0 or a block of global memory, which belongs to the stream if
/// `free_at_end`; `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateStreamOnHGlobal(handle: usize, free_at_end: i32, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: plain calls, and the caller's pointer.
    unsafe {
        let handle = if handle != 0 { handle } else { GlobalAlloc(GMEM_MOVEABLE | GMEM_SHARE, 0) };
        if handle == 0 {
            return E_OUTOFMEMORY;
        }
        let size = u32::try_from(GlobalSize(handle)).unwrap_or(u32::MAX);
        out.write(new(Arc::new(Memory { block: Lock::new(Block { handle, size }), free_at_end: free_at_end != 0 }), 0));
    }
    S_OK
}

/// GetHGlobalFromStream: only for the streams made here.
///
/// # Safety
/// `s` is null or an IStream; `out` is null or takes a handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetHGlobalFromStream(s: *mut c_void, out: *mut usize) -> i32 {
    // SAFETY: the caller's pointers; every interface pointer points to a
    // pointer to its table.
    unsafe {
        if s.is_null() || out.is_null() || s.cast::<*const StreamTable>().read() != &raw const TABLE {
            return E_INVALIDARG;
        }
        out.write(stream(s).memory.block.lock().handle);
    }
    S_OK
}
