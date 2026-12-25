//! Link settings of psapi.dll: no code of its own. Programs that link
//! psapi.lib for an older Windows (PSAPI_VERSION 1, MinGW's default for
//! some targets) import these names from psapi.dll; Windows forwards
//! them to kernel32's K32 functions, and so does OpOS.
const FORWARDED: &[(&str, &str)] = &[
    ("EnumProcesses", "K32EnumProcesses"),
    ("GetProcessMemoryInfo", "K32GetProcessMemoryInfo"),
    ("GetPerformanceInfo", "K32GetPerformanceInfo"),
    ("GetProcessImageFileNameA", "K32GetProcessImageFileNameA"),
    ("GetProcessImageFileNameW", "K32GetProcessImageFileNameW"),
    ("GetMappedFileNameA", "K32GetMappedFileNameA"),
    ("GetMappedFileNameW", "K32GetMappedFileNameW"),
    ("EmptyWorkingSet", "K32EmptyWorkingSet"),
    ("QueryWorkingSetEx", "K32QueryWorkingSetEx"),
    ("EnumProcessModules", "K32EnumProcessModules"),
    ("EnumProcessModulesEx", "K32EnumProcessModulesEx"),
    ("GetModuleBaseNameA", "K32GetModuleBaseNameA"),
    ("GetModuleBaseNameW", "K32GetModuleBaseNameW"),
    ("GetModuleInformation", "K32GetModuleInformation"),
    ("GetModuleFileNameExA", "K32GetModuleFileNameExA"),
    ("GetModuleFileNameExW", "K32GetModuleFileNameExW"),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFAB0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, target) in FORWARDED {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=kernel32.{target}");
    }
}
