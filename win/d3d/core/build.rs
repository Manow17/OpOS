//! Link settings of opd3d.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll). Beside a program on Windows (the
//! feature `host`) it is an ordinary Rust DLL.

fn main() {
    if std::env::var_os("CARGO_FEATURE_HOST").is_none() {
        for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFC20000000"] {
            println!("cargo:rustc-cdylib-link-arg={arg}");
        }
    }
}
