//! Link settings of vcruntime140.dll. The string functions and the
//! exception-related entry points that ucrtbase.dll also has are exported
//! as forwarders to it; `__C_specific_handler`, `_local_unwind`, `setjmp`
//! and `longjmp` are ntdll's.
const FORWARDED: &[&str] = &[
    "memchr", "memcmp", "memcpy", "memmove", "memset", "strchr", "strrchr", "strstr", "wcschr", "wcsrchr", "wcsstr",
    "__current_exception", "__current_exception_context",
];

/// Exported as forwarders to ntdll: (export, ntdll's name).
const NTDLL: &[(&str, &str)] = &[
    ("__C_specific_handler", "__C_specific_handler"),
    ("_local_unwind", "_local_unwind"),
    ("__intrinsic_setjmp", "_setjmp"),
    ("__intrinsic_setjmpex", "_setjmpex"),
    ("longjmp", "longjmp"),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFA50000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for name in FORWARDED {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=ucrtbase.{name}");
    }
    for (name, target) in NTDLL {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=ntdll.{target}");
    }
    // Both end the process as abort() does.
    println!("cargo:rustc-cdylib-link-arg=/EXPORT:_purecall=ucrtbase.abort");
    println!("cargo:rustc-cdylib-link-arg=/EXPORT:__std_terminate=ucrtbase.terminate");
}
