//! OpOS user-mode runtime.
//!
//! Programs are ordinary Windows-format PE32+ executables (built for
//! `x86_64-pc-windows-msvc`, no CRT, no imports). System calls use the NT
//! convention: the stub moves `rcx` to `r10`, puts the service number in
//! `eax` and executes `syscall`; arguments 5 and up stay on the caller's
//! stack at `[rsp+0x28]` and above. Results are NTSTATUS values. This is
//! the seed of OpOS's `ntdll.dll` (Phase 4).

#![no_std]

use core::arch::{asm, global_asm};
use core::ffi::c_void;
use core::fmt::{self, Write};

pub type Handle = isize;
pub type NtStatus = i32;

/// Pseudo-handles, as on Windows.
pub const CURRENT_PROCESS: Handle = -1;
pub const CURRENT_THREAD: Handle = -2;

pub mod status {
    pub const SUCCESS: i32 = 0;
    pub const TIMEOUT: i32 = 0x102;
    pub const BREAKPOINT: i32 = 0x8000_0003u32 as i32;
    pub const ACCESS_VIOLATION: i32 = 0xC000_0005u32 as i32;
    pub const INVALID_HANDLE: i32 = 0xC000_0008u32 as i32;
    pub const INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
    pub const NO_MEMORY: i32 = 0xC000_0017u32 as i32;
    pub const CONFLICTING_ADDRESSES: i32 = 0xC000_0018u32 as i32;
    pub const INVALID_SYSTEM_SERVICE: i32 = 0xC000_001Cu32 as i32;
    pub const ILLEGAL_INSTRUCTION: i32 = 0xC000_001Du32 as i32;
    pub const OBJECT_TYPE_MISMATCH: i32 = 0xC000_0024u32 as i32;
    pub const OBJECT_NAME_NOT_FOUND: i32 = 0xC000_0034u32 as i32;
    pub const INVALID_PAGE_PROTECTION: i32 = 0xC000_0045u32 as i32;
    pub const PRIVILEGED_INSTRUCTION: i32 = 0xC000_0096u32 as i32;
    pub const INTEGER_DIVIDE_BY_ZERO: i32 = 0xC000_0094u32 as i32;
    pub const MEMORY_NOT_ALLOCATED: i32 = 0xC000_00A0u32 as i32;
    pub const NOT_SUPPORTED: i32 = 0xC000_00BBu32 as i32;
    pub const STACK_OVERFLOW: i32 = 0xC000_00FDu32 as i32;
    pub const STILL_ACTIVE: i32 = 0x103;
    pub const INSUFFICIENT_RESOURCES: i32 = 0xC000_009Au32 as i32;
    pub const COMMITMENT_LIMIT: i32 = 0xC000_012Du32 as i32;
    pub const BUFFER_OVERFLOW: i32 = 0x8000_0005u32 as i32;
    pub const NO_MORE_FILES: i32 = 0x8000_0006u32 as i32;
    pub const INVALID_INFO_CLASS: i32 = 0xC000_0003u32 as i32;
    pub const NO_SUCH_FILE: i32 = 0xC000_000Fu32 as i32;
    pub const INVALID_DEVICE_REQUEST: i32 = 0xC000_0010u32 as i32;
    pub const END_OF_FILE: i32 = 0xC000_0011u32 as i32;
    pub const ACCESS_DENIED: i32 = 0xC000_0022u32 as i32;
    pub const OBJECT_NAME_INVALID: i32 = 0xC000_0033u32 as i32;
    pub const OBJECT_NAME_COLLISION: i32 = 0xC000_0035u32 as i32;
    pub const OBJECT_PATH_NOT_FOUND: i32 = 0xC000_003Au32 as i32;
    pub const OBJECT_PATH_SYNTAX_BAD: i32 = 0xC000_003Bu32 as i32;
    pub const FILE_IS_A_DIRECTORY: i32 = 0xC000_00BAu32 as i32;
    pub const DIRECTORY_NOT_EMPTY: i32 = 0xC000_0101u32 as i32;
    pub const NOT_A_DIRECTORY: i32 = 0xC000_0103u32 as i32;
    pub const SHARING_VIOLATION: i32 = 0xC000_0043u32 as i32;
    pub const DELETE_PENDING: i32 = 0xC000_0056u32 as i32;
    pub const CANNOT_DELETE: i32 = 0xC000_0121u32 as i32;
    pub const INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
    /// OpOS: a user-mode Rust panic.
    pub const USER_PANIC: i32 = 0xE000_0001u32 as i32;
}

