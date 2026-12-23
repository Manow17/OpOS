//! Link settings of x3daudio1_7.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports.

/// Name and Windows's ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("X3DAudioCalculate", 1),
    ("X3DAudioInitialize", 2),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFBC0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
