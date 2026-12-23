//! The system calls the test makes, and its checks.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Arguments;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_winabi::audio as abi;
use opos_winabi::plain::Plain;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreateFile(out: *mut u64, access: u32, oa: *const ObjectAttributes, iosb: *mut [u64; 2], size: usize, attributes: u32, share: u32, disposition: u32, options: u32, ea: usize, ea_len: u32) -> i32;
    fn NtDeviceIoControlFile(h: u64, event: usize, apc: usize, ctx: usize, iosb: *mut [u64; 2], code: u32, inp: usize, in_len: u32, out: usize, out_len: u32) -> i32;
    fn NtMapViewOfSection(section: u64, process: usize, base: *mut usize, zero_bits: usize, commit: usize, offset: usize, size: *mut usize, inherit: u32, kind: u32, protect: u32) -> i32;
    fn NtUnmapViewOfSection(process: usize, base: usize) -> i32;
    fn NtClose(h: u64) -> i32;
    fn NtOpenProcess(out: *mut u64, access: u32, oa: *const ObjectAttributes, id: *const [u64; 2]) -> i32;
    fn NtSetInformationProcess(h: u64, class: u32, value: *const u32, length: u32) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetCommandLineA() -> *const core::ffi::c_char;
    fn CreateEventW(sa: usize, manual: i32, set: i32, name: *const u16) -> u64;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> u64;
    fn SetEvent(h: u64) -> i32;
    fn WaitForSingleObject(h: u64, ms: u32) -> u32;
    fn CreateThread(sa: usize, stack: usize, start: extern "system" fn(usize) -> u32, parameter: usize, flags: u32, id: usize) -> u64;
    fn Sleep(ms: u32);
    fn GetCurrentProcessId() -> u32;
    fn QueryPerformanceCounter(out: *mut u64) -> i32;
    fn QueryPerformanceFrequency(out: *mut u64) -> i32;
}

pub const SUCCESS: i32 = 0;
pub const INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
pub const ACCESS_VIOLATION: i32 = 0xC000_0005u32 as i32;
pub const INVALID_HANDLE: i32 = 0xC000_0008u32 as i32;
pub const INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
pub const ACCESS_DENIED: i32 = 0xC000_0022u32 as i32;
pub const INVALID_DEVICE_REQUEST: i32 = 0xC000_0010u32 as i32;
pub const OBJECT_TYPE_MISMATCH: i32 = 0xC000_0024u32 as i32;
pub const SHARING_VIOLATION: i32 = 0xC000_0043u32 as i32;
pub const INSUFFICIENT_RESOURCES: i32 = 0xC000_009Au32 as i32;
pub const CANCELLED: i32 = 0xC000_0120u32 as i32;
pub const INVALID_DEVICE_STATE: i32 = 0xC000_0184u32 as i32;
pub const NOT_FOUND: i32 = 0xC000_0225u32 as i32;

/// The events the self-test makes: the mixer is to end; a step is reached.
pub const QUIT: &str = "OpOS-AudioQuit";
pub const STEP: &str = "OpOS-AudioStep";

pub const FOREVER: u32 = u32::MAX;
/// The longest anything here waits for what must come.
pub const LONG_MS: u32 = 30_000;
/// An address no program has.
pub const KERNEL: usize = 0xFFFF_8000_0000_1000;

static FAILURES: AtomicU32 = AtomicU32::new(0);

pub fn failures() -> u32 {
    FAILURES.load(Ordering::Relaxed)
}

/// Counts and logs a check that failed (the first 20 are logged).
pub fn check(ok: bool, what: Arguments) -> bool {
    if !ok && FAILURES.fetch_add(1, Ordering::Relaxed) < 20 {
        opos_dllrt::log(format_args!("w32audio: FAILED: {what}\n"));
    }
    ok
}

/// Checks that a call gave `want`.
pub fn gives(got: i32, want: i32, what: Arguments) -> bool {
    check(got == want, format_args!("{what}: {got:#010x}, not {want:#010x}"))
}

pub fn exit(code: u32) -> ! {
    // SAFETY: a plain call.
    unsafe { ExitProcess(code) }
}

pub fn command_line() -> String {
    // SAFETY: kernel32 keeps the zero-terminated command line.
    String::from(unsafe { core::ffi::CStr::from_ptr(GetCommandLineA()) }.to_str().unwrap_or(""))
}

pub fn process_id() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetCurrentProcessId() }
}

pub fn sleep(ms: u32) {
    // SAFETY: a plain call.
    unsafe { Sleep(ms) }
}

