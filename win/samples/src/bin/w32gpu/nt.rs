//! The system calls the test makes, its checks, and the test engine's
//! commands.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Arguments;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use opos_winabi::gpu as abi;
use opos_winabi::plain::Plain;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreateFile(out: *mut u64, access: u32, oa: *const ObjectAttributes, iosb: *mut [u64; 2], size: usize, attributes: u32, share: u32, disposition: u32, options: u32, ea: usize, ea_len: u32) -> i32;
    fn NtDeviceIoControlFile(h: u64, event: usize, apc: usize, ctx: usize, iosb: *mut [u64; 2], code: u32, inp: usize, in_len: u32, out: usize, out_len: u32) -> i32;
    fn NtMapViewOfSection(section: u64, process: usize, base: *mut usize, zero_bits: usize, commit: usize, offset: usize, size: *mut usize, inherit: u32, kind: u32, protect: u32) -> i32;
    fn NtUnmapViewOfSection(process: usize, base: usize) -> i32;
    fn NtDuplicateObject(process: usize, h: u64, to: usize, out: *mut u64, access: u32, attributes: u32, options: u32) -> i32;
    fn NtClose(h: u64) -> i32;
}

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    fn OpOpenDisplay(out: *mut u64, flags: u32, info: usize, info_len: u32) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetCommandLineA() -> *const core::ffi::c_char;
    fn CreateEventW(sa: usize, manual: i32, set: i32, name: *const u16) -> u64;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> u64;
    fn CreateFileMappingW(file: usize, sa: usize, protect: u32, high: u32, low: u32, name: *const u16) -> u64;
    fn SetEvent(h: u64) -> i32;
    fn WaitForSingleObject(h: u64, ms: u32) -> u32;
    fn CreateThread(sa: usize, stack: usize, start: extern "system" fn(usize) -> u32, parameter: usize, flags: u32, id: usize) -> u64;
    fn Sleep(ms: u32);
    fn GetCurrentProcessId() -> u32;
}

pub const SUCCESS: i32 = 0;
pub const TIMEOUT: i32 = 0x102;
pub const INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
pub const ACCESS_VIOLATION: i32 = 0xC000_0005u32 as i32;
pub const INVALID_HANDLE: i32 = 0xC000_0008u32 as i32;
pub const INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
pub const PRIVILEGE_NOT_HELD: i32 = 0xC000_0061u32 as i32;
pub const INVALID_DEVICE_REQUEST: i32 = 0xC000_0010u32 as i32;
pub const NO_MEMORY: i32 = 0xC000_0017u32 as i32;
pub const ACCESS_DENIED: i32 = 0xC000_0022u32 as i32;
pub const OBJECT_TYPE_MISMATCH: i32 = 0xC000_0024u32 as i32;
pub const NOT_SUPPORTED: i32 = 0xC000_00BBu32 as i32;
pub const CANCELLED: i32 = 0xC000_0120u32 as i32;
pub const INVALID_DEVICE_STATE: i32 = 0xC000_0184u32 as i32;

/// An address no program has.
pub const KERNEL: usize = 0xFFFF_8000_0000_1000;
pub const PAGE: u64 = 4096;
/// The event the self-test makes: the program is where it is to be killed.
pub const STEP: &str = "OpOS-GpuStep";

static FAILURES: AtomicU32 = AtomicU32::new(0);

pub fn failures() -> u32 {
    FAILURES.load(Ordering::Relaxed)
}

