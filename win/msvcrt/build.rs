//! Link settings of msvcrt.dll: no default libraries, our own entry point
//! and preferred base (see opos_winabi::dll), and the variadic functions,
//! which are assembly (src/lib.rs) and so are exported by name here.
//! `__C_specific_handler`, `_local_unwind`, `setjmp` and `longjmp` are
//! forwarders to ntdll's.
const VARIADIC: &[&str] = &["printf", "wprintf", "_scprintf", "_scwprintf", "fprintf", "fwprintf", "sprintf", "_snprintf", "_snwprintf", "_snprintf_s"];

/// Exported as forwarders to ntdll's functions of the same name.
const NTDLL: &[&str] = &["__C_specific_handler", "_local_unwind", "_setjmp", "_setjmpex", "longjmp"];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFA30000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for name in VARIADIC {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}");
    }
    for name in NTDLL {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=ntdll.{name}");
    }
}
