//! What user32 calls: win32u's window-manager services, kernel32, and
//! helpers for statuses, last errors and strings.

use alloc::vec::Vec;
use opos_winabi::user as abi;

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn NtUserRegisterClass(info: usize, name: usize, len: usize, out: usize) -> i32;
    pub fn NtUserUnregisterClass(name: usize, len: usize, instance: usize) -> i32;
    pub fn NtUserGetClassInfo(name: usize, len: usize, instance: usize, out: usize) -> i32;
    pub fn NtUserClassLong(hwnd: usize, index: usize, value: usize, flags: usize, out: usize) -> i32;
    pub fn NtUserGetClassName(hwnd: usize, buffer: usize, capacity: usize, out: usize) -> i32;
    pub fn NtUserCreateWindow(params: usize) -> i32;
    pub fn NtUserDestroyWindow(hwnd: usize, stage: usize, buffer: usize, capacity: usize, out: usize) -> i32;
    pub fn NtUserQueryWindow(hwnd: usize, out: usize, len: usize) -> i32;
    pub fn NtUserWindowLong(hwnd: usize, index: usize, value: usize, flags: usize, out: usize) -> i32;
    pub fn NtUserGetWindow(hwnd: usize, command: usize, argument: usize, out: usize) -> i32;
    pub fn NtUserListWindows(parent: usize, thread: usize, flags: usize, buffer: usize, capacity: usize, out: usize) -> i32;
    pub fn NtUserFindWindow(parent: usize, after: usize, class: usize, class_len: usize, title: usize, title_len: usize, out: usize) -> i32;
    pub fn NtUserWindowText(hwnd: usize, op: usize, buffer: usize, len: usize, out: usize) -> i32;
    pub fn NtUserProp(hwnd: usize, op: usize, key: usize, data: usize, capacity: usize, out: usize) -> i32;
    pub fn NtUserSetWindowPos(hwnd: usize, window: usize, client: usize, after: usize, flags: usize) -> i32;
    pub fn NtUserTimer(op: usize, hwnd: usize, id: usize, elapse: usize, proc_: usize, out: usize) -> i32;
    pub fn NtUserPostMessage(hwnd: usize, msg: usize, wparam: usize, lparam: usize, flags: usize) -> i32;
    pub fn NtUserSendMessage(call: usize) -> i32;
    pub fn NtUserPeekMessage(call: usize) -> i32;
    pub fn NtUserReplyMessage(result: usize, data: usize, len: usize, flags: usize) -> i32;
    pub fn NtUserQueueInfo(query: usize, argument: usize, out: usize) -> i32;
    pub fn NtUserMsgWaitForMultipleObjects(count: usize, handles: usize, timeout: usize, mask: usize, flags: usize) -> i32;
    pub fn NtUserAtom(table: usize, op: usize, name: usize, len: usize, buffer: usize, out: usize) -> i32;
    pub fn NtUserSetParent(hwnd: usize, parent: usize, out: usize) -> i32;
    pub fn NtUserSurfaceDamage(hwnd: usize, rects: usize, count: usize) -> i32;
    pub fn NtUserGetDCInfo(hwnd: usize, flags: usize, info: usize, rects: usize, capacity: usize) -> i32;
    pub fn NtUserUpdate(hwnd: usize, op: usize, rects: usize, count: usize, flags: usize, out: usize) -> i32;
    pub fn NtUserActivation(op: usize, hwnd: usize, out: usize) -> i32;
    pub fn NtUserInput(op: usize, a: usize, b: usize, c: usize, out: usize) -> i32;
    pub fn NtUserSendInput(count: usize, inputs: usize, size: usize, out: usize) -> i32;
    pub fn NtUserFrameState(hwnd: usize, mask: usize, value: usize, out: usize) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn SetLastError(e: u32);
    pub fn GetLastError() -> u32;
    pub fn GetCurrentThreadId() -> u32;
    pub fn GetCurrentProcessId() -> u32;
    pub fn GetStdHandle(which: u32) -> usize;
    pub fn GetTickCount() -> u32;
    pub fn TlsAlloc() -> u32;
    pub fn TlsGetValue2(index: u32) -> usize;
    pub fn TlsSetValue(index: u32, value: usize) -> i32;
}

pub const ERROR_ACCESS_DENIED: u32 = 5;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
pub const ERROR_INVALID_WINDOW_HANDLE: u32 = 1400;
pub const ERROR_INVALID_INDEX: u32 = 1413;
pub const ERROR_TIMEOUT: u32 = 1460;
pub const ERROR_CLASS_DOES_NOT_EXIST: u32 = 1411;

const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
const STATUS_NO_MEMORY: i32 = 0xC000_0017u32 as i32;
const STATUS_ACCESS_VIOLATION: i32 = 0xC000_0005u32 as i32;
pub const STATUS_TOO_SMALL: i32 = STATUS_BUFFER_TOO_SMALL;

/// Sets the last error a failed status stands for.
pub fn fail(s: i32) {
    let e = match abi::error_of(s) {
        Some(e) => e,
        None => match s {
            STATUS_INVALID_PARAMETER | STATUS_BUFFER_TOO_SMALL => ERROR_INVALID_PARAMETER,
            STATUS_NO_MEMORY => ERROR_NOT_ENOUGH_MEMORY,
            STATUS_ACCESS_VIOLATION => 998, // ERROR_NOACCESS
            _ => 317,                       // ERROR_MR_MID_NOT_FOUND
        },
    };
    // SAFETY: a plain call.
    unsafe { SetLastError(e) };
}

