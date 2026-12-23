//! What winmm calls in the system's other DLLs, and small helpers around
//! it. kernel32 is imported; user32 and advapi32 are loaded on first use,
//! so that a console program that only asks for the time does not get them.

use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicUsize, Ordering};

pub type ThreadProc = unsafe extern "system" fn(usize) -> u32;

pub const DLL_PROCESS_ATTACH: u32 = 1;
pub const INFINITE: u32 = u32::MAX;
pub const WAIT_OBJECT_0: u32 = 0;
pub const WAIT_TIMEOUT: u32 = 258;
pub const INVALID_HANDLE_VALUE: usize = usize::MAX;
pub const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;
pub const CP_ACP: u32 = 0;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn SetLastError(e: u32);
    pub fn GlobalAlloc(flags: u32, bytes: usize) -> usize;
    pub fn GlobalReAlloc(h: usize, bytes: usize, flags: u32) -> usize;
    pub fn GlobalFree(h: usize) -> usize;
    pub fn DisableThreadLibraryCalls(module: usize) -> i32;
    pub fn LoadLibraryW(name: *const u16) -> usize;
    pub fn GetModuleHandleExW(flags: u32, name: *const u16, module: *mut usize) -> i32;
    pub fn GetProcAddress(module: usize, name: *const u8) -> usize;
    pub fn GetModuleFileNameW(module: usize, buf: *mut u16, size: u32) -> u32;
    pub fn GetEnvironmentVariableW(name: *const u16, buf: *mut u16, size: u32) -> u32;
    pub fn CreateThread(sa: usize, stack: usize, start: ThreadProc, parameter: usize, flags: u32, id: *mut u32) -> usize;
    pub fn GetCurrentThread() -> usize;
    pub fn GetCurrentThreadId() -> u32;
    pub fn SetThreadPriority(thread: usize, priority: i32) -> i32;
    pub fn CreateEventW(sa: usize, manual: i32, set: i32, name: *const u16) -> usize;
    pub fn SetEvent(h: usize) -> i32;
    pub fn ResetEvent(h: usize) -> i32;
    pub fn PulseEvent(h: usize) -> i32;
    pub fn CreateWaitableTimerExW(sa: usize, name: *const u16, flags: u32, access: u32) -> usize;
    pub fn SetWaitableTimer(h: usize, due: *const i64, period: i32, routine: usize, argument: usize, resume: i32) -> i32;
    pub fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    pub fn WaitForMultipleObjects(count: u32, h: *const usize, all: i32, ms: u32) -> u32;
    pub fn GetCurrentProcess() -> usize;
    pub fn DuplicateHandle(from: usize, h: usize, to: usize, out: *mut usize, access: u32, inherit: i32, options: u32) -> i32;
    pub fn CloseHandle(h: usize) -> i32;
    pub fn Sleep(ms: u32);
    pub fn QueryPerformanceCounter(counter: *mut i64) -> i32;
    pub fn QueryPerformanceFrequency(frequency: *mut i64) -> i32;
    pub fn AcquireSRWLockExclusive(l: *mut usize);
    pub fn ReleaseSRWLockExclusive(l: *mut usize);
    pub fn CreateFileW(name: *const u16, access: u32, share: u32, sa: usize, how: u32, flags: u32, template: usize) -> usize;
    pub fn ReadFile(h: usize, buf: *mut u8, bytes: u32, done: *mut u32, overlapped: usize) -> i32;
    pub fn WriteFile(h: usize, buf: *const u8, bytes: u32, done: *mut u32, overlapped: usize) -> i32;
    pub fn SetFilePointer(h: usize, distance: i32, high: *mut i32, from: u32) -> u32;
    pub fn GetFileSizeEx(h: usize, size: *mut i64) -> i32;
    pub fn DeleteFileW(name: *const u16) -> i32;
    pub fn MoveFileW(from: *const u16, to: *const u16) -> i32;
    pub fn GetFullPathNameW(name: *const u16, size: u32, buf: *mut u16, file: *mut *mut u16) -> u32;
    pub fn GetTempPathW(size: u32, buf: *mut u16) -> u32;
    pub fn GetTempFileNameW(dir: *const u16, prefix: *const u16, unique: u32, out: *mut u16) -> u32;
    pub fn GetFileAttributesW(name: *const u16) -> u32;
    pub fn FindResourceW(module: usize, name: usize, ty: usize) -> usize;
    pub fn FindResourceA(module: usize, name: usize, ty: usize) -> usize;
    pub fn SizeofResource(module: usize, entry: usize) -> u32;
    pub fn LoadResource(module: usize, entry: usize) -> usize;
    pub fn LockResource(data: usize) -> *const u8;
    pub fn LCMapStringW(locale: u32, flags: u32, src: *const u16, len: i32, dst: *mut u16, size: i32) -> i32;
    pub fn MultiByteToWideChar(cp: u32, flags: u32, src: *const u8, len: i32, dst: *mut u16, size: i32) -> i32;
    pub fn WideCharToMultiByte(cp: u32, flags: u32, src: *const u16, len: i32, dst: *mut u8, size: i32, default: *const u8, used: *mut i32) -> i32;
}

