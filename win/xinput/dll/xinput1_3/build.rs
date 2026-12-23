//! Link settings of xinput1_3.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports.

/// The exports with the ordinals Windows gives them.
const EXPORTS: &[(&str, u32)] = &[
    ("DllMain", 1),
    ("XInputGetState", 2),
    ("XInputSetState", 3),
    ("XInputGetCapabilities", 4),
    ("XInputEnable", 5),
    ("XInputGetDSoundAudioDeviceGuids", 6),
    ("XInputGetBatteryInformation", 7),
    ("XInputGetKeystroke", 8),
    // Not Windows's: kept away from its ordinals without names (101 to 109).
    ("_fltused", 1000),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFBE0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
    println!("cargo:rustc-cdylib-link-arg=/EXPORT:xinput_ordinal_100,@100,NONAME");
}
