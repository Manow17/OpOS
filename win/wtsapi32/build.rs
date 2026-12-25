//! Link settings of wtsapi32.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 78.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("WTSEnumerateProcessesW", 26),
    ("WTSEnumerateSessionsA", 29),
    ("WTSEnumerateSessionsW", 32),
    ("WTSFreeMemory", 33),
    ("WTSQuerySessionInformationA", 47),
    ("WTSQuerySessionInformationW", 48),
    ("WTSQueryUserToken", 51),
    ("WTSRegisterSessionNotification", 52),
    ("WTSSendMessageW", 55),
    ("WTSUnRegisterSessionNotification", 68),
    // Not Windows's.
    ("DllMain", 100),
    ("_fltused", 101),
    ("__CxxFrameHandler3", 102),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FF960000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
