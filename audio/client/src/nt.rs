//! What the library uses of the system, with owners for what must be closed.
//! It is all `ntdll`'s. `audiodg.exe` uses it too, for the mixer's own
//! devices.

use alloc::vec::Vec;
use core::ffi::c_void;
use opos_winabi::plain::Plain;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreateFile(out: *mut usize, access: u32, oa: *const ObjectAttributes, iosb: *mut [u64; 2], size: usize, attributes: u32, share: u32, disposition: u32, options: u32, ea: *const u8, ea_len: u32) -> i32;
    fn NtDeviceIoControlFile(h: usize, event: usize, apc: usize, ctx: usize, iosb: *mut [u64; 2], code: u32, inp: *const u8, in_len: u32, out: *mut u8, out_len: u32) -> i32;
    fn NtMapViewOfSection(section: usize, process: usize, base: *mut *mut u8, zero_bits: usize, commit: usize, offset: *const i64, size: *mut usize, inherit: u32, kind: u32, protect: u32) -> i32;
    fn NtUnmapViewOfSection(process: usize, base: *mut u8) -> i32;
    fn NtClose(h: usize) -> i32;
    fn NtCreateThreadEx(out: *mut usize, access: u32, oa: usize, process: usize, start: unsafe extern "system" fn(*mut c_void) -> u32, param: *mut c_void, flags: u32, zero_bits: usize, commit: usize, reserve: usize, attributes: usize) -> i32;
    fn NtCreateEvent(out: *mut usize, access: u32, oa: usize, kind: u32, set: u8) -> i32;
    fn NtSetEvent(h: usize, before: *mut i32) -> i32;
    fn NtWaitForSingleObject(h: usize, alertable: u8, timeout: *const i64) -> i32;
    fn NtQueryPerformanceCounter(count: *mut u64, frequency: *mut u64) -> i32;
}

/// The NTSTATUS values the library knows by name.
pub mod status {
    const fn error(code: u32) -> i32 {
        (0xC000_0000 | code) as i32
    }
    pub const INVALID_PARAMETER: i32 = error(0x0D);
    pub const NO_SUCH_DEVICE: i32 = error(0x0E);
    pub const INVALID_DEVICE_STATE: i32 = error(0x184);
    pub const NOT_FOUND: i32 = error(0x225);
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
    /// A new event that one wait resets.
    pub fn new_event() -> Result<Handle, i32> {
        const EVENT_ALL_ACCESS: u32 = 0x1F_0003;
        const SYNCHRONIZATION_EVENT: u32 = 1;
        // SAFETY: a plain call.
        made(|own| unsafe { NtCreateEvent(own, EVENT_ALL_ACCESS, 0, SYNCHRONIZATION_EVENT, 0) })
    }

    /// Starts a thread.
    ///
    /// # Safety
    /// `start` may be called with `param` on another thread.
    pub unsafe fn thread(start: unsafe extern "system" fn(*mut c_void) -> u32, param: *mut c_void) -> Result<Handle, i32> {
        const THREAD_ALL_ACCESS: u32 = 0x1F_FFFF;
        // SAFETY: the caller's word.
        made(|own| unsafe { NtCreateThreadEx(own, THREAD_ALL_ACCESS, 0, THIS_PROCESS, start, param, 0, 0, 0, 0, 0) })
    }

    pub fn set(&self) {
        // SAFETY: a plain call on our event.
        unsafe { NtSetEvent(self.0, core::ptr::null_mut()) };
    }

    /// Waits until the object is signalled, at most `ms`.
    pub fn wait(&self, ms: u32) {
        let relative = -(i64::from(ms) * 10_000);
        let limit = if ms == INFINITE { core::ptr::null() } else { &raw const relative };
        // SAFETY: our handle, and a time alive during the call.
        unsafe { NtWaitForSingleObject(self.0, 0, limit) };
    }
}

/// The handle that `make` stores.
fn made(make: impl FnOnce(*mut usize) -> i32) -> Result<Handle, i32> {
    let mut h = 0;
    check(make(&mut h))?;
    Ok(Handle(h))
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
    let mut iosb = [0; 2];
    // GENERIC_READ | GENERIC_WRITE | SYNCHRONIZE, shared, FILE_OPEN.
    // SAFETY: our structures, alive during the call.
    made(|own| unsafe { NtCreateFile(own, 0xC010_0000, &oa, &mut iosb, 0, 0, 3, 1, 0, core::ptr::null(), 0) })
}

/// A control code of the audio devices, which always completes in the call;
/// the lengths are exactly the structures'. How much of `out` it filled.
pub fn control(h: &Handle, code: u32, inp: &[u8], out: &mut [u8]) -> Result<usize, i32> {
    let mut iosb = [0; 2];
    // SAFETY: our buffers, with their lengths.
    check(unsafe { NtDeviceIoControlFile(h.0, 0, 0, 0, &mut iosb, code, inp.as_ptr(), inp.len() as u32, out.as_mut_ptr(), out.len() as u32) })?;
    Ok((iosb[1] as usize).min(out.len()))
}

/// A control code without an answer.
pub fn tell(h: &Handle, code: u32, inp: &[u8]) -> Result<(), i32> {
    control(h, code, inp, &mut []).map(|_| ())
}

/// A control code answered with one structure.
pub fn ask<O: Plain>(h: &Handle, code: u32, inp: &[u8]) -> Result<O, i32> {
    let mut out = O::zeroed();
    control(h, code, inp, out.as_bytes_mut())?;
    Ok(out)
}

/// A view of a whole section, unmapped when dropped; then the section's
/// handle is closed.
pub struct Mapped {
    pub base: *mut u8,
    pub bytes: usize,
    _section: Handle,
}

// SAFETY: an address and a length; the memory is any thread's.
unsafe impl Send for Mapped {}
// SAFETY: as above.
unsafe impl Sync for Mapped {}

impl Mapped {
    /// Maps the section whose handle a device gave, which is ours from now
    /// on, whether or not this succeeds.
    pub fn new(section: u64) -> Result<Mapped, i32> {
        let section = Handle(section as usize);
        let (mut base, mut bytes) = (core::ptr::null_mut(), 0);
        // SAFETY: a new view at an address the kernel chooses; ViewUnmap,
        // PAGE_READWRITE.
        check(unsafe { NtMapViewOfSection(section.0, THIS_PROCESS, &mut base, 0, 0, core::ptr::null(), &mut bytes, 2, 0, 4) })?;
        Ok(Mapped { base, bytes, _section: section })
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: our view, which nobody uses any more.
        unsafe { NtUnmapViewOfSection(THIS_PROCESS, self.base) };
    }
}

/// QueryPerformanceCounter in units of 100 ns.
pub fn now() -> u64 {
    let (mut count, mut frequency) = (0, 0);
    // SAFETY: a plain call with our two variables.
    unsafe { NtQueryPerformanceCounter(&mut count, &mut frequency) };
    let f = frequency.max(1);
    count / f * 10_000_000 + count % f * 10_000_000 / f
}
