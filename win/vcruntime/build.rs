//! Link settings of vcruntime140.dll. The string functions that ucrtbase.dll
//! also has are exported as forwarders to it; `__C_specific_handler`,
//! `_local_unwind`, `setjmp` and `longjmp` are ntdll's.
const FORWARDED: &[&str] = &[
    "memchr", "memcmp", "memcpy", "memmove", "memset", "strchr", "strrchr", "strstr", "wcschr", "wcsrchr", "wcsstr",
    "_purecall", "_set_purecall_handler", "_get_purecall_handler",
];

/// Exported with `__vcrt_` in front, as forwarders to kernel32: the runtime's
/// way to call what old versions of Windows did not have.
const WIN32: &[&str] = &["GetModuleFileNameW", "GetModuleHandleW", "InitializeCriticalSectionEx", "LoadLibraryExW"];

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
    for name in WIN32 {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:__vcrt_{name}=kernel32.{name}");
    }
    println!("cargo:rustc-cdylib-link-arg=/EXPORT:__std_terminate=ucrtbase.terminate");
}
