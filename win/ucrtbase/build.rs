//! Link settings of ucrtbase.dll: no default libraries, our own entry point
//! and preferred base (see opos_winabi::dll). `__C_specific_handler` is a
//! forwarder to ntdll's.
fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFA40000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    println!("cargo:rustc-cdylib-link-arg=/EXPORT:__C_specific_handler=ntdll.__C_specific_handler");
}
