//! Link settings of user32.dll: no default libraries, our own entry point
//! and preferred base (see opos_winabi::dll), and the variadic
//! `wsprintfA`/`wsprintfW`, which are assembly (src/lib.rs) and so are
//! exported by name here.
const ENTRY: &str = "/ENTRY:DllMain";
const BASE: &str = "/BASE:0x7FFA70000000";
fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", ENTRY, BASE] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for name in ["wsprintfA", "wsprintfW"] {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}");
    }
}