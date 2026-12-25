//! OpOS's msvcrt.dll: the classic Microsoft C runtime, the default runtime
//! of MinGW programs. Everything is in [`opos_crt`], whose functions behave
//! the msvcrt way here, except the variadic functions below.
//!
//! Stable Rust cannot define C variadic functions, so `printf`, `scanf` and
//! friends
//! are small assembly functions. On x64 Windows every argument has an
//! 8-byte slot, the first four in registers with "home" slots reserved for
//! them by the caller just above the return address. Each trampoline
//! stores the variadic register arguments in their home slots, which makes
//! all variadic arguments consecutive in memory, and calls the `v` function
//! with a pointer to the first one (a `va_list`).

#![no_std]

use core::arch::global_asm;
use opos_crt as _;

mod cxx;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, reason: u32, reserved: usize) -> i32 {
    opos_crt::dll_main(reason, reserved, false)
}

/// `name(fixed..., ...)` calling `target(fixed..., va_list)`, for 1, 2, 3
/// or 4 fixed arguments. The frame is 40 bytes: home space for the call
/// (and, with 4 fixed arguments, the va_list as the callee's fifth
/// argument) and 16-byte alignment.
macro_rules! variadic {
    ($name:literal, 1, $target:path) => {
        variadic!(@ $name, $target,
            "mov [rsp + 16], rdx", "mov [rsp + 24], r8", "mov [rsp + 32], r9";
            "lea rdx, [rsp + 56]");
    };
    ($name:literal, 2, $target:path) => {
        variadic!(@ $name, $target, "mov [rsp + 24], r8", "mov [rsp + 32], r9"; "lea r8, [rsp + 64]");
    };
    ($name:literal, 3, $target:path) => {
        variadic!(@ $name, $target, "mov [rsp + 32], r9"; "lea r9, [rsp + 72]");
    };
    // The variadic arguments start in the caller's fifth slot.
    ($name:literal, 4, $target:path) => {
        variadic!(@ $name, $target, ; "lea rax, [rsp + 80]", "mov [rsp + 32], rax");
    };
    (@ $name:literal, $target:path, $($store:literal),*; $($va:literal),+) => {
        global_asm!(
            ".text",
            concat!(".globl ", $name),
            concat!(".def ", $name, "; .scl 2; .type 32; .endef"),
            concat!(".seh_proc ", $name),
            concat!($name, ":"),
            $($store,)*
            "sub rsp, 40",
            ".seh_stackalloc 40",
            ".seh_endprologue",
            $($va,)+
            "call {target}",
            "add rsp, 40",
            "ret",
            ".seh_endproc",
            target = sym $target,
        );
    };
}

use opos_crt::print as p;

variadic!("printf", 1, p::vprintf);
variadic!("wprintf", 1, p::vwprintf);
variadic!("_scprintf", 1, p::_vscprintf);
variadic!("_scwprintf", 1, p::_vscwprintf);
variadic!("fprintf", 2, p::vfprintf);
variadic!("fwprintf", 2, p::vfwprintf);
variadic!("sprintf", 2, p::vsprintf);
variadic!("_snprintf", 3, p::_vsnprintf);
variadic!("_snwprintf", 3, p::_vsnwprintf);
variadic!("_snprintf_s", 4, p::_vsnprintf_s);
variadic!("_printf_l", 2, p::_vprintf_l);
variadic!("_wprintf_l", 2, p::_vwprintf_l);
variadic!("_scprintf_l", 2, p::_vscprintf_l);
variadic!("_scwprintf_l", 2, p::_vscwprintf_l);
variadic!("_fprintf_l", 3, p::_vfprintf_l);
variadic!("_fwprintf_l", 3, p::_vfwprintf_l);
variadic!("_sprintf_l", 3, p::_vsprintf_l);
variadic!("_snprintf_l", 4, p::_vsnprintf_l);
variadic!("_snwprintf_l", 4, p::_vsnwprintf_l);

use opos_crt::scan as s;

variadic!("scanf", 1, s::ms_scanf);
variadic!("wscanf", 1, s::ms_wscanf);
variadic!("scanf_s", 1, s::ms_scanf_s);
variadic!("wscanf_s", 1, s::ms_wscanf_s);
variadic!("fscanf", 2, s::ms_fscanf);
variadic!("fwscanf", 2, s::ms_fwscanf);
variadic!("fscanf_s", 2, s::ms_fscanf_s);
variadic!("fwscanf_s", 2, s::ms_fwscanf_s);
variadic!("sscanf", 2, s::ms_sscanf);
variadic!("swscanf", 2, s::ms_swscanf);
variadic!("sscanf_s", 2, s::ms_sscanf_s);
variadic!("swscanf_s", 2, s::ms_swscanf_s);
variadic!("_scanf_l", 2, s::ms_scanf_l);
variadic!("_wscanf_l", 2, s::ms_wscanf_l);
variadic!("_scanf_s_l", 2, s::ms_scanf_s_l);
variadic!("_wscanf_s_l", 2, s::ms_wscanf_s_l);
variadic!("_snscanf", 3, s::ms_snscanf);
variadic!("_snwscanf", 3, s::ms_snwscanf);
variadic!("_snscanf_s", 3, s::ms_snscanf_s);
variadic!("_snwscanf_s", 3, s::ms_snwscanf_s);
variadic!("_fscanf_l", 3, s::ms_fscanf_l);
variadic!("_fwscanf_l", 3, s::ms_fwscanf_l);
variadic!("_fscanf_s_l", 3, s::ms_fscanf_s_l);
variadic!("_fwscanf_s_l", 3, s::ms_fwscanf_s_l);
variadic!("_sscanf_l", 3, s::ms_sscanf_l);
variadic!("_swscanf_l", 3, s::ms_swscanf_l);
variadic!("_sscanf_s_l", 3, s::ms_sscanf_s_l);
variadic!("_swscanf_s_l", 3, s::ms_swscanf_s_l);
variadic!("_snscanf_l", 4, s::ms_snscanf_l);
variadic!("_snwscanf_l", 4, s::ms_snwscanf_l);
variadic!("_snscanf_s_l", 4, s::ms_snscanf_s_l);
variadic!("_snwscanf_s_l", 4, s::ms_snwscanf_s_l);
