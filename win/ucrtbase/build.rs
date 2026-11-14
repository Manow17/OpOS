//! Link settings of ucrtbase.dll: no default libraries, our own entry point
//! and preferred base (see opos_winabi::dll). `__C_specific_handler`,
//! `_local_unwind`, `setjmp` and `longjmp` are forwarders to ntdll's.

/// Exported as forwarders to ntdll: (export, ntdll's name).
const NTDLL: &[(&str, &str)] = &[
    ("__C_specific_handler", "__C_specific_handler"),
    ("_local_unwind", "_local_unwind"),
    ("__intrinsic_setjmp", "_setjmp"),
    ("__intrinsic_setjmpex", "_setjmpex"),
    ("longjmp", "longjmp"),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFA40000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, target) in NTDLL {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=ntdll.{target}");
    }
}
