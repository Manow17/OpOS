//! Link settings of advapi32.dll: no default libraries, our own entry point
//! and preferred base (see opos_winabi::dll).
const ENTRY: &str = "/ENTRY:DllMain";
const BASE: &str = "/BASE:0x7FFA20000000";
fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", ENTRY, BASE] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
}
