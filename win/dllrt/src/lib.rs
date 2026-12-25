//! What every OpOS system DLL needs from the compiler's side.
//!
//! The DLLs are `#![no_std]` with no C runtime, so the compiler's implicit
//! calls and markers have to come from somewhere:
//!
//! * `__chkstk`, the stack probe for frames larger than a page;
//! * `_fltused`, the marker MSVC-style objects reference when they use
//!   floating point;
//! * the panic handler: a Rust panic inside a system DLL is a bug in OpOS,
//!   so it prints the message to the kernel log and ends the process with
//!   [`STATUS_DLL_PANIC`].

#![no_std]

use core::arch::{asm, global_asm};
use core::fmt::{self, Write};
use opos_winabi::sys;

/// Exit status of a process whose system DLL panicked.
pub const STATUS_DLL_PANIC: i32 = 0xE000_0002u32 as i32;

// `__chkstk`: RAX = frame size. Touches each page from the top down so the
// stack grows in order; changes no register except the flags.
global_asm!(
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

/// Marks the use of floating point (referenced by the compiler).
#[used]
#[unsafe(export_name = "_fltused")]
static FLTUSED: i32 = 0;

/// A system call with up to four register arguments (no ntdll needed).
///
/// # Safety
/// The arguments must be valid for system call `number`.
pub unsafe fn syscall4(number: u32, a: usize, b: usize, c: usize, d: usize) -> i32 {
    let status: u64;
    // SAFETY: the kernel's system call ABI; rcx and r11 are clobbered by
    // `syscall` itself.
    unsafe {
        asm!("syscall",
             inlateout("rax") u64::from(number) => status, in("r10") a, in("rdx") b, in("r8") c, in("r9") d,
             lateout("rcx") _, lateout("r11") _, options(nostack));
    }
    status as i32
}

/// Fills `buf` with bytes from the kernel's ChaCha20 generator
/// (`OpGenRandom`), the source of `RtlGenRandom` and `rand_s`. An error, the
/// kernel's status, means that they are not all random: that must not pass
/// for success. (The buffer is a program's, which may be no memory at all.)
pub fn gen_random(buf: &mut [u8]) -> Result<(), i32> {
    buf.chunks_mut(1 << 30).try_for_each(|chunk| {
        // SAFETY: the kernel checks the buffer.
        let status = unsafe { syscall4(sys::OP_GEN_RANDOM, chunk.as_mut_ptr() as usize, chunk.len(), 0, 0) };
        if status < 0 { Err(status) } else { Ok(()) }
    })
}

/// `N` random bytes.
pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    gen_random(&mut b).expect("random bytes for memory of its own");
    b
}

/// Writes text to the kernel log (one line per `\n`).
pub fn debug_print(s: &str) {
    // SAFETY: a valid buffer.
    unsafe { syscall4(sys::OP_DEBUG_PRINT, s.as_ptr() as usize, s.len(), 0, 0) };
}

/// A fixed buffer for formatting log lines without allocating.
pub struct LineBuf {
    buf: [u8; 512],
    len: usize,
}

impl LineBuf {
    pub const fn new() -> Self {
        Self { buf: [0; 512], len: 0 }
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("<log line>")
    }
}

impl Default for LineBuf {
    fn default() -> Self {
        Self::new()
    }
}

impl Write for LineBuf {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for &b in s.as_bytes() {
            if self.len < self.buf.len() {
                self.buf[self.len] = b;
                self.len += 1;
            }
        }
        Ok(())
    }
}

/// Formats a line into the kernel log.
pub fn log(args: fmt::Arguments) {
    let mut l = LineBuf::new();
    let _ = l.write_fmt(args);
    debug_print(l.as_str());
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    log(format_args!("system DLL panic: {info}"));
    loop {
        // SAFETY: terminating the current process (-1).
        unsafe { syscall4(sys::NT_TERMINATE_PROCESS, usize::MAX, STATUS_DLL_PANIC as u32 as usize, 0, 0) };
    }
}
