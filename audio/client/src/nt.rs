//! What the library uses from ntdll and kernel32, with owners for what must
//! be closed.

use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::sync::atomic::AtomicU32;
use opos_winabi::plain::Plain;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreateFile(out: *mut usize, access: u32, oa: *const ObjectAttributes, iosb: *mut [u64; 2], size: usize, attributes: u32, share: u32, disposition: u32, options: u32, ea: *const u8, ea_len: u32) -> i32;
    fn NtDeviceIoControlFile(h: usize, event: usize, apc: usize, ctx: usize, iosb: *mut [u64; 2], code: u32, inp: *const u8, in_len: u32, out: *mut u8, out_len: u32) -> i32;
    fn NtMapViewOfSection(section: usize, process: usize, base: *mut *mut u8, zero_bits: usize, commit: usize, offset: *const i64, size: *mut usize, inherit: u32, kind: u32, protect: u32) -> i32;
    fn NtUnmapViewOfSection(process: usize, base: *mut u8) -> i32;
    fn NtDuplicateObject(from: usize, h: usize, to: usize, out: *mut usize, access: u32, attributes: u32, options: u32) -> i32;
    fn NtClose(h: usize) -> i32;
    fn RtlWaitOnAddress(at: *const c_void, compare: *const c_void, size: usize, timeout: *const i64) -> i32;
    fn RtlWakeAddressAll(at: *const c_void);
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateThread(sa: usize, stack: usize, start: unsafe extern "system" fn(*mut c_void) -> u32, param: *mut c_void, flags: u32, id: *mut u32) -> usize;
    fn CreateEventW(sa: usize, manual: i32, set: i32, name: *const u16) -> usize;
    fn CreateMutexW(sa: usize, owned: i32, name: *const u16) -> usize;
    fn ReleaseMutex(h: usize) -> i32;
    fn SetEvent(h: usize) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn QueryPerformanceCounter(out: *mut u64) -> i32;
    fn QueryPerformanceFrequency(out: *mut u64) -> i32;
    fn GetCurrentProcessId() -> u32;
    fn GetModuleFileNameW(module: usize, out: *mut u16, len: u32) -> u32;
}

/// The NTSTATUS values the library knows by name.
pub mod status {
    const fn error(code: u32) -> i32 {
        (0xC000_0000 | code) as i32
    }
    pub const INVALID_PARAMETER: i32 = error(0x0D);
    pub const NO_SUCH_DEVICE: i32 = error(0x0E);
    pub const NO_MEMORY: i32 = error(0x17);
    pub const OBJECT_NAME_NOT_FOUND: i32 = error(0x34);
    pub const OBJECT_PATH_NOT_FOUND: i32 = error(0x3A);
    pub const INSUFFICIENT_RESOURCES: i32 = error(0x9A);
    pub const INVALID_DEVICE_STATE: i32 = error(0x184);
    pub const NOT_FOUND: i32 = error(0x225);

    /// Whether opening a device failed because the system has none.
    pub fn no_device(e: i32) -> bool {
        matches!(e, NO_SUCH_DEVICE | OBJECT_NAME_NOT_FOUND | OBJECT_PATH_NOT_FOUND)
    }
}

pub const INFINITE: u32 = u32::MAX;
const THIS_PROCESS: usize = usize::MAX;

fn check(status: i32) -> Result<(), i32> {
    if status < 0 { Err(status) } else { Ok(()) }
}

/// OBJECT_ATTRIBUTES.
#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root: usize,
    name: *const UnicodeString,
    attributes: u32,
    security: usize,
    qos: usize,
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum: u16,
    buffer: *const u16,
}

/// A handle of ours, closed when dropped.
pub struct Handle(usize);

impl Handle {
    /// What a kernel32 call gave: 0 when it failed.
    fn from_win32(h: usize) -> Result<Handle, i32> {
        if h == 0 { Err(status::INSUFFICIENT_RESOURCES) } else { Ok(Handle(h)) }
    }