pub mod vm {
    pub const MEM_COMMIT: u32 = 0x1000;
    pub const MEM_RESERVE: u32 = 0x2000;
    pub const MEM_DECOMMIT: u32 = 0x4000;
    pub const MEM_RELEASE: u32 = 0x8000;
    pub const PAGE_NOACCESS: u32 = 0x01;
    pub const PAGE_READONLY: u32 = 0x02;
    pub const PAGE_READWRITE: u32 = 0x04;
    pub const PAGE_EXECUTE_READ: u32 = 0x20;
    pub const PAGE_EXECUTE_READWRITE: u32 = 0x40;
}

/// Event types for `NtCreateEvent`.
pub const NOTIFICATION_EVENT: u32 = 0; // manual reset
pub const SYNCHRONIZATION_EVENT: u32 = 1; // auto reset

// System-call stubs. The numbers must match kernel/src/syscall/mod.rs.
global_asm!(
    r#"
    .macro OPOS_SYSCALL name, number
    .globl \name
\name:
    movq %rcx, %r10
    movl $\number, %eax
    syscall
    ret
    .endm
    OPOS_SYSCALL NtTerminateProcess, 0
    OPOS_SYSCALL NtTerminateThread, 1
    OPOS_SYSCALL NtClose, 2
    OPOS_SYSCALL NtYieldExecution, 3
    OPOS_SYSCALL NtDelayExecution, 4
    OPOS_SYSCALL NtAllocateVirtualMemory, 5
    OPOS_SYSCALL NtFreeVirtualMemory, 6
    OPOS_SYSCALL NtProtectVirtualMemory, 7
    OPOS_SYSCALL NtCreateEvent, 8
    OPOS_SYSCALL NtSetEvent, 9
    OPOS_SYSCALL NtResetEvent, 10
    OPOS_SYSCALL NtWaitForSingleObject, 11
    OPOS_SYSCALL OpCreateThread, 12
    OPOS_SYSCALL NtQueryPerformanceCounter, 13
    OPOS_SYSCALL OpDebugPrint, 14
    OPOS_SYSCALL NtGetCurrentProcessorNumber, 15
    OPOS_SYSCALL OpCreateProcess, 16
    OPOS_SYSCALL OpQueryExitStatus, 17
    OPOS_SYSCALL NtCreateFile, 18
    OPOS_SYSCALL NtReadFile, 19
    OPOS_SYSCALL NtWriteFile, 20
    OPOS_SYSCALL NtQueryInformationFile, 21
    OPOS_SYSCALL NtSetInformationFile, 22
    OPOS_SYSCALL NtQueryDirectoryFile, 23
    OPOS_SYSCALL NtFlushBuffersFile, 24
    OPOS_SYSCALL NtCreateKey, 68
    OPOS_SYSCALL NtOpenKey, 69
    OPOS_SYSCALL NtDeleteKey, 70
    OPOS_SYSCALL NtSetValueKey, 71
    OPOS_SYSCALL NtQueryValueKey, 72
    OPOS_SYSCALL NtDeleteValueKey, 73
    OPOS_SYSCALL NtEnumerateKey, 74
    OPOS_SYSCALL NtEnumerateValueKey, 75
    OPOS_SYSCALL NtQueryKey, 76
    OPOS_SYSCALL NtFlushKey, 77
    .globl opos_raw_syscall
opos_raw_syscall:
    movl %ecx, %eax
    movq %rdx, %r10
    movq %r8, %rdx
    movq %r9, %r8
    syscall
    ret
"#,
    options(att_syntax)
);