/// QueryPerformanceCounter in units of 100 ns, as the devices tell time.
pub fn now() -> u64 {
    let (mut count, mut frequency) = (0, 0);
    // SAFETY: plain calls.
    unsafe {
        QueryPerformanceCounter(&mut count);
        QueryPerformanceFrequency(&mut frequency);
    }
    (u128::from(count) * 10_000_000 / u128::from(frequency.max(1))) as u64
}

pub fn ms_since(t: u64) -> u64 {
    now().saturating_sub(t) / 10_000
}

/// Closes a handle, which must be one.
pub fn close(h: u64) {
    // SAFETY: a plain call.
    gives(unsafe { NtClose(h) }, SUCCESS, format_args!("NtClose({h:#x})"));
}

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain([0]).collect()
}

/// A handle that can be waited for, closed when dropped.
pub struct Event(pub u64);

impl Event {
    /// A new event that a wait resets.
    pub fn new() -> Event {
        // SAFETY: a plain call.
        Event(unsafe { CreateEventW(0, 0, 0, core::ptr::null()) })
    }

    /// One of the self-test's.
    pub fn named(name: &str) -> Event {
        // SAFETY: a zero-terminated name; SYNCHRONIZE | EVENT_MODIFY_STATE.
        let h = unsafe { OpenEventW(0x10_0002, 0, wide(name).as_ptr()) };
        check(h != 0, format_args!("no event {name}"));
        Event(h)
    }

    pub fn set(&self) {
        // SAFETY: a plain call.
        unsafe { SetEvent(self.0) };
    }

    /// Whether it was set within `ms`.
    pub fn wait(&self, ms: u32) -> bool {
        // SAFETY: a plain call.
        unsafe { WaitForSingleObject(self.0, ms) == 0 }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        close(self.0);
    }
}

/// A new thread; its handle is set when it has ended.
pub fn thread(start: extern "system" fn(usize) -> u32, parameter: usize) -> Event {
    // SAFETY: `start` is a thread's routine.
    let h = unsafe { CreateThread(0, 0, start, parameter, 0, 0) };
    check(h != 0, format_args!("CreateThread"));
    Event(h)
}

/// Tries to change the priority of the process `id` in each of the ways
/// there are; all are refused.
pub fn priority_is_refused(id: u64) {
    const PROCESS_SET_INFORMATION: u32 = 0x200;
    let oa = ObjectAttributes { length: size_of::<ObjectAttributes>() as u32, root: 0, name: core::ptr::null(), attributes: 0, sd: 0, qos: 0 };
    let mut h = 0;
    // SAFETY: our structures, alive during the call.
    gives(unsafe { NtOpenProcess(&mut h, PROCESS_SET_INFORMATION, &oa, &[id, 0]) }, SUCCESS, format_args!("NtOpenProcess({id})"));
    // ProcessPriorityClass: NORMAL (its second byte); ProcessBasePriority;
    // ProcessPriorityBoost: none.
    for (class, value, length) in [(18, 0x0200u32, 2), (5, 4, 4), (22, 1, 4)] {
        // SAFETY: a value of that length.
        let s = unsafe { NtSetInformationProcess(h, class, &value, length) };
        gives(s, ACCESS_DENIED, format_args!("NtSetInformationProcess, class {class}, on the mixer"));
    }
    close(h);
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    max: u16,
    buffer: *const u16,
}

#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root: usize,
    name: *const UnicodeString,
    attributes: u32,
    sd: usize,
    qos: usize,
}

/// An open audio device.
pub struct Device(pub u64);

impl Device {
    pub fn try_open(device: &str) -> Result<Device, i32> {
        let path = wide(device);
        let bytes = (path.len() * 2 - 2) as u16;
        let name = UnicodeString { length: bytes, max: bytes, buffer: path.as_ptr() };
        let oa = ObjectAttributes { length: size_of::<ObjectAttributes>() as u32, root: 0, name: &name, attributes: 0x40, sd: 0, qos: 0 };
        let (mut h, mut iosb) = (0, [0; 2]);
        // SAFETY: our structures, alive during the call; read, write and
        // SYNCHRONIZE, FILE_OPEN.
        let s = unsafe { NtCreateFile(&mut h, 0xC010_0000, &oa, &mut iosb, 0, 0, 3, 1, 0, 0, 0) };
        if s < 0 { Err(s) } else { Ok(Device(h)) }
    }

    /// Opens a device that must be there to open.
    pub fn open(device: &str) -> Device {
        Device::try_open(device).unwrap_or_else(|e| {
            check(false, format_args!("opening {device}: {e:#010x}"));
            exit(failures())
        })
    }