/// Counts and logs a check that failed (the first 20 are logged).
pub fn check(ok: bool, what: Arguments) -> bool {
    if !ok && FAILURES.fetch_add(1, Ordering::Relaxed) < 20 {
        opos_dllrt::log(format_args!("w32gpu: FAILED: {what}\n"));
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

/// Closes a handle; its status.
pub fn try_close(h: u64) -> i32 {
    // SAFETY: a plain call.
    unsafe { NtClose(h) }
}

pub fn close(h: u64) {
    gives(try_close(h), SUCCESS, format_args!("NtClose({h:#x})"));
}

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain([0]).collect()
}

/// A new event that a wait resets.
pub fn event() -> u64 {
    // SAFETY: a plain call.
    unsafe { CreateEventW(0, 0, 0, core::ptr::null()) }
}

/// Whether what `h` stands for was set within `ms`.
pub fn wait_for(h: u64, ms: u32) -> bool {
    // SAFETY: a plain call.
    unsafe { WaitForSingleObject(h, ms) == 0 }
}

/// Sets the self-test's event.
pub fn step() {
    // SAFETY: a zero-terminated name; SYNCHRONIZE | EVENT_MODIFY_STATE.
    let h = unsafe { OpenEventW(0x10_0002, 0, wide(STEP).as_ptr()) };
    check(h != 0, format_args!("no event {STEP}"));
    // SAFETY: a plain call.
    unsafe { SetEvent(h) };
}

/// A new thread; its handle is set when it has ended.
pub fn thread(start: extern "system" fn(usize) -> u32, parameter: usize) -> u64 {
    // SAFETY: `start` is a thread's routine.
    let h = unsafe { CreateThread(0, 0, start, parameter, 0, 0) };
    check(h != 0, format_args!("CreateThread"));
    h
}

/// Takes the display, which nobody has while the self-tests run.
pub fn own_display() -> u64 {
    let mut h = 0;
    // SAFETY: our variable, alive during the call; no information asked for.
    let s = unsafe { OpOpenDisplay(&mut h, opos_winabi::gui::ACQUIRE, 0, 0) };
    gives(s, SUCCESS, format_args!("OpOpenDisplay"));
    h
}

/// A section of the program's own, whose pages come and go.
pub fn plain_section(bytes: u32) -> u64 {
    // SAFETY: a plain call; PAGE_READWRITE, no file.
    unsafe { CreateFileMappingW(usize::MAX, 0, 4, 0, bytes, core::ptr::null()) }
}

/// Another handle to the same object, with only the rights `access`.
pub fn duplicate(h: u64, access: u32) -> u64 {
    let mut out = 0;
    // SAFETY: our variable, alive during the call; this process on both sides.
    let s = unsafe { NtDuplicateObject(usize::MAX, h, usize::MAX, &mut out, access, 0, 0) };
    gives(s, SUCCESS, format_args!("NtDuplicateObject"));
    out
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

/// A handle to the GPU device. It is not closed when dropped: closing at
/// odd times is what the tests are about.
#[derive(Clone, Copy)]
pub struct Device(pub u64);

impl Device {
    pub fn new() -> Device {
        let path = wide(abi::GPU);
        let bytes = (path.len() * 2 - 2) as u16;
        let name = UnicodeString { length: bytes, max: bytes, buffer: path.as_ptr() };
        let oa = ObjectAttributes { length: size_of::<ObjectAttributes>() as u32, root: 0, name: &name, attributes: 0x40, sd: 0, qos: 0 };
        let (mut h, mut iosb) = (0, [0; 2]);
        // SAFETY: our structures, alive during the call; read, write and
        // SYNCHRONIZE, FILE_OPEN.
        let s = unsafe { NtCreateFile(&mut h, 0xC010_0000, &oa, &mut iosb, 0, 0, 3, 1, 0, 0, 0) };
        gives(s, SUCCESS, format_args!("opening {}", abi::GPU));
        Device(h)
    }

    /// A new one, open on an adapter.
    pub fn on(adapter: u32) -> Device {
        let d = Device::new();
        let _: abi::Adapter = d.get(abi::OPEN, &abi::OpenAdapter { id: adapter, reserved: 0 });
        d
    }

    /// One control call with any addresses and lengths: its status, and
    /// how many bytes it says it wrote.
    pub fn raw(self, code: u32, inp: usize, in_len: usize, out: usize, out_len: usize) -> (i32, usize) {
        let mut iosb = [0; 2];
        // SAFETY: the kernel checks the addresses; the callers' buffers are
        // as long as they say, or not the program's at all.
        let s = unsafe { NtDeviceIoControlFile(self.0, 0, 0, 0, &mut iosb, code, inp, in_len as u32, out, out_len as u32) };
        (s, iosb[1] as usize)
    }

    pub fn bytes(self, code: u32, inp: &[u8], out: &mut [u8]) -> (i32, usize) {
        self.raw(code, inp.as_ptr() as usize, inp.len(), out.as_mut_ptr() as usize, out.len())
    }

    /// A call that takes a structure and gives nothing.
    pub fn tell<I: Plain>(self, code: u32, input: &I) -> i32 {
        self.bytes(code, input.as_bytes(), &mut []).0
    }

    /// A call that is answered with a structure.
    pub fn ask<I: Plain, O: Plain>(self, code: u32, input: &I) -> Result<O, i32> {
        let mut out = O::zeroed();
        let (s, n) = self.bytes(code, input.as_bytes(), out.as_bytes_mut());
        // (A wait that ran out is no error, and no answer.)
        if s != SUCCESS {
            return Err(s);
        }
        check(n == size_of::<O>(), format_args!("code {code:#x}: {n} bytes written of {}", size_of::<O>()));
        Ok(out)
    }

    /// The same, for a call that must succeed.
    pub fn get<I: Plain, O: Plain>(self, code: u32, input: &I) -> O {
        self.ask(code, input).unwrap_or_else(|e| {
            check(false, format_args!("code {code:#x}: {e:#010x}"));
            O::zeroed()
        })
    }

    /// The error of a call that must have one.
    pub fn error<I: Plain, O: Plain>(self, code: u32, input: &I) -> i32 {
        self.ask::<I, O>(code, input).err().unwrap_or(SUCCESS)
    }

    pub fn adapters(self) -> Vec<abi::Adapter> {
        let all: abi::Adapters = self.get(abi::ADAPTERS, &NOTHING);
        all.list[..(all.count as usize).min(abi::MAX_ADAPTERS)].to_vec()
    }

    pub fn memory(self, pages: u64) -> u64 {
        self.get::<_, abi::NewHandle>(abi::MEMORY, &abi::NewMemory { size: pages * PAGE, flags: 0, reserved: 0 }).handle
    }

    pub fn fence(self) -> u64 {
        self.get::<_, abi::NewHandle>(abi::FENCE, &abi::NewFence { value: 0 }).handle
    }

    pub fn queue(self, kind: u32) -> u32 {
        self.get::<_, abi::QueueId>(abi::QUEUE, &abi::NewQueue { kind, priority: 0 }).queue
    }

    pub fn wait(self, fence: u64, value: u64, timeout: i64) -> i32 {
        self.error::<_, abi::Waited>(abi::WAIT, &wait_for_all(&[(fence, value)], timeout))
    }
}

/// What a call takes when that is nothing.
#[derive(Clone, Copy)]
pub struct Nothing;
pub const NOTHING: Nothing = Nothing;

// SAFETY: it has no bytes.
unsafe impl Plain for Nothing {}

fn points(of: &[(u64, u64)]) -> [abi::FencePoint; abi::MAX_POINTS] {
    core::array::from_fn(|i| of.get(i).map_or(abi::FencePoint { fence: 0, value: 0 }, |p| abi::FencePoint { fence: p.0, value: p.1 }))
}

pub fn wait_for_all(of: &[(u64, u64)], timeout: i64) -> abi::WaitPoints {
    abi::WaitPoints { count: of.len() as u32, all: 1, timeout, points: points(of) }
}

pub fn submit(queue: u32, commands: (u64, u64), waits: &[(u64, u64)], signals: &[(u64, u64)]) -> abi::Submit {
    abi::Submit {
        queue,
        waits: waits.len() as u32,
        signals: signals.len() as u32,
        reserved: 0,
        commands: commands.0,
        length: commands.1,
        wait: points(waits),
        signal: points(signals),
    }
}

/// A view of a whole section, unmapped when dropped.
pub struct View {
    base: usize,
    pub bytes: usize,
}

impl View {
    pub fn new(section: u64) -> Result<View, i32> {
        let (mut base, mut bytes) = (0, 0);
        // SAFETY: a view at an address the kernel chooses; ViewUnmap,
        // PAGE_READWRITE.
        let s = unsafe { NtMapViewOfSection(section, usize::MAX, &mut base, 0, 0, 0, &mut bytes, 2, 0, 4) };
        if s < 0 { Err(s) } else { Ok(View { base, bytes }) }
    }

    /// Its words, which the GPU may write too.
    pub fn words(&self) -> &[AtomicU64] {
        // SAFETY: the view is mapped as long as `self` lives, and aligned.
        unsafe { core::slice::from_raw_parts(self.base as *const AtomicU64, self.bytes / 8) }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: our view, which nothing uses any more.
        gives(unsafe { NtUnmapViewOfSection(usize::MAX, self.base) }, SUCCESS, format_args!("NtUnmapViewOfSection"));
    }
}

// --------------------------------- the test engine's commands (gpu/test.rs)

pub const COPY: u64 = 2;
pub const WRITE: u64 = 3;
pub const WAIT: u64 = 4;
pub const HANG: u64 = 5;
/// Bytes of one.
pub const COMMAND: u64 = 32;

/// Writes `commands` into `words` from `at` on; what they take in bytes.
pub fn write(words: &[AtomicU64], at: usize, commands: &[[u64; 4]]) -> u64 {
    for (w, v) in words[at..].iter().zip(commands.iter().flatten()) {
        w.store(*v, Ordering::Release);
    }
    commands.len() as u64 * COMMAND
}
