//! What the C++ runtime has of the system: the frame handler's view of the
//! dispatcher, and the few functions of kernel32 and ucrtbase it calls.

use core::ffi::c_void;
pub use opos_rtl::unwind::Context;
pub use opos_winabi::exception::Record;

/// DISPATCHER_CONTEXT (winnt.h's): what the exception dispatcher or the
/// unwinder tells a frame's language handler about the frame.
#[repr(C)]
pub struct Dc {
    /// The return address into the frame's function (for the frame that
    /// raised, the instruction that did).
    pub control_pc: u64,
    pub image_base: u64,
    /// Its RUNTIME_FUNCTION entry.
    pub function_entry: *const u32,
    pub establisher_frame: u64,
    /// Where an unwind continues (unwinding only).
    pub target_ip: u64,
    /// The context of the frame: `RtlUnwindEx` may be given it.
    pub context: *mut Context,
    pub language_handler: usize,
    pub handler_data: usize,
    pub history_table: *mut u8,
    /// What the handler may use to remember where it was; the C++ handler
    /// of newer compilers keeps a frame's unwind state in it.
    pub scope_index: u32,
    pub fill: u32,
}

impl Dc {
    /// The RVA of the start of the function this frame is in.
    ///
    /// # Safety
    /// `function_entry` is the RUNTIME_FUNCTION the dispatcher found.
    pub unsafe fn function_start(&self) -> u32 {
        // SAFETY: the caller's contract; BeginAddress is its first field.
        unsafe { *self.function_entry }
    }
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn RaiseException(code: u32, flags: u32, count: u32, args: *const usize);
    pub fn RtlUnwindEx(target_frame: u64, target_ip: u64, record: *mut Record, return_value: u64, context: *mut Context, history: *mut u8);
    pub fn RtlPcToFileHeader(pc: usize, base: *mut usize) -> usize;
}

#[link(name = "ucrtbase", kind = "raw-dylib")]
unsafe extern "C" {
    /// `std::terminate`'s end: calls the program's terminate handler, then
    /// ends the process.
    pub fn terminate() -> !;
    pub fn abort() -> !;
    pub fn malloc(n: usize) -> *mut c_void;
    pub fn free(p: *mut c_void);
}

/// `__fastfail(code)`: ends the process at once.
pub fn fast_fail(code: u32) -> ! {
    // SAFETY: int 0x29 never returns.
    unsafe { core::arch::asm!("int 0x29", in("ecx") code, options(noreturn, nostack)) }
}

/// The thread's stack limits from its TEB: (low, high).
pub fn stack_limits() -> (u64, u64) {
    let (high, low): (u64, u64);
    // SAFETY: gs:[0x30] is the TEB's own address; NT_TIB's StackBase (8) and
    // StackLimit (0x10).
    unsafe {
        core::arch::asm!(
            "mov {t}, gs:[0x30]",
            "mov {h}, [{t} + 8]",
            "mov {l}, [{t} + 0x10]",
            t = out(reg) _, h = out(reg) high, l = out(reg) low,
            options(nostack, readonly, preserves_flags),
        );
    }
    (low, high)
}

/// `__except_validate_context_record`: a context record from an exception's
/// ExceptionInformation must have a stack pointer in the thread's stack,
/// else the process is ended (FAST_FAIL_INVALID_SET_OF_CONTEXT).
pub fn validate_context(context: *const Context) {
    // SAFETY: the dispatcher's or the unwinder's context.
    let rsp = unsafe { (context as *const u8).add(opos_winabi::context::RSP).cast::<u64>().read_unaligned() };
    let (low, high) = stack_limits();
    if rsp < low || rsp > high {
        fast_fail(13);
    }
}
