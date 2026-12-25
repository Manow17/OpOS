//! Link settings of ncrypt.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 162.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("NCryptCreateClaim", 66),
    ("NCryptCreatePersistedKey", 67),
    ("NCryptDecrypt", 70),
    ("NCryptDeleteKey", 71),
    ("NCryptEncrypt", 75),
    ("NCryptEnumAlgorithms", 76),
    ("NCryptEnumKeys", 77),
    ("NCryptEnumStorageProviders", 78),
    ("NCryptExportKey", 79),
    ("NCryptFinalizeKey", 80),
    ("NCryptFreeBuffer", 81),
    ("NCryptFreeObject", 82),
    ("NCryptGetProperty", 83),
    ("NCryptImportKey", 85),
    ("NCryptIsAlgSupported", 86),
    ("NCryptOpenKey", 90),
    ("NCryptOpenStorageProvider", 92),
    ("NCryptSetProperty", 99),
    ("NCryptSignHash", 100),
    ("NCryptTranslateHandle", 106),
    ("NCryptVerifySignature", 110),
    // Not Windows's.
    ("DllMain", 200),
    ("_fltused", 201),
    ("__CxxFrameHandler3", 202),
];

/// Exports that are another DLL's functions of the same name.
const FORWARDED: &[(&str, &[(&str, u32)])] = &[
    (
        "bcrypt",
        &[
            ("BCryptCloseAlgorithmProvider", 3),
            ("BCryptCreateHash", 7),
            ("BCryptDecrypt", 10),
            ("BCryptDeriveKeyPBKDF2", 14),
            ("BCryptDestroyHash", 15),
            ("BCryptDestroyKey", 16),
            ("BCryptDuplicateHash", 18),
            ("BCryptDuplicateKey", 19),
            ("BCryptEncrypt", 21),
            ("BCryptEnumAlgorithms", 22),
            ("BCryptEnumProviders", 26),
            ("BCryptExportKey", 28),
            ("BCryptFinishHash", 30),
            ("BCryptFreeBuffer", 31),
            ("BCryptGenRandom", 32),
            ("BCryptGenerateSymmetricKey", 34),
            ("BCryptGetFipsAlgorithmMode", 35),
            ("BCryptGetProperty", 36),
            ("BCryptHash", 37),
            ("BCryptHashData", 38),
            ("BCryptImportKey", 39),
            ("BCryptImportKeyPair", 40),
            ("BCryptOpenAlgorithmProvider", 42),
            ("BCryptSetProperty", 56),
            ("BCryptVerifySignature", 60),
        ],
    ),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FF930000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
    for (dll, names) in FORWARDED {
        for (name, ordinal) in *names {
            println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}={dll}.{name},@{ordinal}");
        }
    }
}
