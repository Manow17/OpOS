//! What ole32 uses from the other DLLs, its lock and its HRESULTs.

use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::mem::ManuallyDrop;
use core::ops::{Deref, DerefMut};
use core::ptr::{NonNull, null_mut};
use opos_com::{Face, Guid, Unknown};

pub use opos_com::hresult::*;

pub const CO_S_NOTALLINTERFACES: i32 = 0x0008_0012;
pub const CO_E_NOT_SUPPORTED: i32 = 0x8000_4021_u32 as i32;
pub const RPC_E_DISCONNECTED: i32 = 0x8001_0108_u32 as i32;
pub const RPC_E_WRONG_THREAD: i32 = 0x8001_010E_u32 as i32;
pub const RPC_S_CALLPENDING: i32 = 0x8001_0115_u32 as i32;
pub const RPC_E_CALL_COMPLETE: i32 = 0x8001_0117_u32 as i32;
pub const RPC_E_TOO_LATE: i32 = 0x8001_0119_u32 as i32;
pub const RPC_E_INVALID_OBJREF: i32 = 0x8001_011D_u32 as i32;
pub const RPC_E_NO_CONTEXT: i32 = 0x8001_011E_u32 as i32;
pub const RPC_E_NO_SYNC: i32 = 0x8001_0120_u32 as i32;
pub const CO_E_CANCEL_DISABLED: i32 = 0x8001_0140_u32 as i32;
pub const DISP_E_BADVARTYPE: i32 = 0x8002_0008_u32 as i32;
pub const TYPE_E_CANTLOADLIBRARY: i32 = 0x8002_9C4A_u32 as i32;
pub const STG_E_INVALIDFUNCTION: i32 = 0x8003_0001_u32 as i32;
pub const STG_E_INSUFFICIENTMEMORY: i32 = 0x8003_0008_u32 as i32;
pub const STG_E_INVALIDPOINTER: i32 = 0x8003_0009_u32 as i32;
pub const STG_E_SEEKERROR: i32 = 0x8003_0019_u32 as i32;
pub const STG_E_WRITEFAULT: i32 = 0x8003_001D_u32 as i32;
pub const STG_E_READFAULT: i32 = 0x8003_001E_u32 as i32;
pub const STG_E_INVALIDPARAMETER: i32 = 0x8003_0057_u32 as i32;
pub const REGDB_E_READREGDB: i32 = 0x8004_0150_u32 as i32;
pub const REGDB_E_WRITEREGDB: i32 = 0x8004_0151_u32 as i32;
pub const REGDB_E_INVALIDVALUE: i32 = 0x8004_0153_u32 as i32;
pub const REGDB_E_IIDNOTREG: i32 = 0x8004_0155_u32 as i32;
pub const REGDB_E_BADTHREADINGMODEL: i32 = 0x8004_0156_u32 as i32;
pub const CO_E_CLASSSTRING: i32 = 0x8004_01F3_u32 as i32;
pub const CO_E_IIDSTRING: i32 = 0x8004_01F4_u32 as i32;
pub const CO_E_OBJNOTREG: i32 = 0x8004_01FB_u32 as i32;
pub const CO_E_OBJNOTCONNECTED: i32 = 0x8004_01FD_u32 as i32;
pub const RPC_S_INVALID_BOUND: i32 = 0x8007_06C6_u32 as i32;
pub const OR_E_INVALID_OXID: i32 = 0x8007_0776_u32 as i32; // HRESULT_FROM_WIN32(OR_INVALID_OXID)

/// HRESULT_FROM_WIN32.
pub const fn from_win32(e: u32) -> i32 {
    if e as i32 <= 0 { e as i32 } else { (e & 0xFFFF | 0x8007_0000) as i32 }
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetLastError() -> u32;
    pub fn SetLastError(e: u32);
    pub fn GetCurrentThreadId() -> u32;
    pub fn TlsAlloc() -> u32;
    pub fn TlsGetValue(slot: u32) -> usize;
    pub fn TlsSetValue(slot: u32, value: usize) -> i32;
    pub fn AcquireSRWLockExclusive(lock: *mut usize);
    pub fn ReleaseSRWLockExclusive(lock: *mut usize);
    pub fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
    pub fn FreeLibrary(module: usize) -> i32;
    pub fn GetProcAddress(module: usize, name: *const u8) -> usize;
    pub fn GetTickCount64() -> u64;
    pub fn GetModuleHandleW(name: *const u16) -> usize;
    pub fn GetCurrentProcessId() -> u32;
    pub fn CreateThread(security: usize, stack: usize, start: unsafe extern "system" fn(*mut c_void) -> u32, arg: *mut c_void, flags: u32, id: *mut u32) -> usize;
    pub fn CloseHandle(handle: usize) -> i32;
    pub fn WaitForMultipleObjectsEx(count: u32, handles: *const usize, all: i32, ms: u32, alertable: i32) -> u32;
    pub fn GlobalAlloc(flags: u32, bytes: usize) -> usize;
    pub fn GlobalReAlloc(handle: usize, bytes: usize, flags: u32) -> usize;
    pub fn GlobalLock(handle: usize) -> usize;
    pub fn GlobalUnlock(handle: usize) -> i32;
    pub fn GlobalSize(handle: usize) -> usize;
    pub fn GlobalFree(handle: usize) -> usize;
    pub fn GetThreadLocale() -> u32;
    pub fn DeleteFileW(name: *const u16) -> i32;
    pub fn GetSystemTimeAsFileTime(out: *mut [u32; 2]);
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn RtlReAllocateHeap(heap: usize, flags: u32, p: *mut u8, size: usize) -> *mut u8;
    pub fn RtlSizeHeap(heap: usize, flags: u32, p: *const u8) -> usize;
    pub fn RtlValidateHeap(heap: usize, flags: u32, p: *const u8) -> u8;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn RegOpenKeyExW(key: usize, name: *const u16, options: u32, access: u32, out: *mut usize) -> u32;
    pub fn RegCloseKey(key: usize) -> u32;
    pub fn RegGetValueW(key: usize, sub: *const u16, name: *const u16, flags: u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32;
    /// RtlGenRandom.
    pub fn SystemFunction036(out: *mut core::ffi::c_void, size: u32) -> u8;
    pub fn RegCreateKeyExW(key: usize, name: *const u16, reserved: u32, class: *const u16, options: u32, access: u32, security: usize, out: *mut usize, made: *mut u32) -> u32;
    pub fn RegSetValueExW(key: usize, name: *const u16, reserved: u32, kind: u32, data: *const u8, size: u32) -> u32;
    pub fn RegDeleteKeyW(key: usize, name: *const u16) -> u32;
}

/// Data behind a lock. No program code (a class factory, a Release) may run
/// while it is held: it could come back here on the same thread.
pub struct Lock<T> {
    lock: UnsafeCell<usize>,
    data: UnsafeCell<T>,
}

// SAFETY: the data is reached only through a Guard, one at a time.
unsafe impl<T: Send> Sync for Lock<T> {}

pub struct Guard<'a, T>(&'a Lock<T>);

