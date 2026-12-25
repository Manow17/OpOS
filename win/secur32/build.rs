//! Link settings of secur32.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 98.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    // Not Windows's.
    ("DllMain", 100),
    ("_fltused", 101),
];

/// Exports that are another DLL's functions of the same name.
const FORWARDED: &[(&str, &[(&str, u32)])] = &[
    (
        "sspicli",
        &[
            ("AcceptSecurityContext", 1),
            ("AcquireCredentialsHandleA", 2),
            ("AcquireCredentialsHandleW", 3),
            ("AddCredentialsA", 4),
            ("AddCredentialsW", 5),
            ("ApplyControlToken", 8),
            ("CompleteAuthToken", 11),
            ("DecryptMessage", 14),
            ("DeleteSecurityContext", 15),
            ("EncryptMessage", 18),
            ("EnumerateSecurityPackagesA", 19),
            ("EnumerateSecurityPackagesW", 20),
            ("ExportSecurityContext", 21),
            ("FreeContextBuffer", 22),
            ("FreeCredentialsHandle", 23),
            ("GetUserNameExA", 27),
            ("GetUserNameExW", 28),
            ("ImpersonateSecurityContext", 29),
            ("ImportSecurityContextA", 30),
            ("ImportSecurityContextW", 31),
            ("InitSecurityInterfaceA", 32),
            ("InitSecurityInterfaceW", 33),
            ("InitializeSecurityContextA", 34),
            ("InitializeSecurityContextW", 35),
            ("LsaCallAuthenticationPackage", 36),
            ("LsaConnectUntrusted", 37),
            ("LsaDeregisterLogonProcess", 38),
            ("LsaEnumerateLogonSessions", 39),
            ("LsaFreeReturnBuffer", 40),
            ("LsaGetLogonSessionData", 41),
            ("LsaLogonUser", 42),
            ("LsaLookupAuthenticationPackage", 43),
            ("MakeSignature", 47),
            ("QueryContextAttributesA", 48),
            ("QueryContextAttributesW", 49),
            ("QueryCredentialsAttributesA", 50),
            ("QueryCredentialsAttributesW", 51),
            ("QuerySecurityContextToken", 52),
            ("QuerySecurityPackageInfoA", 53),
            ("QuerySecurityPackageInfoW", 54),
            ("RevertSecurityContext", 55),
            ("SetContextAttributesA", 74),
            ("SetContextAttributesW", 75),
            ("SetCredentialsAttributesA", 76),
            ("SetCredentialsAttributesW", 77),
            ("SspiEncodeAuthIdentityAsStrings", 81),
            ("SspiFreeAuthIdentity", 85),
            ("SspiLocalFree", 88),
            ("VerifySignature", 98),
        ],
    ),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FF910000000"] {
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
