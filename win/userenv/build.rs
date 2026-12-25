//! Link settings of userenv.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 1000.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("CreateAppContainerProfile", 108),
    ("CreateEnvironmentBlock", 109),
    ("DeleteAppContainerProfile", 111),
    ("DeriveAppContainerSidFromAppContainerName", 114),
    ("DestroyEnvironmentBlock", 116),
    ("EnterCriticalPolicySection", 121),
    ("ExpandEnvironmentStringsForUserA", 123),
    ("ExpandEnvironmentStringsForUserW", 124),
    ("GetAllUsersProfileDirectoryA", 129),
    ("GetAllUsersProfileDirectoryW", 130),
    ("GetDefaultUserProfileDirectoryA", 136),
    ("GetDefaultUserProfileDirectoryW", 138),
    ("GetProfileType", 144),
    ("GetProfilesDirectoryA", 145),
    ("GetProfilesDirectoryW", 146),
    ("GetUserProfileDirectoryA", 147),
    ("GetUserProfileDirectoryW", 148),
    ("LeaveCriticalPolicySection", 150),
    ("RegisterGPNotification", 158),
    ("UnregisterGPNotification", 165),
    // Not Windows's.
    ("DllMain", 1100),
    ("_fltused", 1101),
    ("__CxxFrameHandler3", 1102),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFDF0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
