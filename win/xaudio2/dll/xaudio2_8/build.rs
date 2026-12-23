//! Link settings of xaudio2_8.dll: no code of its own. On Windows too all
//! of its exports lead into xaudio2_9.dll, so a program of 2.8 gets the
//! objects of 2.9.

/// Name, the name in xaudio2_9.dll and Windows's ordinal.
const FORWARDED: &[(&str, &str, u32)] = &[
    ("XAudio2Create", "XAudio2Create", 1),
    ("CreateAudioReverb", "CreateAudioReverbV2_8", 2),
    ("CreateAudioVolumeMeter", "CreateAudioVolumeMeter", 3),
    ("CreateFX", "CreateFX", 4),
    ("X3DAudioCalculate", "X3DAudioCalculate", 5),
    ("X3DAudioInitialize", "X3DAudioInitialize", 6),
    ("XAudio2CreateWithVersionInfo", "XAudio2CreateWithVersionInfo", 7),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFBA0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, target, ordinal) in FORWARDED {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=xaudio2_9.{target},@{ordinal}");
    }
}
