//! Link settings of rpcrt4.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 1556.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("IUnknown_AddRef_Proxy", 1037),
    ("IUnknown_QueryInterface_Proxy", 1038),
    ("IUnknown_Release_Proxy", 1039),
    ("NdrDllCanUnloadNow", 1224),
    ("NdrDllGetClassObject", 1225),
    ("NdrDllRegisterProxy", 1226),
    ("NdrDllUnregisterProxy", 1227),
    ("NdrOleAllocate", 1286),
    ("NdrOleFree", 1287),
    ("RpcStringFreeA", 1537),
    ("RpcStringFreeW", 1538),
    ("UuidCompare", 1546),
    ("UuidCreate", 1547),
    ("UuidCreateNil", 1548),
    ("UuidCreateSequential", 1549),
    ("UuidEqual", 1550),
    ("UuidFromStringA", 1551),
    ("UuidFromStringW", 1552),
    ("UuidHash", 1553),
    ("UuidIsNil", 1554),
    ("UuidToStringA", 1555),
    ("UuidToStringW", 1556),
    // Not Windows's.
    ("DllMain", 1600),
    ("_fltused", 1601),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFDE0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