unsafe extern "C" {
    pub fn NtTerminateProcess(process: Handle, status: NtStatus) -> NtStatus;
    pub fn NtTerminateThread(thread: Handle, status: NtStatus) -> NtStatus;
    pub fn NtClose(handle: Handle) -> NtStatus;
    pub fn NtYieldExecution() -> NtStatus;
    pub fn NtDelayExecution(alertable: u8, interval: *const i64) -> NtStatus;
    pub fn NtAllocateVirtualMemory(
        process: Handle,
        base: *mut usize,
        zero_bits: usize,
        size: *mut usize,
        allocation_type: u32,
        protect: u32,
    ) -> NtStatus;
    pub fn NtFreeVirtualMemory(process: Handle, base: *mut usize, size: *mut usize, free_type: u32) -> NtStatus;
    pub fn NtProtectVirtualMemory(
        process: Handle,
        base: *mut usize,
        size: *mut usize,
        new_protect: u32,
        old_protect: *mut u32,
    ) -> NtStatus;
    pub fn NtCreateEvent(handle: *mut Handle, access: u32, attributes: *const u8, event_type: u32, initial: u8) -> NtStatus;
    pub fn NtSetEvent(handle: Handle, previous: *mut i32) -> NtStatus;
    pub fn NtResetEvent(handle: Handle, previous: *mut i32) -> NtStatus;
    pub fn NtWaitForSingleObject(handle: Handle, alertable: u8, timeout: *const i64) -> NtStatus;
    /// OpOS: start a thread at `start(arg1, arg2)` (Windows x64 calling convention).
    pub fn OpCreateThread(handle: *mut Handle, start: usize, arg1: usize, arg2: usize, stack_size: usize) -> NtStatus;
    pub fn NtQueryPerformanceCounter(counter: *mut i64, frequency: *mut i64) -> NtStatus;
    /// OpOS: write text to the kernel log (like DbgPrint).
    pub fn OpDebugPrint(text: *const u8, len: usize) -> NtStatus;
    pub fn NtGetCurrentProcessorNumber() -> u32;
    /// OpOS: start a boot program by name with one argument.
    pub fn OpCreateProcess(handle: *mut Handle, name: *const u8, name_len: usize, arg: u64) -> NtStatus;
    /// OpOS: exit status of a thread or process (STILL_ACTIVE while running).
    pub fn OpQueryExitStatus(handle: Handle, status: *mut NtStatus) -> NtStatus;
    pub fn NtCreateFile(
        handle: *mut Handle,
        access: u32,
        attributes: *const ObjectAttributes,
        iosb: *mut IoStatusBlock,
        allocation: *const i64,
        file_attributes: u32,
        share: u32,
        disposition: u32,
        options: u32,
        ea: *const u8,
        ea_len: u32,
    ) -> NtStatus;
    pub fn NtReadFile(
        handle: Handle,
        event: Handle,
        apc: usize,
        apc_context: usize,
        iosb: *mut IoStatusBlock,
        buffer: *mut u8,
        length: u32,
        offset: *const i64,
        key: *const u32,
    ) -> NtStatus;
    pub fn NtWriteFile(
        handle: Handle,
        event: Handle,
        apc: usize,
        apc_context: usize,
        iosb: *mut IoStatusBlock,
        buffer: *const u8,
        length: u32,
        offset: *const i64,
        key: *const u32,
    ) -> NtStatus;
    pub fn NtQueryInformationFile(handle: Handle, iosb: *mut IoStatusBlock, info: *mut u8, length: u32, class: u32) -> NtStatus;
    pub fn NtSetInformationFile(handle: Handle, iosb: *mut IoStatusBlock, info: *const u8, length: u32, class: u32) -> NtStatus;
    pub fn NtQueryDirectoryFile(
        handle: Handle,
        event: Handle,
        apc: usize,
        apc_context: usize,
        iosb: *mut IoStatusBlock,
        info: *mut u8,
        length: u32,
        class: u32,
        single: u8,
        pattern: *const UnicodeString,
        restart: u8,
    ) -> NtStatus;
    pub fn NtFlushBuffersFile(handle: Handle, iosb: *mut IoStatusBlock) -> NtStatus;
    pub fn NtCreateKey(handle: *mut Handle, access: u32, attributes: *const ObjectAttributes, title_index: u32, class: *const UnicodeString, options: u32, disposition: *mut u32) -> NtStatus;
    pub fn NtOpenKey(handle: *mut Handle, access: u32, attributes: *const ObjectAttributes) -> NtStatus;
    pub fn NtDeleteKey(key: Handle) -> NtStatus;
    pub fn NtSetValueKey(key: Handle, name: *const UnicodeString, title_index: u32, kind: u32, data: *const u8, size: u32) -> NtStatus;
    pub fn NtQueryValueKey(key: Handle, name: *const UnicodeString, class: u32, out: *mut u8, length: u32, result: *mut u32) -> NtStatus;
    pub fn NtDeleteValueKey(key: Handle, name: *const UnicodeString) -> NtStatus;
    pub fn NtEnumerateKey(key: Handle, index: u32, class: u32, out: *mut u8, length: u32, result: *mut u32) -> NtStatus;
    pub fn NtEnumerateValueKey(key: Handle, index: u32, class: u32, out: *mut u8, length: u32, result: *mut u32) -> NtStatus;
    pub fn NtQueryKey(key: Handle, class: u32, out: *mut u8, length: u32, result: *mut u32) -> NtStatus;
    pub fn NtFlushKey(key: Handle) -> NtStatus;
    /// Raw system call with any service number (for boundary tests).
    pub fn opos_raw_syscall(number: u32, a1: usize, a2: usize, a3: usize) -> NtStatus;
}