    /// Our own handle to the event `h`, which outlives the caller's.
    pub fn to_event(h: usize) -> Result<Handle, i32> {
        let mut own = 0;
        // SAFETY: a plain call; EVENT_MODIFY_STATE.
        check(unsafe { NtDuplicateObject(THIS_PROCESS, h, THIS_PROCESS, &mut own, 2, 0, 0) })?;
        Ok(Handle(own))
    }

    /// A new event that one wait resets.
    pub fn new_event() -> Result<Handle, i32> {
        // SAFETY: a plain call.
        Handle::from_win32(unsafe { CreateEventW(0, 0, 0, core::ptr::null()) })
    }

    /// Starts a thread.
    ///
    /// # Safety
    /// `start` may be called with `param` on another thread.
    pub unsafe fn thread(start: unsafe extern "system" fn(*mut c_void) -> u32, param: *mut c_void) -> Result<Handle, i32> {
        // SAFETY: the caller's word.
        Handle::from_win32(unsafe { CreateThread(0, 0, start, param, 0, core::ptr::null_mut()) })
    }

    #[cfg(test)]
    pub fn raw(&self) -> usize {
        self.0
    }

    pub fn set(&self) {
        // SAFETY: a plain call on our event.
        unsafe { SetEvent(self.0) };
    }

    /// Waits until the object is signalled, at most `ms`.
    pub fn wait(&self, ms: u32) {
        // SAFETY: a plain call on our handle.
        unsafe { WaitForSingleObject(self.0, ms) };
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: ours, and closed only here.
        unsafe { NtClose(self.0) };
    }
}

// ------------------------------------------------------------ devices ----

/// Opens one of the kernel's audio devices. The handle is not a
/// synchronous one, so that a call that waits holds up no other.
pub fn open(device: &str) -> Result<Handle, i32> {
    let path: Vec<u16> = device.encode_utf16().collect();
    let bytes = (path.len() * 2) as u16;
    let name = UnicodeString { length: bytes, maximum: bytes, buffer: path.as_ptr() };
    // OBJ_CASE_INSENSITIVE, not inherited.
    let oa = ObjectAttributes { length: size_of::<ObjectAttributes>() as u32, root: 0, name: &name, attributes: 0x40, security: 0, qos: 0 };
    let (mut h, mut iosb) = (0, [0; 2]);
    // GENERIC_READ | GENERIC_WRITE | SYNCHRONIZE, shared, FILE_OPEN.
    // SAFETY: our structures, alive during the call.
    check(unsafe { NtCreateFile(&mut h, 0xC010_0000, &oa, &mut iosb, 0, 0, 3, 1, 0, core::ptr::null(), 0) })?;
    Ok(Handle(h))
}

/// A control code of the audio devices, which always completes in the call;
/// the lengths are exactly the structures'.
pub fn control(h: &Handle, code: u32, inp: &[u8], out: &mut [u8]) -> Result<(), i32> {
    let mut iosb = [0; 2];
    // SAFETY: our buffers, with their lengths.
    check(unsafe { NtDeviceIoControlFile(h.0, 0, 0, 0, &mut iosb, code, inp.as_ptr(), inp.len() as u32, out.as_mut_ptr(), out.len() as u32) })
}

/// A control code answered with one structure.
pub fn ask<O: Plain>(h: &Handle, code: u32, inp: &[u8]) -> Result<O, i32> {
    let mut out = O::zeroed();
    control(h, code, inp, out.as_bytes_mut())?;
    Ok(out)
}

/// A view of a whole section, unmapped when dropped.
pub struct Mapped {
    pub base: *mut u8,
    pub bytes: usize,
}

// SAFETY: an address and a length; the memory is any thread's.
unsafe impl Send for Mapped {}
// SAFETY: as above.
unsafe impl Sync for Mapped {}

