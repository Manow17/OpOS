//! Link settings of pdh.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 119.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("PdhAddCounterA", 1),
    ("PdhAddCounterW", 2),
    ("PdhAddEnglishCounterA", 3),
    ("PdhAddEnglishCounterW", 4),
    ("PdhCloseQuery", 14),
    ("PdhCollectQueryData", 15),
    ("PdhCollectQueryDataEx", 16),
    ("PdhGetFormattedCounterArrayA", 60),
    ("PdhGetFormattedCounterArrayW", 61),
    ("PdhGetFormattedCounterValue", 62),
    ("PdhOpenQueryA", 79),
    ("PdhOpenQueryW", 81),
    ("PdhRemoveCounter", 88),
    // Not Windows's.
    ("DllMain", 200),
    ("_fltused", 201),
    ("__CxxFrameHandler3", 202),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FF990000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
