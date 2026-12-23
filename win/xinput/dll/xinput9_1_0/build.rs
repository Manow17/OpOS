//! Link settings of xinput9_1_0.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports.

/// The exports with the ordinals Windows gives them.
const EXPORTS: &[(&str, u32)] = &[
    ("DllMain", 1),
    ("XInputGetCapabilities", 2),
    ("XInputGetDSoundAudioDeviceGuids", 3),
    ("XInputGetState", 4),
    ("XInputSetState", 5),
    // Not Windows's: kept away from its ordinals without names (101 to 109).
    ("_fltused", 1000),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFBF0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