    /// One control call with any addresses and lengths: its status, and
    /// how many bytes it says it wrote.
    pub fn raw(&self, code: u32, inp: usize, in_len: usize, out: usize, out_len: usize) -> (i32, usize) {
        let mut iosb = [0; 2];
        // SAFETY: the kernel checks the addresses; the callers' buffers are
        // as long as they say, or not the program's at all.
        let s = unsafe { NtDeviceIoControlFile(self.0, 0, 0, 0, &mut iosb, code, inp, in_len as u32, out, out_len as u32) };
        (s, iosb[1] as usize)
    }

    pub fn bytes(&self, code: u32, inp: &[u8], out: &mut [u8]) -> (i32, usize) {
        self.raw(code, inp.as_ptr() as usize, inp.len(), out.as_mut_ptr() as usize, out.len())
    }

    /// A call that takes and gives nothing.
    pub fn bare(&self, code: u32) -> i32 {
        self.bytes(code, &[], &mut []).0
    }

    /// A call that takes a structure and gives nothing.
    pub fn tell<I: Plain>(&self, code: u32, input: &I) -> i32 {
        self.bytes(code, input.as_bytes(), &mut []).0
    }

    /// A call that is answered with a structure.
    pub fn ask<O: Plain>(&self, code: u32, input: &[u8]) -> Result<O, i32> {
        let mut out = O::zeroed();
        let (s, n) = self.bytes(code, input, out.as_bytes_mut());
        if s < 0 {
            return Err(s);
        }
        check(n == size_of::<O>(), format_args!("code {code:#x}: {n} bytes written of {}", size_of::<O>()));
        Ok(out)
    }

    /// The same, for a call that must succeed.
    pub fn get<O: Plain>(&self, code: u32, input: &[u8]) -> O {
        self.ask(code, input).unwrap_or_else(|e| {
            check(false, format_args!("code {code:#x}: {e:#010x}"));
            O::zeroed()
        })
    }

    /// A list: its head, and the records there was room for (`room`).
    pub fn list<H: Plain, R: Plain>(&self, code: u32, room: usize) -> (H, Vec<R>) {
        let mut out = alloc::vec![0u8; size_of::<H>() + room * size_of::<R>()];
        let (s, n) = self.bytes(code, &[], &mut out);
        gives(s, SUCCESS, format_args!("list {code:#x}"));
        let records = out[..n].get(size_of::<H>()..).unwrap_or(&[]);
        check(records.len().is_multiple_of(size_of::<R>()), format_args!("list {code:#x}: {n} bytes"));
        (H::from_bytes(&out[..size_of::<H>()]).unwrap_or(H::zeroed()), records.chunks_exact(size_of::<R>()).filter_map(R::from_bytes).collect())
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        close(self.0);
    }
}

/// A view of a whole section, unmapped when dropped.
pub struct View {
    pub base: usize,
    pub bytes: usize,
}

impl View {
    pub fn try_new(section: u64) -> Result<View, i32> {
        let (mut base, mut bytes) = (0, 0);
        // SAFETY: a view at an address the kernel chooses; ViewUnmap,
        // PAGE_READWRITE.
        let s = unsafe { NtMapViewOfSection(section, usize::MAX, &mut base, 0, 0, 0, &mut bytes, 2, 0, 4) };
        if s < 0 { Err(s) } else { Ok(View { base, bytes }) }
    }

    /// A view of a section that must be there.
    pub fn new(section: u64) -> View {
        View::try_new(section).unwrap_or_else(|e| {
            check(false, format_args!("mapping {section:#x}: {e:#010x}"));
            exit(failures())
        })
    }

    pub fn ring(&self) -> &abi::Ring {
        // SAFETY: a stream's section begins with its Ring; atomics only.
        unsafe { &*(self.base as *const abi::Ring) }
    }

    /// Frame `n` of a ring of `ring` frames of two 16-bit samples.
    pub fn frame(&self, n: u64, ring: u32) -> *mut [u16; 2] {
        (self.base + abi::RING_DATA + (n % u64::from(ring)) as usize * 4) as *mut [u16; 2]
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: our view, which nothing uses any more.
        gives(unsafe { NtUnmapViewOfSection(usize::MAX, self.base) }, SUCCESS, format_args!("NtUnmapViewOfSection"));
    }
}

/// What frame `n` of every player is.
pub fn frame(n: u64) -> [u16; 2] {
    [n as u16, !(n as u16)]
}
