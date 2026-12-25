//! Link settings of setupapi.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 682.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("SetupCloseInfFile", 264),
    ("SetupDiBuildClassInfoList", 287),
    ("SetupDiCallClassInstaller", 291),
    ("SetupDiClassGuidsFromNameA", 294),
    ("SetupDiClassGuidsFromNameW", 297),
    ("SetupDiClassNameFromGuidA", 298),
    ("SetupDiClassNameFromGuidW", 301),
    ("SetupDiCreateDeviceInfoList", 305),
    ("SetupDiCreateDeviceInfoListExW", 307),
    ("SetupDiDestroyDeviceInfoList", 318),
    ("SetupDiEnumDeviceInfo", 321),
    ("SetupDiEnumDeviceInterfaces", 322),
    ("SetupDiGetClassDescriptionA", 332),
    ("SetupDiGetClassDescriptionW", 335),
    ("SetupDiGetClassDevsA", 338),
    ("SetupDiGetClassDevsExA", 339),
    ("SetupDiGetClassDevsExW", 340),
    ("SetupDiGetClassDevsW", 341),
    ("SetupDiGetDeviceInfoListClass", 356),
    ("SetupDiGetDeviceInstallParamsA", 359),
    ("SetupDiGetDeviceInstallParamsW", 360),
    ("SetupDiGetDeviceInstanceIdA", 361),
    ("SetupDiGetDeviceInstanceIdW", 362),
    ("SetupDiGetDeviceInterfaceDetailA", 364),
    ("SetupDiGetDeviceInterfaceDetailW", 365),
    ("SetupDiGetDeviceInterfacePropertyW", 367),
    ("SetupDiGetDevicePropertyW", 369),
    ("SetupDiGetDeviceRegistryPropertyA", 370),
    ("SetupDiGetDeviceRegistryPropertyW", 371),
    ("SetupDiOpenClassRegKey", 399),
    ("SetupDiOpenClassRegKeyExA", 400),
    ("SetupDiOpenClassRegKeyExW", 401),
    ("SetupDiOpenDevRegKey", 402),
    ("SetupDiOpenDeviceInfoA", 403),
    ("SetupDiOpenDeviceInfoW", 404),
    ("SetupDiOpenDeviceInterfaceA", 405),
    ("SetupDiOpenDeviceInterfaceW", 407),
    ("SetupDiRemoveDevice", 410),
    ("SetupDiSetClassInstallParamsA", 422),
    ("SetupDiSetClassInstallParamsW", 423),
    ("SetupDiSetDeviceRegistryPropertyA", 433),
    ("SetupDiSetDeviceRegistryPropertyW", 434),
    ("SetupFindFirstLineA", 447),
    ("SetupFindFirstLineW", 448),
    ("SetupFindNextLine", 449),
    ("SetupFindNextMatchLineA", 450),
    ("SetupFindNextMatchLineW", 451),
    ("SetupGetFieldCount", 457),
    ("SetupGetIntField", 473),
    ("SetupGetLineByIndexA", 474),
    ("SetupGetLineByIndexW", 475),
    ("SetupGetLineCountA", 476),
    ("SetupGetLineCountW", 477),
    ("SetupGetLineTextA", 478),
    ("SetupGetLineTextW", 479),
    ("SetupGetMultiSzFieldA", 480),
    ("SetupGetMultiSzFieldW", 481),
    ("SetupGetStringFieldA", 489),
    ("SetupGetStringFieldW", 490),
    ("SetupOpenInfFileA", 521),
    ("SetupOpenInfFileW", 522),
    // Not Windows's.
    ("DllMain", 700),
    ("_fltused", 701),
    ("__CxxFrameHandler3", 702),
];

/// Exports that are another DLL's functions of the same name.
const FORWARDED: &[(&str, &[(&str, u32)])] = &[
    (
        "cfgmgr32",
        &[
            ("CM_Get_Child", 61),
            ("CM_Get_Depth", 73),
            ("CM_Get_DevNode_Registry_PropertyA", 79),
            ("CM_Get_DevNode_Registry_PropertyW", 80),
            ("CM_Get_DevNode_Status", 83),
            ("CM_Get_Device_IDA", 85),
            ("CM_Get_Device_IDW", 86),
            ("CM_Get_Device_ID_ListA", 89),
            ("CM_Get_Device_ID_ListW", 90),
            ("CM_Get_Device_ID_List_SizeA", 93),
            ("CM_Get_Device_ID_List_SizeW", 94),
            ("CM_Get_Device_ID_Size", 97),
            ("CM_Get_Device_Interface_ListA", 103),
            ("CM_Get_Device_Interface_ListW", 104),
            ("CM_Get_Device_Interface_List_SizeA", 107),
            ("CM_Get_Device_Interface_List_SizeW", 108),
            ("CM_Get_Parent", 129),
            ("CM_Get_Sibling", 138),
            ("CM_Get_Version", 140),
            ("CM_Locate_DevNodeA", 151),
            ("CM_Locate_DevNodeW", 152),
            ("CM_Open_DevNode_Key", 165),
        ],
    ),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFD60000000"] {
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