impl Mapped {
    /// Maps the section whose handle a device gave, and closes the handle.
    pub fn new(section: u64) -> Result<Mapped, i32> {
        let section = Handle(section as usize);
        let mut m = Mapped { base: core::ptr::null_mut(), bytes: 0 };
        // SAFETY: a new view at an address the kernel chooses; ViewUnmap,
        // PAGE_READWRITE.
        let s = unsafe { NtMapViewOfSection(section.0, THIS_PROCESS, &mut m.base, 0, 0, core::ptr::null(), &mut m.bytes, 2, 0, 4) };
        if s < 0 {
            core::mem::forget(m); // nothing to unmap
            return Err(s);
        }
        Ok(m)
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: our view, which nobody uses any more.
        unsafe { NtUnmapViewOfSection(THIS_PROCESS, self.base) };
    }
}

// ------------------------------------------------------- the stand-in ----

/// QueryPerformanceCounter in units of 100 ns.
pub fn now() -> u64 {
    let (mut count, mut frequency) = (0, 0);
    // SAFETY: plain calls; neither fails since Windows XP.
    unsafe {
        QueryPerformanceCounter(&mut count);
        QueryPerformanceFrequency(&mut frequency);
    }
    let f = frequency.max(1);
    count / f * 10_000_000 + count % f * 10_000_000 / f
}

/// A value behind a kernel mutex. Unlike a lock in memory, one whose owner
/// was killed (ExitProcess ends the other threads before the DLLs' last
/// calls) can still be taken.
pub struct Locked<T> {
    mutex: Handle,
    value: UnsafeCell<T>,
}

// SAFETY: the value is reached only with the mutex held.
unsafe impl<T: Send> Sync for Locked<T> {}

impl<T> Locked<T> {
    pub fn new(value: T) -> Result<Locked<T>, i32> {
        // SAFETY: a plain call.
        let mutex = Handle::from_win32(unsafe { CreateMutexW(0, 0, core::ptr::null()) })?;
        Ok(Locked { mutex, value: UnsafeCell::new(value) })
    }

    /// Runs `f` with the value. `f` must not come back here: the mutex would
    /// let its own thread in.
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        self.mutex.wait(INFINITE);
        // SAFETY: the mutex is ours, and `f` does not nest.
        let r = f(unsafe { &mut *self.value.get() });
        // SAFETY: ours since the wait.
        unsafe { ReleaseMutex(self.mutex.0) };
        r
    }
}

/// Waits until `at` is not `seen` or something woke its waiters, at most
/// `timeout` (units of 100 ns; `None`: no limit).
pub fn wait_on(at: &AtomicU32, seen: u32, timeout: Option<u64>) {
    let relative = timeout.map(|t| -(t as i64));
    let limit = relative.as_ref().map_or(core::ptr::null(), |t| &raw const *t);
    // SAFETY: both are 4 readable bytes for the length of the call.
    unsafe { RtlWaitOnAddress(at.as_ptr().cast(), (&raw const seen).cast(), 4, limit) };
}

pub fn wake_all(at: &AtomicU32) {
    // SAFETY: only the address is used.
    unsafe { RtlWakeAddressAll(at.as_ptr().cast()) };
}

pub fn process_id() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetCurrentProcessId() }
}

/// The program's file name without its folder, zero-terminated.
pub fn program() -> [u16; 64] {
    let mut path = [0; 512];
    // SAFETY: our buffer and its length.
    let n = unsafe { GetModuleFileNameW(0, path.as_mut_ptr(), path.len() as u32) } as usize;
    let path = &path[..n.min(path.len())];
    let start = path.iter().rposition(|c| *c == u16::from(b'\\')).map_or(0, |k| k + 1);
    let mut name = [0; 64];
    for (to, from) in name[..63].iter_mut().zip(&path[start..]) {
        *to = *from;
    }
    name
}
