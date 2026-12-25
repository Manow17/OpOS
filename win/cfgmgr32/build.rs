//! Link settings of cfgmgr32.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 283.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("CM_Get_Child", 68),
    ("CM_Get_Depth", 84),
    ("CM_Get_DevNode_PropertyW", 90),
    ("CM_Get_DevNode_Registry_PropertyA", 94),
    ("CM_Get_DevNode_Registry_PropertyW", 95),
    ("CM_Get_DevNode_Status", 98),
    ("CM_Get_Device_IDA", 100),
    ("CM_Get_Device_IDW", 101),
    ("CM_Get_Device_ID_ListA", 104),
    ("CM_Get_Device_ID_ListW", 105),
    ("CM_Get_Device_ID_List_SizeA", 108),
    ("CM_Get_Device_ID_List_SizeW", 109),
    ("CM_Get_Device_ID_Size", 112),
    ("CM_Get_Device_Interface_ListA", 118),
    ("CM_Get_Device_Interface_ListW", 119),
    ("CM_Get_Device_Interface_List_SizeA", 122),
    ("CM_Get_Device_Interface_List_SizeW", 123),
    ("CM_Get_Device_Interface_PropertyW", 126),
    ("CM_Get_Parent", 148),
    ("CM_Get_Sibling", 157),
    ("CM_Get_Version", 159),
    ("CM_Locate_DevNodeA", 171),
    ("CM_Locate_DevNodeW", 172),
    ("CM_MapCrToWin32Err", 176),
    ("CM_Open_DevNode_Key", 187),
    ("CM_Open_Device_Interface_KeyW", 190),
    ("CM_Query_And_Remove_SubTreeW", 194),
    ("CM_Register_Notification", 212),
    ("CM_Set_DevNode_PropertyW", 232),
    ("CM_Setup_DevNode", 246),
    ("CM_Uninstall_DevNode", 249),
    ("CM_Unregister_Notification", 256),
    // Not Windows's.
    ("DllMain", 300),
    ("_fltused", 301),
    ("__CxxFrameHandler3", 302),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFD70000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
