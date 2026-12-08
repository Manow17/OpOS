//! Link settings of kernel32.dll: no default libraries, our own entry point
//! and preferred base (see opos_winabi::dll).
const ENTRY: &str = "/ENTRY:DllMain";
const BASE: &str = "/BASE:0x7FFA10000000";

/// Exported as forwarders to ntdll's functions of the same name.
/// `RtlCaptureContext` records its caller's registers, so it cannot sit
/// behind a call in kernel32 (Windows' kernel32 jumps straight to ntdll).
/// A Rust wrapper cannot call an ntdll import of its own export name
/// either: with `#[link_name]` the import is the same symbol as the
/// wrapper, and the call becomes a jump to itself.
const NTDLL: &[&str] = &[
    "RtlCaptureContext",
    "RtlCaptureStackBackTrace",
    "RtlLookupFunctionEntry",
    "RtlPcToFileHeader",
    "RtlRaiseException",
    "RtlRestoreContext",
    "RtlUnwind",
    "RtlUnwindEx",
    "RtlVirtualUnwind",
    "_local_unwind",
];

/// Exported as forwarders to ntdll's functions of another name, as
/// Windows' kernel32 does.
const NTDLL_RENAMED: &[(&str, &str)] = &[
    ("AddVectoredExceptionHandler", "RtlAddVectoredExceptionHandler"),
    ("RemoveVectoredExceptionHandler", "RtlRemoveVectoredExceptionHandler"),
    ("AddVectoredContinueHandler", "RtlAddVectoredContinueHandler"),
    ("RemoveVectoredContinueHandler", "RtlRemoveVectoredContinueHandler"),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", ENTRY, BASE] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for name in NTDLL {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=ntdll.{name}");
    }
    for (name, target) in NTDLL_RENAMED {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=ntdll.{target}");
    }
}
