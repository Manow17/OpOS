//! Link settings of dbghelp.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 1368.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("EnumerateLoadedModules64", 1136),
    ("EnumerateLoadedModulesW64", 1139),
    ("ImageDirectoryEntryToData", 1151),
    ("ImageDirectoryEntryToDataEx", 1152),
    ("ImageNtHeader", 1153),
    ("ImageRvaToSection", 1154),
    ("ImageRvaToVa", 1155),
    ("ImagehlpApiVersion", 1156),
    ("MakeSureDirectoryPathExists", 1158),
    ("MiniDumpWriteDump", 1160),
    ("StackWalk64", 1175),
    ("StackWalkEx", 1176),
    ("SymCleanup", 1183),
    ("SymEnumSymbols", 1196),
    ("SymEnumSymbolsW", 1201),
    ("SymEnumerateModules64", 1207),
    ("SymEnumerateModulesW64", 1208),
    ("SymFromAddr", 1219),
    ("SymFromAddrW", 1220),
    ("SymFromName", 1225),
    ("SymFromNameW", 1226),
    ("SymFunctionTableAccess64", 1230),
    ("SymGetLineFromAddr64", 1237),
    ("SymGetLineFromAddrW64", 1238),
    ("SymGetModuleBase64", 1251),
    ("SymGetModuleInfo64", 1253),
    ("SymGetModuleInfoW64", 1255),
    ("SymGetOptions", 1257),
    ("SymGetSearchPath", 1261),
    ("SymGetSearchPathW", 1262),
    ("SymGetSymFromAddr64", 1278),
    ("SymGetSymFromName64", 1280),
    ("SymInitialize", 1292),
    ("SymInitializeW", 1293),
    ("SymLoadModule64", 1295),
    ("SymLoadModuleEx", 1296),
    ("SymLoadModuleExW", 1297),
    ("SymMatchString", 1300),
    ("SymMatchStringA", 1301),
    ("SymMatchStringW", 1302),
    ("SymRefreshModuleList", 1308),
    ("SymRegisterCallback64", 1310),
    ("SymRegisterCallbackW64", 1311),
    ("SymRegisterFunctionEntryCallback64", 1313),
    ("SymSetOptions", 1320),
    ("SymSetSearchPath", 1325),
    ("SymSetSearchPathW", 1326),
    ("SymUnloadModule64", 1346),
    ("UnDecorateSymbolName", 1347),
    ("UnDecorateSymbolNameW", 1348),
    // Not Windows's.
    ("DllMain", 1400),
    ("_fltused", 1401),
    ("__CxxFrameHandler3", 1402),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFD80000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
