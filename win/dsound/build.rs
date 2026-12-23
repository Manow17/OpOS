//! Link settings of dsound.dll: no default libraries, our own entry point
//! and preferred base (see opos_winabi::dll), and the exports with
//! Windows's ordinals: the Windows SDK's dsound.lib imports by them.
//!
//! What is not Windows's (the entry point, the compiler's marker) is
//! numbered well after Windows's last, 12.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("DirectSoundCreate", 1),
    ("DirectSoundEnumerateA", 2),
    ("DirectSoundEnumerateW", 3),
    ("DllCanUnloadNow", 4),
    ("DllGetClassObject", 5),
    ("DirectSoundCaptureCreate", 6),
    ("DirectSoundCaptureEnumerateA", 7),
    ("DirectSoundCaptureEnumerateW", 8),
    ("GetDeviceID", 9),
    ("DirectSoundFullDuplexCreate", 10),
    ("DirectSoundCreate8", 11),
    ("DirectSoundCaptureCreate8", 12),
    ("DllMain", 100),
    ("_fltused", 101),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFB80000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
