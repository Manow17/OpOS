//! What dbghelp calls (kernel32, ntdll), the errors, the lock.

use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};

/// MODULEINFO.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ModuleInfo {
    pub base: usize,
    pub size: u32,
    pub entry: usize,
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn SetLastError(e: u32);
    pub fn GetLastError() -> u32;
    fn ReadProcessMemory(process: usize, base: usize, to: *mut u8, size: usize, read: *mut usize) -> i32;
    fn K32EnumProcessModules(process: usize, to: *mut usize, size: u32, needed: *mut u32) -> i32;
    fn K32GetModuleInformation(process: usize, module: usize, to: *mut ModuleInfo, size: u32) -> i32;
    fn K32GetModuleFileNameExW(process: usize, module: usize, to: *mut u16, size: u32) -> u32;
    pub fn CreateDirectoryW(path: *const u16, security: usize) -> i32;
    fn CreateFileW(path: *const u16, access: u32, share: u32, security: usize, how: u32, flags: u32, template: usize) -> usize;
    fn GetFileSizeEx(file: usize, size: *mut i64) -> i32;
    fn SetFilePointerEx(file: usize, to: i64, was: *mut i64, from: u32) -> i32;
    fn ReadFile(file: usize, to: *mut u8, size: u32, read: *mut u32, overlapped: usize) -> i32;
    fn CloseHandle(handle: usize) -> i32;
    fn AcquireSRWLockExclusive(lock: *mut usize);
    fn ReleaseSRWLockExclusive(lock: *mut usize);
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn RtlLookupFunctionEntry(pc: u64, base: *mut u64, history: usize) -> usize;
}

/// GetCurrentProcess().
pub const THIS_PROCESS: usize = usize::MAX;

pub const ERROR_PATH_NOT_FOUND: u32 = 3;
pub const ERROR_INVALID_HANDLE: u32 = 6;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_MOD_NOT_FOUND: u32 = 126;
pub const ERROR_BAD_EXE_FORMAT: u32 = 193;
pub const ERROR_INVALID_ADDRESS: u32 = 487;

/// Sets the last error.
pub fn set_error(e: u32) {
    // SAFETY: a plain call.
    unsafe { SetLastError(e) };
}

/// 1, or 0 with the error as the last one.
pub fn status(result: Result<(), u32>) -> i32 {
    match result {
        Ok(()) => 1,
        Err(e) => {
            set_error(e);
            0
        }
    }
}

/// Fills `to` from a process's memory, or not at all.
pub fn read(process: usize, at: u64, to: &mut [u8]) -> Option<()> {
    let mut n = 0;
    // SAFETY: the kernel checks the process and its addresses; `to` is ours.
    let ok = unsafe { ReadProcessMemory(process, at as usize, to.as_mut_ptr(), to.len(), &mut n) };
    (ok != 0 && n == to.len()).then_some(())
}

/// The process's modules, the program first.
pub fn modules(process: usize) -> Vec<ModuleInfo> {
    const SLOTS: usize = 1024;
    let mut bases = alloc::vec![0_usize; SLOTS];
    let mut needed = 0;
    let size = size_of::<usize>();
    // SAFETY: the buffers with their sizes.
    unsafe {
        if K32EnumProcessModules(process, bases.as_mut_ptr(), (SLOTS * size) as u32, &mut needed) == 0 {
            return Vec::new();
        }
        bases.truncate(needed as usize / size);
        let info = |&base: &usize| {
            let mut info = ModuleInfo::default();
            (K32GetModuleInformation(process, base, &mut info, size_of::<ModuleInfo>() as u32) != 0).then_some(info)
        };
        bases.iter().filter_map(info).collect()
    }
}

/// The path of a process's module.
pub fn module_path(process: usize, base: usize) -> Vec<u16> {
    let mut path = alloc::vec![0_u16; 1024];
    // SAFETY: the buffer with its size.
    let n = unsafe { K32GetModuleFileNameExW(process, base, path.as_mut_ptr(), path.len() as u32) };
    path.truncate(n as usize);
    path
}

/// All of a file, given open or by its path.
pub fn file(open: usize, path: &[u16]) -> Option<Vec<u8>> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    let path = opos_shelltext::zero_ended(path);
    // SAFETY: a NUL-terminated path; the buffer with its size; only what was
    // opened here is closed.
    unsafe {
        let file = if open != 0 { open } else { CreateFileW(path.as_ptr(), GENERIC_READ, SHARE_ALL, 0, OPEN_EXISTING, 0, 0) };
        if file == usize::MAX {
            return None;
        }
        let bytes = read_file(file);
        if open == 0 {
            CloseHandle(file);
        }
        bytes
    }
}

/// # Safety
/// `file` is a file's handle.
unsafe fn read_file(file: usize) -> Option<Vec<u8>> {
    let (mut size, mut n) = (0, 0);
    // SAFETY: the caller's word; the buffer with its size.
    unsafe {
        if GetFileSizeEx(file, &mut size) == 0 || SetFilePointerEx(file, 0, core::ptr::null_mut(), 0) == 0 {
            return None;
        }
        let mut bytes = alloc::vec![0_u8; usize::try_from(u32::try_from(size).ok()?).ok()?];
        let ok = ReadFile(file, bytes.as_mut_ptr(), bytes.len() as u32, &mut n, 0);
        (ok != 0 && n as usize == bytes.len()).then_some(bytes)
    }
}

/// Data behind a lock. No program code may run while it is held: it could
/// come back here on the same thread.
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
