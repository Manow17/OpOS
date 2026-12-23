//! What the mixer uses from kernel32 and ntdll beside the audio client's
//! calls (`opos_audioclient::nt`).

use core::ffi::c_void;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetCommandLineA() -> *const u8;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtSetInformationThread(thread: usize, class: u32, value: *const c_void, len: u32) -> i32;
}

const THIS_THREAD: usize = -2isize as usize;

pub fn exit(code: u32) -> ! {
    // SAFETY: a plain call.
    unsafe { ExitProcess(code) }
}

/// Whether the command line ends with the word `word`.
pub fn argument_is(word: &str) -> bool {
    // SAFETY: kernel32 keeps the zero-terminated command line.
    let line = unsafe { core::ffi::CStr::from_ptr(GetCommandLineA().cast()) };
    line.to_str().is_ok_and(|l| l.split_whitespace().skip(1).last() == Some(word))
}

/// The mixing thread's priority, above every ordinary program's, and that of
/// the thread that maps the rings for it.
pub const MIXING: u32 = 24;
pub const MAPPING: u32 = 23;

/// Asks for `priority` for this thread. The kernel gives it only to the
/// mixer it started itself; refused, the thread stays an ordinary one and
/// works all the same.
pub fn set_priority(priority: u32) {
    /// OpOS's own class: the priority, or 0 for the ordinary one.
    const THREAD_MIXER_PRIORITY: u32 = 0x4F01;
    // SAFETY: this thread, and a value alive during the call.
    unsafe { NtSetInformationThread(THIS_THREAD, THREAD_MIXER_PRIORITY, (&raw const priority).cast(), 4) };
}

/// Makes this thread's floating point treat the tiniest numbers as 0. They
/// are far below what a device can play, and on many processors a hundred
/// times slower to compute with.
pub fn flush_denormals() {
    let mut mxcsr = 0u32;
    // SAFETY: only the two flags for denormal numbers (FTZ and DAZ) change.
    unsafe {
        core::arch::asm!("stmxcsr [{}]", in(reg) &raw mut mxcsr, options(nostack, preserves_flags));
        mxcsr |= 0x8040;
        core::arch::asm!("ldmxcsr [{}]", in(reg) &raw const mxcsr, options(nostack, readonly, preserves_flags));
    }
}
