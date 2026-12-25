//! Link settings of netapi32.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 298.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("DsGetDcNameW", 17),
    ("DsRoleFreeMemory", 30),
    ("DsRoleGetPrimaryDomainInformation", 31),
    ("NetApiBufferAllocate", 82),
    ("NetApiBufferFree", 83),
    ("NetApiBufferReallocate", 84),
    ("NetApiBufferSize", 85),
    ("NetFreeAadJoinInformation", 131),
    ("NetGetAadJoinInformation", 132),
    ("NetGetDCName", 134),
    ("NetGetJoinInformation", 136),
    ("NetGroupEnum", 142),
    ("NetGroupGetInfo", 143),
    ("NetLocalGroupAdd", 150),
    ("NetLocalGroupAddMembers", 152),
    ("NetLocalGroupDel", 153),
    ("NetLocalGroupDelMembers", 155),
    ("NetLocalGroupEnum", 156),
    ("NetLocalGroupGetInfo", 157),
    ("NetLocalGroupGetMembers", 158),
    ("NetShareEnum", 225),
    ("NetShareGetInfo", 227),
    ("NetUserAdd", 236),
    ("NetUserChangePassword", 237),
    ("NetUserDel", 238),
    ("NetUserEnum", 239),
    ("NetUserGetInfo", 241),
    ("NetUserGetLocalGroups", 242),
    ("NetUserModalsGet", 243),
    ("NetUserModalsSet", 244),
    ("NetUserSetInfo", 246),
    ("NetWkstaGetInfo", 250),
    ("Netbios", 259),
    // Not Windows's.
    ("DllMain", 300),
    ("_fltused", 301),
    ("__CxxFrameHandler3", 302),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FF970000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
