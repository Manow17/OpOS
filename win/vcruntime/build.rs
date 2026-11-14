//! Link settings of vcruntime140.dll. The string functions and the
//! exception-related entry points that ucrtbase.dll also has are exported
//! as forwarders to it; `__C_specific_handler` is ntdll's.
const FORWARDED: &[&str] = &[
    "memchr", "memcmp", "memcpy", "memmove", "memset", "strchr", "strrchr", "strstr", "wcschr", "wcsrchr", "wcsstr",
    "__current_exception", "__current_exception_context",
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFA50000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for name in FORWARDED {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=ucrtbase.{name}");
    }
    println!("cargo:rustc-cdylib-link-arg=/EXPORT:__C_specific_handler=ntdll.__C_specific_handler");
    // Both end the process as abort() does.
    println!("cargo:rustc-cdylib-link-arg=/EXPORT:_purecall=ucrtbase.abort");
    println!("cargo:rustc-cdylib-link-arg=/EXPORT:__std_terminate=ucrtbase.terminate");
}
