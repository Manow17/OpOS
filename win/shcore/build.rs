//! Link settings of shcore.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 1000.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("GetCurrentProcessExplicitAppUserModelID", 9),
    ("GetDpiForMonitor", 10),
    ("GetProcessDpiAwareness", 14),
    ("GetScaleFactorForDevice", 16),
    ("GetScaleFactorForMonitor", 17),
    ("IStream_Copy", 18),
    ("IStream_Read", 19),
    ("IStream_Reset", 21),
    ("IStream_Size", 22),
    ("IStream_Write", 23),
    ("IsOS", 30),
    ("SHCreateMemStream", 42),
    ("SHCreateStreamOnFileA", 43),
    ("SHCreateStreamOnFileEx", 44),
    ("SHCreateStreamOnFileW", 45),
    ("SHDeleteEmptyKeyA", 49),
    ("SHDeleteEmptyKeyW", 50),
    ("SHDeleteKeyA", 51),
    ("SHDeleteKeyW", 52),
    ("SHDeleteValueA", 53),
    ("SHDeleteValueW", 54),
    ("SHGetValueA", 60),
    ("SHGetValueW", 61),
    ("SHQueryValueExA", 68),
    ("SHQueryValueExW", 69),
    ("SHRegGetValueA", 74),
    ("SHRegGetValueW", 75),
    ("SHSetValueA", 80),
    ("SHSetValueW", 81),
    ("SHStrDupA", 82),
    ("SHStrDupW", 83),
    ("SetCurrentProcessExplicitAppUserModelID", 92),
    ("SetProcessDpiAwareness", 93),
    // Not Windows's.
    ("DllMain", 1100),
    ("_fltused", 1101),
    ("__CxxFrameHandler3", 1102),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFD20000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
