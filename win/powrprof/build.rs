//! Link settings of powrprof.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 139.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("CallNtPowerInformation", 1),
    ("GetPwrCapabilities", 13),
    ("PowerDeterminePlatformRole", 38),
    ("PowerDeterminePlatformRoleEx", 39),
    ("PowerGetActiveScheme", 43),
    ("PowerReadACValue", 59),
    ("PowerReadDCValue", 63),
    ("PowerRegisterForEffectivePowerModeNotifications", 82),
    ("PowerRegisterSuspendResumeNotification", 85),
    ("PowerSettingRegisterNotification", 105),
    ("PowerSettingUnregisterNotification", 107),
    ("PowerUnregisterFromEffectivePowerModeNotifications", 108),
    ("PowerUnregisterSuspendResumeNotification", 109),
    ("SetSuspendState", 135),
    // Not Windows's.
    ("DllMain", 200),
    ("_fltused", 201),
    ("__CxxFrameHandler3", 202),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FF950000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