pub fn set_error(e: u32) {
    // SAFETY: a plain call.
    unsafe { SetLastError(e) };
}

/// Ok for a success status; else the last error is set.
pub fn check(s: i32) -> Result<(), ()> {
    if s < 0 {
        fail(s);
        Err(())
    } else {
        Ok(())
    }
}

/// Window information, or the last error set.
pub fn query(hwnd: usize) -> Option<abi::WindowInfo> {
    let mut info = abi::WindowInfo::default();
    // SAFETY: a valid out structure.
    let s = unsafe { NtUserQueryWindow(hwnd, &mut info as *mut _ as usize, size_of::<abi::WindowInfo>()) };
    check(s).ok().map(|_| info)
}

pub fn current_tid() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetCurrentThreadId() }
}

// ----------------------------------------------------------- strings ----

pub const CP: u32 = opos_rtl::nls::ANSI;

/// A NUL-terminated UTF-16 string.
///
/// # Safety
/// `p` is null or points at a terminated string.
pub unsafe fn wide_z<'a>(p: *const u16) -> &'a [u16] {
    if p.is_null() {
        return &[];
    }
    let mut n = 0;
    // SAFETY: the caller's terminated string.
    while unsafe { p.add(n).read() } != 0 {
        n += 1;
    }
    // SAFETY: `n` units.
    unsafe { core::slice::from_raw_parts(p, n) }
}

/// A NUL-terminated byte string.
///
/// # Safety
/// `p` is null or points at a terminated string.
pub unsafe fn bytes_z<'a>(p: *const u8) -> &'a [u8] {
    if p.is_null() {
        return &[];
    }
    let mut n = 0;
    // SAFETY: the caller's terminated string.
    while unsafe { p.add(n).read() } != 0 {
        n += 1;
    }
    // SAFETY: `n` bytes.
    unsafe { core::slice::from_raw_parts(p, n) }
}

/// ANSI bytes to UTF-16.
pub fn to_wide(b: &[u8]) -> Vec<u16> {
    let mut v = Vec::with_capacity(b.len());
    let _ = opos_rtl::nls::decode(CP, b, 0, |c| v.push(c));
    v
}

/// UTF-16 to ANSI bytes ('?' for what the code page lacks).
pub fn to_ansi(w: &[u16]) -> Vec<u8> {
    let mut v = Vec::with_capacity(w.len());
    let _ = opos_rtl::nls::encode(CP, w, 0, Some(b'?'), |c| v.push(c));
    v
}

/// With a terminating NUL.
pub fn to_wide_z(b: &[u8]) -> Vec<u16> {
    let mut v = to_wide(b);
    v.push(0);
    v
}

pub fn to_ansi_z(w: &[u16]) -> Vec<u8> {
    let mut v = to_ansi(w);
    v.push(0);
    v
}

/// A string-or-atom argument (class names, property names): the units
/// to pass, or the atom.
pub enum NameArg {
    Atom(usize),
    Text(Vec<u16>),
}

impl NameArg {
    /// # Safety
    /// `p` is an atom (below 0x10000), null, or a terminated string of the
    /// kind `ansi` says.
    pub unsafe fn new(p: usize, ansi: bool) -> Self {
        if p < 0x10000 {
            return NameArg::Atom(p);
        }
        // SAFETY: the caller's string.
        unsafe {
            if ansi { NameArg::Text(to_wide(bytes_z(p as *const u8))) } else { NameArg::Text(wide_z(p as *const u16).to_vec()) }
        }
    }

    /// (pointer or atom, length) for the kernel.
    pub fn args(&self) -> (usize, usize) {
        match self {
            NameArg::Atom(a) => (*a, 0),
            NameArg::Text(t) => (t.as_ptr() as usize, t.len()),
        }
    }
}

/// Copies `src` into a caller's buffer of `cap` units (cap - 1 at most and
/// a NUL); returns the units copied.
///
/// # Safety
/// `dst` has room for `cap` elements.
pub unsafe fn copy_out<T: Copy + Default>(dst: *mut T, cap: usize, src: &[T]) -> usize {
    if cap == 0 || dst.is_null() {
        return 0;
    }
    let n = src.len().min(cap - 1);
    // SAFETY: `n` + 1 <= `cap` elements.
    unsafe {
        core::ptr::copy_nonoverlapping(src.as_ptr(), dst, n);
        dst.add(n).write(T::default());
    }
    n
}

// ------------------------------------------------------------ a lock ----

/// A small spin lock for user32's own tables.
pub struct Lock<T> {
    held: core::sync::atomic::AtomicBool,
    data: core::cell::UnsafeCell<T>,
}

// SAFETY: access to `data` is serialised by `held`.
unsafe impl<T: Send> Sync for Lock<T> {}

impl<T> Lock<T> {
    pub const fn new(v: T) -> Self {
        Self { held: core::sync::atomic::AtomicBool::new(false), data: core::cell::UnsafeCell::new(v) }
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        use core::sync::atomic::Ordering;
        while self.held.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            core::hint::spin_loop();
        }
        // SAFETY: the lock is held.
        let r = f(unsafe { &mut *self.data.get() });
        self.held.store(false, Ordering::Release);
        r
    }
}