// ------------------------------------------------------------- printing ----

struct LineBuffer {
    data: [u8; 512],
    len: usize,
}

impl Write for LineBuffer {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let n = s.len().min(self.data.len() - self.len);
        self.data[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

pub fn print(s: &str) {
    // SAFETY: a valid buffer.
    unsafe { OpDebugPrint(s.as_ptr(), s.len()) };
}

#[doc(hidden)]
pub fn _print(args: fmt::Arguments) {
    let mut b = LineBuffer { data: [0; 512], len: 0 };
    let _ = b.write_fmt(args);
    // SAFETY: a valid buffer.
    unsafe { OpDebugPrint(b.data.as_ptr(), b.len) };
}

#[macro_export]
macro_rules! println {
    () => { $crate::_print(format_args!("\n")) };
    ($($arg:tt)*) => { $crate::_print(format_args!("{}\n", format_args!($($arg)*))) };
}

// -------------------------------------------------------- process/thread ----

/// Defines the program entry point: `entry!(main)` with `fn main(arg: u64) -> u32`.
#[macro_export]
macro_rules! entry {
    ($main:path) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn opos_start(arg: u64) -> ! {
            $crate::exit($main(arg))
        }
    };
}

pub fn exit(status: u32) -> ! {
    loop {
        // SAFETY: terminating ourselves.
        unsafe { NtTerminateProcess(CURRENT_PROCESS, status as i32) };
    }
}

pub fn exit_thread(status: u32) -> ! {
    loop {
        // SAFETY: terminating the current thread.
        unsafe { NtTerminateThread(CURRENT_THREAD, status as i32) };
    }
}

/// NT_TIB.Self of the current thread's TEB.
pub fn teb() -> usize {
    let t: usize;
    // SAFETY: GS points at the TEB in user mode.
    unsafe { asm!("mov {}, gs:[0x30]", out(reg) t, options(nostack, readonly, preserves_flags)) };
    t
}

fn teb_field(offset: usize) -> usize {
    // SAFETY: the TEB is a mapped page; offsets are within it.
    unsafe { ((teb() + offset) as *const usize).read_volatile() }
}

pub fn pid() -> usize {
    teb_field(0x40)
}

pub fn tid() -> usize {
    teb_field(0x48)
}

pub fn peb() -> usize {
    teb_field(0x60)
}

pub fn stack_base() -> usize {
    teb_field(0x08)
}

pub fn yield_now() {
    // SAFETY: no arguments.
    unsafe { NtYieldExecution() };
}

pub fn sleep_ms(ms: u64) {
    let interval = -((ms as i64) * 10_000);
    // SAFETY: valid pointer.
    unsafe { NtDelayExecution(0, &interval) };
}

pub fn processor() -> u32 {
    // SAFETY: no arguments.
    unsafe { NtGetCurrentProcessorNumber() }
}

/// (counter, ticks per second).
pub fn perf_counter() -> (i64, i64) {
    let (mut c, mut f) = (0, 0);
    // SAFETY: valid pointers.
    unsafe { NtQueryPerformanceCounter(&mut c, &mut f) };
    (c, f)
}

pub fn now_us() -> u64 {
    let (c, f) = perf_counter();
    (c as u128 * 1_000_000 / f.max(1) as u128) as u64
}

/// Reserves and commits `size` bytes.
pub fn alloc(size: usize, protect: u32) -> Result<*mut u8, NtStatus> {
    let (mut base, mut size) = (0usize, size);
    // SAFETY: valid pointers.
    let s = unsafe { NtAllocateVirtualMemory(CURRENT_PROCESS, &mut base, 0, &mut size, vm::MEM_RESERVE | vm::MEM_COMMIT, protect) };
    if s == status::SUCCESS { Ok(base as *mut u8) } else { Err(s) }
}

pub fn free(ptr: *mut u8) -> NtStatus {
    let (mut base, mut size) = (ptr as usize, 0usize);
    // SAFETY: valid pointers.
    unsafe { NtFreeVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, vm::MEM_RELEASE) }
}

