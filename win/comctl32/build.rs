//! Link settings of comctl32.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 423.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("InitCommonControls", 17),
    ("InitCommonControlsEx", 83),
    ("TaskDialog", 344),
    ("TaskDialogIndirect", 345),
    ("LoadIconMetric", 380),
    ("LoadIconWithScaleDown", 381),
    ("SetWindowSubclass", 410),
    ("GetWindowSubclass", 411),
    ("RemoveWindowSubclass", 412),
    ("DefSubclassProc", 413),
    // Not Windows's.
    ("DllMain", 500),
    ("_fltused", 501),
    ("__CxxFrameHandler3", 502),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FF9F0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
