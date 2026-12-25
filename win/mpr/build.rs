//! Link settings of mpr.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 85.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("WNetAddConnection2A", 15),
    ("WNetAddConnection2W", 16),
    ("WNetCancelConnection2W", 24),
    ("WNetCloseEnum", 28),
    ("WNetEnumResourceA", 37),
    ("WNetEnumResourceW", 38),
    ("WNetGetConnectionA", 45),
    ("WNetGetConnectionW", 46),
    ("WNetGetResourceInformationW", 61),
    ("WNetGetResourceParentW", 63),
    ("WNetGetUniversalNameA", 65),
    ("WNetGetUniversalNameW", 66),
    ("WNetOpenEnumA", 70),
    ("WNetOpenEnumW", 71),
    // Not Windows's.
    ("DllMain", 100),
    ("_fltused", 101),
    ("__CxxFrameHandler3", 102),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FF980000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