impl<T> Lock<T> {
    pub const fn new(data: T) -> Self {
        Self { lock: UnsafeCell::new(0), data: UnsafeCell::new(data) }
    }
    pub fn lock(&self) -> Guard<'_, T> {
        // SAFETY: an SRW lock that lives as long as `self`.
        unsafe { AcquireSRWLockExclusive(self.lock.get()) };
        Guard(self)
    }
}

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the lock is held.
        unsafe { &*self.0.data.get() }
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: the lock is held, and by this guard alone.
        unsafe { &mut *self.0.data.get() }
    }
}

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        // SAFETY: taken by `lock`.
        unsafe { ReleaseSRWLockExclusive(self.0.lock.get()) };
    }
}

/// The units of a NUL-terminated string (without the NUL).
///
/// # Safety
/// `p` is NUL-terminated and stays as it is while the slice is used.
pub unsafe fn wide<'a>(p: *const u16) -> &'a [u16] {
    let mut n = 0;
    // SAFETY: the caller's contract.
    unsafe {
        while *p.add(n) != 0 {
            n += 1;
        }
        core::slice::from_raw_parts(p, n)
    }
}

/// ASCII text as a NUL-terminated UTF-16 string.
pub fn wide_z(t: &str) -> Vec<u16> {
    t.bytes().map(u16::from).chain([0]).collect()
}

/// A reference to somebody's object, given back when dropped: never while a
/// `Lock` is held, unless the object is ole32's own.
pub struct Com(NonNull<c_void>);

// SAFETY: COM's rules, not Rust's, say which thread may call an object;
// marshal.rs keeps to them.
unsafe impl Send for Com {}
// SAFETY: as above.
unsafe impl Sync for Com {}

impl Com {
    /// Takes over a reference the caller has.
    ///
    /// # Safety
    /// `p` is null or an interface pointer with a reference to give away.
    pub unsafe fn own(p: *mut c_void) -> Option<Com> {
        NonNull::new(p).map(Com)
    }

    /// One more reference to a caller's object.
    ///
    /// # Safety
    /// `p` is null or an interface pointer.
    pub unsafe fn share(p: *mut c_void) -> Option<Com> {
        let p = NonNull::new(p)?;
        // SAFETY: the caller's contract.
        unsafe { ((*p.cast::<Face<Unknown>>().as_ptr()).table.add_ref)(p.as_ptr()) };
        Some(Com(p))
    }

    /// Another interface of a caller's object.
    ///
    /// # Safety
    /// `p` is an interface pointer.
    pub unsafe fn ask(p: *mut c_void, iid: &Guid) -> Result<Com, i32> {
        let mut out = null_mut();
        // SAFETY: the caller's contract.
        let status = unsafe { ((*p.cast::<Face<Unknown>>()).table.query)(p, iid, &mut out) };
        if status < 0 {
            return Err(status);
        }
        // SAFETY: what a QueryInterface that succeeds gives.
        unsafe { Com::own(out) }.ok_or(E_NOINTERFACE)
    }

    pub fn query(&self, iid: &Guid) -> Result<Com, i32> {
        // SAFETY: an interface pointer this holds a reference of.
        unsafe { Com::ask(self.raw(), iid) }
    }

    /// The interface's functions.
    ///
    /// # Safety
    /// The interface is one whose table is a `T`.
    pub unsafe fn table<T>(&self) -> &'static T {
        // SAFETY: the caller's contract; tables outlive their objects.
        unsafe { (*self.raw().cast::<Face<T>>()).table }
    }

    pub fn raw(&self) -> *mut c_void {
        self.0.as_ptr()
    }

    /// The reference goes to a caller.
    pub fn give(self) -> *mut c_void {
        ManuallyDrop::new(self).raw()
    }
}

impl Clone for Com {
    fn clone(&self) -> Com {
        // SAFETY: an interface pointer this holds a reference of; its own
        // AddRef makes the clone's.
        unsafe { (self.table::<Unknown>().add_ref)(self.raw()) };
        Com(self.0)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: the reference this holds.
        unsafe { (self.table::<Unknown>().release)(self.raw()) };
    }
}
