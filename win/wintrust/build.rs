//! Link settings of wintrust.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 165.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("CryptCATAdminAcquireContext", 17),
    ("CryptCATAdminAcquireContext2", 18),
    ("CryptCATAdminAddCatalog", 19),
    ("CryptCATAdminCalcHashFromFileHandle", 20),
    ("CryptCATAdminCalcHashFromFileHandle2", 21),
    ("CryptCATAdminEnumCatalogFromHash", 23),
    ("CryptCATAdminReleaseCatalogContext", 25),
    ("CryptCATAdminReleaseContext", 26),
    ("CryptCATCatalogInfoFromContext", 38),
    ("CryptCATClose", 39),
    ("CryptCATEnumerateCatAttr", 41),
    ("CryptCATOpen", 48),
    ("WTHelperGetProvCertFromChain", 104),
    ("WTHelperGetProvSignerFromChain", 106),
    ("WTHelperProvDataFromStateData", 111),
    ("WinVerifyTrust", 148),
    ("WintrustSetRegPolicyFlags", 160),
    // Not Windows's.
    ("DllMain", 200),
    ("_fltused", 201),
    ("__CxxFrameHandler3", 202),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FF9E0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
