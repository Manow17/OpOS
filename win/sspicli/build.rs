//! Link settings of sspicli.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 111.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("AcceptSecurityContext", 4),
    ("AcquireCredentialsHandleA", 5),
    ("AcquireCredentialsHandleW", 6),
    ("AddCredentialsA", 7),
    ("AddCredentialsW", 8),
    ("ApplyControlToken", 11),
    ("CompleteAuthToken", 14),
    ("DecryptMessage", 17),
    ("DeleteSecurityContext", 18),
    ("EncryptMessage", 21),
    ("EnumerateSecurityPackagesA", 22),
    ("EnumerateSecurityPackagesW", 23),
    ("ExportSecurityContext", 24),
    ("FreeContextBuffer", 25),
    ("FreeCredentialsHandle", 26),
    ("GetUserNameExA", 28),
    ("GetUserNameExW", 29),
    ("ImpersonateSecurityContext", 30),
    ("ImportSecurityContextA", 31),
    ("ImportSecurityContextW", 32),
    ("InitSecurityInterfaceA", 33),
    ("InitSecurityInterfaceW", 34),
    ("InitializeSecurityContextA", 35),
    ("InitializeSecurityContextW", 36),
    ("LsaCallAuthenticationPackage", 38),
    ("LsaConnectUntrusted", 40),
    ("LsaDeregisterLogonProcess", 41),
    ("LsaEnumerateLogonSessions", 42),
    ("LsaFreeReturnBuffer", 43),
    ("LsaGetLogonSessionData", 44),
    ("LsaLogonUser", 45),
    ("LsaLookupAuthenticationPackage", 46),
    ("MakeSignature", 51),
    ("QueryContextAttributesA", 52),
    ("QueryContextAttributesExA", 53),
    ("QueryContextAttributesExW", 54),
    ("QueryContextAttributesW", 55),
    ("QueryCredentialsAttributesA", 56),
    ("QueryCredentialsAttributesW", 59),
    ("QuerySecurityContextToken", 60),
    ("QuerySecurityPackageInfoA", 61),
    ("QuerySecurityPackageInfoW", 62),
    ("RevertSecurityContext", 63),
    ("SetContextAttributesA", 85),
    ("SetContextAttributesW", 86),
    ("SetCredentialsAttributesA", 87),
    ("SetCredentialsAttributesW", 88),
    ("SspiEncodeAuthIdentityAsStrings", 93),
    ("SspiFreeAuthIdentity", 98),
    ("SspiLocalFree", 102),
    ("VerifySignature", 111),
    // Not Windows's.
    ("DllMain", 200),
    ("_fltused", 201),
    ("__CxxFrameHandler3", 202),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FF920000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
