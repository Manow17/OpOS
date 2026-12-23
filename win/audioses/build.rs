//! Link settings of audioses.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports.

const EXPORTS: &[&str] = &[
    "DllCanUnloadNow",
    // mmdevapi.dll's way in.
    "OpOSAudioActivate",
    // OpOS's own, for win/tests/c/audpaced.c; piece 22 removes them.
    "OpOSStreamOpen",
    "OpOSStreamSetEvent",
    "OpOSStreamStart",
    "OpOSStreamStop",
    "OpOSStreamWrite",
    "OpOSStreamPadding",
    "OpOSStreamPosition",
    "OpOSStreamClose",
    "DllMain",
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFB70000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for name in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}");
    }
}