pub fn close(h: Handle) -> NtStatus {
    // SAFETY: closing a handle is always memory-safe.
    unsafe { NtClose(h) }
}

/// Waits for a handle; `None` waits forever.
pub fn wait(h: Handle, timeout_ms: Option<u64>) -> NtStatus {
    match timeout_ms {
        None => unsafe { NtWaitForSingleObject(h, 0, core::ptr::null()) },
        Some(ms) => {
            let t = -((ms as i64) * 10_000);
            // SAFETY: valid pointer.
            unsafe { NtWaitForSingleObject(h, 0, &t) }
        }
    }
}

pub fn exit_status(h: Handle) -> Result<NtStatus, NtStatus> {
    let mut code = 0;
    // SAFETY: valid pointer.
    let s = unsafe { OpQueryExitStatus(h, &mut code) };
    if s == status::SUCCESS { Ok(code) } else { Err(s) }
}

extern "C" fn thread_trampoline(f: usize, arg: usize) -> ! {
    // SAFETY: `spawn_thread` passes a `fn(usize) -> u32`.
    let f: fn(usize) -> u32 = unsafe { core::mem::transmute(f) };
    exit_thread(f(arg))
}

/// Starts a thread running `f(arg)`; its return value is the thread's exit status.
pub fn spawn_thread(f: fn(usize) -> u32, arg: usize) -> Result<Handle, NtStatus> {
    let mut h: Handle = 0;
    // SAFETY: valid pointer; the trampoline matches the start-routine ABI.
    let s = unsafe { OpCreateThread(&mut h, thread_trampoline as *const () as usize, f as *const () as usize, arg, 0) };
    if s == status::SUCCESS { Ok(h) } else { Err(s) }
}

pub fn spawn_process(name: &str, arg: u64) -> Result<Handle, NtStatus> {
    let mut h: Handle = 0;
    // SAFETY: valid pointers.
    let s = unsafe { OpCreateProcess(&mut h, name.as_ptr(), name.len(), arg) };
    if s == status::SUCCESS { Ok(h) } else { Err(s) }
}

pub fn create_event(manual_reset: bool, signaled: bool) -> Result<Handle, NtStatus> {
    let mut h: Handle = 0;
    let ty = if manual_reset { NOTIFICATION_EVENT } else { SYNCHRONIZATION_EVENT };
    // SAFETY: valid pointer.
    let s = unsafe { NtCreateEvent(&mut h, 0x1F_0003, core::ptr::null(), ty, u8::from(signaled)) };
    if s == status::SUCCESS { Ok(h) } else { Err(s) }
}

pub fn set_event(h: Handle) -> NtStatus {
    // SAFETY: null previous-state pointer is allowed.
    unsafe { NtSetEvent(h, core::ptr::null_mut()) }
}