/// A value behind a slim lock (not to be taken twice by a thread; never
/// held while a program's callback runs).
pub struct Lock<T> {
    raw: UnsafeCell<usize>,
    value: UnsafeCell<T>,
}

// SAFETY: the value is reached only with the lock held.
unsafe impl<T: Send> Sync for Lock<T> {}

pub struct Guard<'a, T>(&'a Lock<T>);

impl<T> Lock<T> {
    pub const fn new(value: T) -> Self {
        Self { raw: UnsafeCell::new(0), value: UnsafeCell::new(value) }
    }
    pub fn lock(&self) -> Guard<'_, T> {
        // SAFETY: an SRW lock of ours, zero-initialised.
        unsafe { AcquireSRWLockExclusive(self.raw.get()) };
        Guard(self)
    }
}

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the lock is held.
        unsafe { &*self.0.value.get() }
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: the lock is held, for this guard alone.
        unsafe { &mut *self.0.value.get() }
    }
}

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        // SAFETY: held by this guard.
        unsafe { ReleaseSRWLockExclusive(self.0.raw.get()) };
    }
}

// ------------------------------------------------- user32, advapi32 ----

/// A function of a DLL that is loaded when it is first needed.
struct Late {
    dll: &'static [u16],
    name: &'static [u8],
    address: AtomicUsize,
}

impl Late {
    const fn new(dll: &'static [u16], name: &'static [u8]) -> Self {
        Self { dll, name, address: AtomicUsize::new(0) }
    }
    /// Its address; 0 when the DLL or the function is missing.
    fn get(&self) -> usize {
        let known = self.address.load(Ordering::Acquire);
        if known != 0 {
            return known;
        }
        // SAFETY: zero-terminated names.
        let found = unsafe {
            match LoadLibraryW(self.dll.as_ptr()) {
                0 => 0,
                module => GetProcAddress(module, self.name.as_ptr()),
            }
        };
        self.address.store(found, Ordering::Release);
        found
    }
}

const fn ascii<const N: usize>(text: &[u8; N]) -> [u16; N] {
    let mut out = [0; N];
    let mut i = 0;
    while i < N {
        out[i] = text[i] as u16;
        i += 1;
    }
    out
}

static USER32: [u16; 11] = ascii(b"user32.dll\0");
static ADVAPI32: [u16; 13] = ascii(b"advapi32.dll\0");

/// PostMessageW; false when it fails.
pub fn post_message(window: usize, message: u32, wp: usize, lp: isize) -> bool {
    static F: Late = Late::new(&USER32, b"PostMessageW\0");
    let f = F.get();
    if f == 0 {
        return false;
    }
    // SAFETY: PostMessageW's own signature.
    let f: unsafe extern "system" fn(usize, u32, usize, isize) -> i32 = unsafe { core::mem::transmute(f) };
    // SAFETY: the window manager checks the handle.
    unsafe { f(window, message, wp, lp) != 0 }
}

/// PostThreadMessageW; false when it fails.
pub fn post_thread_message(thread: u32, message: u32, wp: usize, lp: isize) -> bool {
    static F: Late = Late::new(&USER32, b"PostThreadMessageW\0");
    let f = F.get();
    if f == 0 {
        return false;
    }
    // SAFETY: PostThreadMessageW's own signature.
    let f: unsafe extern "system" fn(u32, u32, usize, isize) -> i32 = unsafe { core::mem::transmute(f) };
    // SAFETY: the window manager checks the thread.
    unsafe { f(thread, message, wp, lp) != 0 }
}

/// GetMessageW until a message of that number has come to this thread.
pub fn wait_message(message: u32) {
    static F: Late = Late::new(&USER32, b"GetMessageW\0");
    let f = F.get();
    if f == 0 {
        return;
    }
    // SAFETY: GetMessageW's own signature.
    let f: unsafe extern "system" fn(*mut [usize; 6], usize, u32, u32) -> i32 = unsafe { core::mem::transmute(f) };
    let mut out = [0usize; 6];
    // SAFETY: room for a MSG, 48 bytes.
    unsafe { f(&mut out, 0, message, message) };
}

