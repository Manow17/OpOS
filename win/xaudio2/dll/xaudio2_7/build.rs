//! Link settings of xaudio2_7.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports.

const EXPORTS: &[&str] = &["DllCanUnloadNow", "DllGetClassObject", "DllMain"];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFBB0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for name in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}");
    }
}