pub fn reset_event(h: Handle) -> NtStatus {
    // SAFETY: as above.
    unsafe { NtResetEvent(h, core::ptr::null_mut()) }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    _print(format_args!("user panic: {info}\n"));
    // SAFETY: terminating ourselves.
    unsafe { NtTerminateProcess(CURRENT_PROCESS, status::USER_PANIC) };
    loop {}
}

// ------------------------------------------------- C runtime leftovers ----
// With no CRT, the compiler's implicit calls need these.

#[unsafe(no_mangle)]
pub static _fltused: i32 = 0;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    // SAFETY: caller contract of memcpy.
    unsafe { asm!("rep movsb", inout("rcx") n => _, inout("rdi") dst => _, inout("rsi") src => _, options(nostack, preserves_flags)) };
    dst
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memmove(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    let (d, s) = (dst as usize, src as usize);
    if d <= s || d >= s + n {
        // SAFETY: forward copy is safe when dst is below src or disjoint.
        unsafe { memcpy(dst, src, n) }
    } else {
        // SAFETY: backward copy for overlapping dst > src.
        unsafe {
            asm!("std", "rep movsb", "cld",
                 inout("rcx") n => _, inout("rdi") d + n - 1 => _, inout("rsi") s + n - 1 => _,
                 options(nostack));
        }
        dst
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut c_void, value: i32, n: usize) -> *mut c_void {
    // SAFETY: caller contract of memset.
    unsafe { asm!("rep stosb", inout("rcx") n => _, inout("rdi") dst => _, in("al") value as u8, options(nostack, preserves_flags)) };
    dst
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    let (a, b) = (a as *const u8, b as *const u8);
    for i in 0..n {
        // SAFETY: caller contract of memcmp.
        let (x, y) = unsafe { (a.add(i).read(), b.add(i).read()) };
        if x != y {
            return i32::from(x) - i32::from(y);
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bcmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    // SAFETY: same contract as memcmp.
    unsafe { memcmp(a, b, n) }
}

// ---------------------------------------------------------------- files ----

#[repr(C)]
pub struct UnicodeString {
    pub length: u16,
    pub maximum: u16,
    pub buffer: *const u16,
}

#[repr(C)]
pub struct ObjectAttributes {
    pub length: u32,
    pub root: Handle,
    pub name: *const UnicodeString,
    pub attributes: u32,
    pub security: usize,
    pub qos: usize,
}

#[repr(C)]
#[derive(Default)]
pub struct IoStatusBlock {
    pub status: usize,
    pub information: usize,
}

pub mod file {
    pub const READ: u32 = 0x8000_0000; // GENERIC_READ
    pub const WRITE: u32 = 0x4000_0000; // GENERIC_WRITE
    pub const APPEND_DATA: u32 = 0x0004;
    pub const READ_DATA: u32 = 0x0001;
    pub const DELETE: u32 = 0x0001_0000;
    pub const SUPERSEDE: u32 = 0;
    pub const OPEN: u32 = 1;
    pub const CREATE: u32 = 2;
    pub const OPEN_IF: u32 = 3;
    pub const OVERWRITE: u32 = 4;
    pub const OVERWRITE_IF: u32 = 5;
    pub const DIRECTORY: u32 = 0x1;
    pub const NON_DIRECTORY: u32 = 0x40;
    pub const DELETE_ON_CLOSE: u32 = 0x1000;
    pub const SYNCHRONOUS: u32 = 0x20;
    // IO_STATUS_BLOCK.Information after NtCreateFile.
    pub const SUPERSEDED: usize = 0;
    pub const OPENED: usize = 1;
    pub const CREATED: usize = 2;
    pub const OVERWRITTEN: usize = 3;
}

/// A path as UTF-16, ready for a UNICODE_STRING.
pub struct Utf16 {
    buf: [u16; 520],
    len: usize,
}

impl Utf16 {
    pub fn new(s: &str) -> Utf16 {
        let mut u = Utf16 { buf: [0; 520], len: 0 };
        for c in s.encode_utf16().take(519) {
            u.buf[u.len] = c;
            u.len += 1;
        }
        u
    }

    /// `X:\path` as the NT path `\??\X:\path`.
    pub fn nt(dos: &str) -> Utf16 {
        let mut u = Utf16::new("\\??\\");
        for c in dos.encode_utf16().take(515) {
            u.buf[u.len] = c;
            u.len += 1;
        }
        u
    }

    pub fn unicode(&self) -> UnicodeString {
        UnicodeString { length: (self.len * 2) as u16, maximum: (self.len * 2) as u16, buffer: self.buf.as_ptr() }
    }

    pub fn units(&self) -> &[u16] {
        &self.buf[..self.len]
    }
}

/// NtCreateFile on an NT path (relative to `root` if it is not 0).
/// Returns the handle and IO_STATUS_BLOCK.Information.
pub fn create_file_at(root: Handle, path: &Utf16, access: u32, disposition: u32, options: u32) -> Result<(Handle, usize), NtStatus> {
    create_file_shared(root, path, access, disposition, options, 7)
}

/// [`create_file_at`] with a ShareAccess other than read | write | delete.
/// Files are opened for synchronous I/O (FILE_SYNCHRONOUS_IO_NONALERT is
/// added, as kernel32 adds it): reads and writes use the file position.
pub fn create_file_shared(root: Handle, path: &Utf16, access: u32, disposition: u32, options: u32, share: u32) -> Result<(Handle, usize), NtStatus> {
    let options = options | 0x20;
    let name = path.unicode();
    let oa = ObjectAttributes { length: 48, root, name: &name, attributes: 0x40, security: 0, qos: 0 };
    let mut iosb = IoStatusBlock::default();
    let mut h: Handle = 0;
    // SAFETY: valid pointers for the duration of the call.
    let s = unsafe { NtCreateFile(&mut h, access, &oa, &mut iosb, core::ptr::null(), 0, share, disposition, options, core::ptr::null(), 0) };
    if s == status::SUCCESS { Ok((h, iosb.information)) } else { Err(s) }
}

/// Opens or creates `X:\path`.
pub fn open_file(dos: &str, access: u32, disposition: u32, options: u32) -> Result<Handle, NtStatus> {
    create_file_at(0, &Utf16::nt(dos), access, disposition, options).map(|x| x.0)
}

/// Reads at `offset` (None: the file position). Ok(0) at the end of file.
pub fn read_file(h: Handle, buf: &mut [u8], offset: Option<u64>) -> Result<usize, NtStatus> {
    let mut iosb = IoStatusBlock::default();
    let off = offset.map(|o| o as i64);
    let op = off.as_ref().map_or(core::ptr::null(), |o| o as *const i64);
    // SAFETY: valid pointers.
    let s = unsafe { NtReadFile(h, 0, 0, 0, &mut iosb, buf.as_mut_ptr(), buf.len() as u32, op, core::ptr::null()) };
    match s {
        status::SUCCESS => Ok(iosb.information),
        status::END_OF_FILE => Ok(0),
        e => Err(e),
    }
}

/// Writes at `offset` (None: the file position; Some(u64::MAX): the end).
pub fn write_file(h: Handle, data: &[u8], offset: Option<u64>) -> Result<usize, NtStatus> {
    let mut iosb = IoStatusBlock::default();
    let off = offset.map(|o| if o == u64::MAX { -1 } else { o as i64 });
    let op = off.as_ref().map_or(core::ptr::null(), |o| o as *const i64);
    // SAFETY: valid pointers.
    let s = unsafe { NtWriteFile(h, 0, 0, 0, &mut iosb, data.as_ptr(), data.len() as u32, op, core::ptr::null()) };
    if s == status::SUCCESS { Ok(iosb.information) } else { Err(s) }
}

/// (size, is a directory) from FileStandardInformation.
pub fn file_standard(h: Handle) -> Result<(u64, bool), NtStatus> {
    let mut b = [0u8; 24];
    let mut iosb = IoStatusBlock::default();
    // SAFETY: valid pointers.
    let s = unsafe { NtQueryInformationFile(h, &mut iosb, b.as_mut_ptr(), 24, 5) };
    if s != status::SUCCESS {
        return Err(s);
    }
    Ok((u64::from_le_bytes(b[8..16].try_into().unwrap()), b[21] != 0))
}

pub fn set_info(h: Handle, class: u32, data: &[u8]) -> NtStatus {
    let mut iosb = IoStatusBlock::default();
    // SAFETY: valid pointers.
    unsafe { NtSetInformationFile(h, &mut iosb, data.as_ptr(), data.len() as u32, class) }
}

pub fn set_end_of_file(h: Handle, size: u64) -> NtStatus {
    set_info(h, 20, &size.to_le_bytes())
}

/// Marks the file for deletion when its last handle closes.
pub fn delete_file(h: Handle) -> NtStatus {
    set_info(h, 13, &[1])
}

/// Renames to `name` (a bare name, or an NT path), optionally replacing.
pub fn rename_file(h: Handle, name: &Utf16, replace: bool) -> NtStatus {
    let mut b = [0u8; 20 + 1040];
    b[0] = u8::from(replace);
    let units = name.units();
    b[16..20].copy_from_slice(&((units.len() * 2) as u32).to_le_bytes());
    for (i, u) in units.iter().enumerate() {
        b[20 + 2 * i..22 + 2 * i].copy_from_slice(&u.to_le_bytes());
    }
    set_info(h, 10, &b[..20 + units.len() * 2])
}

/// Lists a directory (FileDirectoryInformation): calls `f(name, attributes,
/// size)` for each entry matching `pattern`. Returns the number of entries.
pub fn list_dir(h: Handle, pattern: &str, mut f: impl FnMut(&str, u32, u64)) -> Result<usize, NtStatus> {
    let pat = Utf16::new(pattern);
    let us = pat.unicode();
    let mut buf = [0u8; 2048];
    let mut count = 0;
    let mut restart = 1u8;
    loop {
        let mut iosb = IoStatusBlock::default();
        // SAFETY: valid pointers.
        let s = unsafe { NtQueryDirectoryFile(h, 0, 0, 0, &mut iosb, buf.as_mut_ptr(), buf.len() as u32, 1, 0, &us, restart) };
        restart = 0;
        match s {
            status::SUCCESS => {}
            status::NO_MORE_FILES | status::NO_SUCH_FILE => return Ok(count),
            e => return Err(e),
        }
        let mut o = 0usize;
        loop {
            let e = &buf[o..];
            let next = u32::from_le_bytes(e[0..4].try_into().unwrap()) as usize;
            let attrs = u32::from_le_bytes(e[56..60].try_into().unwrap());
            let size = u64::from_le_bytes(e[40..48].try_into().unwrap());
            let nlen = u32::from_le_bytes(e[60..64].try_into().unwrap()) as usize;
            let units: [u16; 256] = core::array::from_fn(|i| if i < nlen / 2 { u16::from_le_bytes([e[64 + 2 * i], e[65 + 2 * i]]) } else { 0 });
            let mut name = [0u8; 1024];
            let mut n = 0;
            for c in char::decode_utf16(units[..nlen / 2].iter().copied()).map(|c| c.unwrap_or('?')) {
                n += c.encode_utf8(&mut name[n..]).len();
            }
            f(core::str::from_utf8(&name[..n]).unwrap_or("?"), attrs, size);
            count += 1;
            if next == 0 {
                break;
            }
            o += next;
        }
    }
}

// `__chkstk`: called before a function allocates a stack frame larger than
// a page (RAX = frame size). It touches each page from the top down, so the
// stack's guard page is hit in order and the stack grows. Like Microsoft's,
// it changes no register except the flags and leaves RSP alone.
core::arch::global_asm!(
    ".globl __chkstk",
    "__chkstk:",
    "push rcx",
    "push rax",
    "cmp rax, 0x1000",
    "lea rcx, [rsp + 24]",
    "jb 2f",
    "1:",
    "sub rcx, 0x1000",
    "test qword ptr [rcx], rcx",
    "sub rax, 0x1000",
    "cmp rax, 0x1000",
    "ja 1b",
    "2:",
    "sub rcx, rax",
    "test qword ptr [rcx], rcx",
    "pop rax",
    "pop rcx",
    "ret",
);
