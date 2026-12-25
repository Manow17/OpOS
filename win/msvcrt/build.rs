//! Link settings of msvcrt.dll: no default libraries, our own entry point
//! and preferred base (see opos_winabi::dll), and the variadic functions,
//! which are assembly (src/lib.rs) and so are exported by name here.
//! `__C_specific_handler`, `_local_unwind`, `setjmp` and `longjmp` are
//! forwarders to ntdll's.
const VARIADIC: &[&str] = &[
    "printf", "wprintf", "_scprintf", "_scwprintf", "fprintf", "fwprintf", "sprintf", "_snprintf", "_snwprintf", "_snprintf_s",
    "_printf_l", "_wprintf_l", "_scprintf_l", "_scwprintf_l", "_fprintf_l", "_fwprintf_l", "_sprintf_l", "_snprintf_l", "_snwprintf_l",
    "scanf", "wscanf", "scanf_s", "wscanf_s", "fscanf", "fwscanf", "fscanf_s", "fwscanf_s", "sscanf", "swscanf", "sscanf_s", "swscanf_s",
    "_scanf_l", "_wscanf_l", "_scanf_s_l", "_wscanf_s_l", "_snscanf", "_snwscanf", "_snscanf_s", "_snwscanf_s", "_fscanf_l", "_fwscanf_l",
    "_fscanf_s_l", "_fwscanf_s_l", "_sscanf_l", "_swscanf_l", "_sscanf_s_l", "_swscanf_s_l", "_snscanf_l", "_snwscanf_l", "_snscanf_s_l",
    "_snwscanf_s_l",
];

/// Exported under a second name: msvcrt's names without a number are the
/// 64-bit functions, and some functions have a C++ name. (export, function)
const ALIASES: &[(&str, &str)] = &[
    ("time", "_time64"),
    ("ctime", "_ctime64"),
    ("_wctime", "_wctime64"),
    ("gmtime", "_gmtime64"),
    ("localtime", "_localtime64"),
    ("mktime", "_mktime64"),
    ("_mkgmtime", "_mkgmtime64"),
    ("difftime", "_difftime64"),
    ("_ftime", "_ftime64"),
    ("_stat", "_stat64i32"),
    ("_wstat", "_wstat64i32"),
    ("_fstat", "_fstat64i32"),
    ("_stati64", "_stat64"),
    ("_wstati64", "_wstat64"),
    ("_fstati64", "_fstat64"),
    ("?terminate@@YAXXZ", "terminate"),
    ("?set_terminate@@YAP6AXXZP6AXXZ@Z", "set_terminate"),
    ("?_set_new_handler@@YAP6AH_K@ZP6AH0@Z@Z", "_set_new_handler"),
    ("?_query_new_handler@@YAP6AH_K@ZXZ", "_query_new_handler"),
    ("?_set_new_mode@@YAHH@Z", "_set_new_mode"),
    ("?_query_new_mode@@YAHXZ", "_query_new_mode"),
];

/// Exported as forwarders to vcruntime140.dll, so that there is one C++
/// runtime with one per-thread state: (export, vcruntime140's name).
const VCRUNTIME: &[(&str, &str)] = &[
    ("_CxxThrowException", "_CxxThrowException"),
    ("__CxxFrameHandler", "__CxxFrameHandler"),
    ("__CxxFrameHandler2", "__CxxFrameHandler2"),
    ("__CxxFrameHandler3", "__CxxFrameHandler3"),
    ("__AdjustPointer", "__AdjustPointer"),
    ("__DestructExceptionObject", "__DestructExceptionObject"),
    ("__RTCastToVoid", "__RTCastToVoid"),
    ("__RTDynamicCast", "__RTDynamicCast"),
    ("__RTtypeid", "__RTtypeid"),
    ("__uncaught_exception", "__uncaught_exception"),
    ("__unDName", "__unDName"),
    ("__unDNameEx", "__unDNameEx"),
    ("_get_unexpected", "_get_unexpected"),
    ("__CxxFrameHandler4", "__opos_CxxFrameHandler4"),
    ("?_set_se_translator@@YAP6AXIPEAU_EXCEPTION_POINTERS@@@ZP6AXI0@Z@Z", "_set_se_translator"),
    ("?set_unexpected@@YAP6AXXZP6AXXZ@Z", "set_unexpected"),
    ("?unexpected@@YAXXZ", "unexpected"),
];

/// Exported as forwarders to ntdll's functions of the same name.
const NTDLL: &[&str] = &["__C_specific_handler", "_local_unwind", "_setjmp", "_setjmpex", "longjmp"];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFA30000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for name in VARIADIC {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}");
    }
    for (name, function) in ALIASES {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}={function}");
    }
    for (name, target) in VCRUNTIME {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=vcruntime140.{target}");
    }
    for name in NTDLL {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=ntdll.{name}");
    }
}
