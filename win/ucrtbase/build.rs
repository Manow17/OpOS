//! Link settings of ucrtbase.dll: no default libraries, our own entry point
//! and preferred base (see opos_winabi::dll).
fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFA40000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
}
