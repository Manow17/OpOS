//! Link settings of version.dll: no default libraries, our own entry point
//! and preferred base (see opos_winabi::dll). The names of languages are
//! kernel32's, and forwarded to it as on Windows.
const ENTRY: &str = "/ENTRY:DllMain";
const BASE: &str = "/BASE:0x7FFA80000000";
fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", ENTRY, BASE] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for name in ["VerLanguageNameA", "VerLanguageNameW"] {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=kernel32.{name}");
    }
}
