//! Link settings of xaudio2_9.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports.

/// Name and Windows's ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("XAudio2Create", 1),
    ("CreateAudioReverb", 2),
    ("CreateAudioVolumeMeter", 3),
    ("CreateFX", 4),
    ("X3DAudioCalculate", 5),
    ("X3DAudioInitialize", 6),
    ("CreateAudioReverbV2_8", 7),
    ("XAudio2CreateV2_9", 8),
    ("XAudio2CreateWithVersionInfo", 9),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFB90000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
