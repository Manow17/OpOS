//! Link settings of xaudio2_7.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports.

/// Name and Windows's ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("DllCanUnloadNow", 1),
    ("DllGetClassObject", 2),
    ("DllRegisterServer", 3),
    ("DllUnregisterServer", 4),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFBB0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