/// IsWindow.
pub fn is_window(window: usize) -> bool {
    static F: Late = Late::new(&USER32, b"IsWindow\0");
    let f = F.get();
    if f == 0 {
        return false;
    }
    // SAFETY: IsWindow's own signature.
    let f: unsafe extern "system" fn(usize) -> i32 = unsafe { core::mem::transmute(f) };
    // SAFETY: the window manager checks the handle.
    unsafe { f(window) != 0 }
}

/// A string (REG_SZ or REG_EXPAND_SZ, expanded) of HKCU; `None` when it is
/// missing. `key` without zeros; `value` empty for the key's default.
pub fn user_string(key: &[u16], value: &[u16]) -> Option<Vec<u16>> {
    const HKEY_CURRENT_USER: usize = 0x8000_0001;
    const RRF_RT_REG_SZ: u32 = 2; // expandable strings come expanded
    static F: Late = Late::new(&ADVAPI32, b"RegGetValueW\0");
    let f = F.get();
    if f == 0 {
        return None;
    }
    // SAFETY: RegGetValueW's own signature.
    let f: unsafe extern "system" fn(usize, *const u16, *const u16, u32, *mut u32, *mut u8, *mut u32) -> u32 = unsafe { core::mem::transmute(f) };
    let (key, value) = (zero_ended(key), zero_ended(value));
    let mut text = alloc::vec![0u16; 1024];
    let mut bytes = 2 * text.len() as u32;
    // SAFETY: zero-terminated names, a buffer of `bytes` bytes.
    let e = unsafe { f(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, core::ptr::null_mut(), text.as_mut_ptr().cast(), &mut bytes) };
    if e != 0 {
        return None;
    }
    let n = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    text.truncate(n);
    Some(text)
}

// ------------------------------------------------------------ text ----

/// `text` with a zero after it.
pub fn zero_ended(text: &[u16]) -> Vec<u16> {
    let mut v = Vec::with_capacity(text.len() + 1);
    v.extend_from_slice(text);
    v.push(0);
    v
}

/// The characters before a string's zero.
///
/// # Safety
/// `p` is null or points to a zero-terminated string.
pub unsafe fn wide<'a>(p: *const u16) -> &'a [u16] {
    if p.is_null() {
        return &[];
    }
    let mut n = 0;
    // SAFETY: up to its zero, by the caller's promise.
    unsafe {
        while *p.add(n) != 0 {
            n += 1;
        }
        core::slice::from_raw_parts(p, n)
    }
}

/// An ANSI string as UTF-16, with a zero after it.
///
/// # Safety
/// `p` is null or points to a zero-terminated string.
pub unsafe fn widen(p: *const u8) -> Vec<u16> {
    if p.is_null() {
        return alloc::vec![0];
    }
    // SAFETY: the string's own length is asked for first, zero included.
    unsafe {
        let n = MultiByteToWideChar(CP_ACP, 0, p, -1, core::ptr::null_mut(), 0).max(1);
        let mut v = alloc::vec![0u16; n as usize];
        MultiByteToWideChar(CP_ACP, 0, p, -1, v.as_mut_ptr(), n);
        v
    }
}

/// UTF-16 text (without a zero) in the ANSI code page, with a zero.
pub fn narrow(text: &[u16]) -> Vec<u8> {
    let text = zero_ended(text);
    // SAFETY: as in `widen`, the other way round.
    unsafe {
        let n = WideCharToMultiByte(CP_ACP, 0, text.as_ptr(), -1, core::ptr::null_mut(), 0, core::ptr::null(), core::ptr::null_mut()).max(1);
        let mut v = alloc::vec![0u8; n as usize];
        WideCharToMultiByte(CP_ACP, 0, text.as_ptr(), -1, v.as_mut_ptr(), n, core::ptr::null(), core::ptr::null_mut());
        v
    }
}

/// Now, in units of 100 ns (QueryPerformanceCounter's).
pub fn now() -> u64 {
    let (mut c, mut f) = (0i64, 0i64);
    // SAFETY: valid out pointers.
    unsafe {
        QueryPerformanceCounter(&mut c);
        QueryPerformanceFrequency(&mut f);
    }
    (c as u128 * 10_000_000 / f.max(1) as u128) as u64
}
