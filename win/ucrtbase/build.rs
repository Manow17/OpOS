//! Link settings of ucrtbase.dll: no default libraries, our own entry point
//! and preferred base (see opos_winabi::dll). `__C_specific_handler`,
//! `_local_unwind`, `setjmp` and `longjmp` are forwarders to ntdll's.
//!
//! Windows' ucrtbase.dll has a copy of the C++ runtime; here those names are
//! forwarders to vcruntime140.dll, so that there is one per-thread state.

/// Exported as forwarders to ntdll: (export, ntdll's name).
const NTDLL: &[(&str, &str)] = &[
    ("__C_specific_handler", "__C_specific_handler"),
    ("_local_unwind", "_local_unwind"),
    ("__intrinsic_setjmp", "_setjmp"),
    ("__intrinsic_setjmpex", "_setjmpex"),
    ("longjmp", "longjmp"),
];

/// Exported as forwarders to vcruntime140's functions of the same name.
const VCRUNTIME: &[&str] = &[
    "_CxxThrowException", "__CxxFrameHandler", "__CxxFrameHandler2", "__CxxFrameHandler3", "__AdjustPointer",
    "__DestructExceptionObject", "__FrameUnwindFilter", "__NLG_Dispatch2", "__NLG_Return2", "__RTCastToVoid",
    "__RTDynamicCast", "__RTtypeid", "_CreateFrameInfo", "_FindAndUnlinkFrame", "_IsExceptionObjectToBeDestroyed",
    "__processing_throw", "__report_gsfailure", "__std_exception_copy", "__std_exception_destroy", "__std_type_info_compare", "__std_type_info_destroy_list", "__std_type_info_hash", "__std_type_info_name",
    "__uncaught_exception", "__uncaught_exceptions", "__unDName", "__unDNameEx", "_get_unexpected", "_is_exception_typeof",
    "_set_se_translator", "set_unexpected", "unexpected",
];

/// Functions under a second name: (export, function). `long double` is
/// `double`, and the `_base` functions are those without a new handler.
const ALIASES: &[(&str, &str)] = &[
    ("_malloc_base", "malloc"),
    ("_calloc_base", "calloc"),
    ("_realloc_base", "realloc"),
    ("_free_base", "free"),
    ("strtold", "strtod"),
    ("_strtold_l", "_strtod_l"),
    ("wcstold", "wcstod"),
    ("_wcstold_l", "_wcstod_l"),
    ("__initialize_lconv_for_unsigned_char", "__lconv_init"),
    ("__std_terminate", "terminate"),
];

/// Those of [`VCRUNTIME`] that have an `_o_` name too.
const O_VCRUNTIME: &[&str] = &["__std_exception_copy", "__std_exception_destroy", "__std_type_info_destroy_list", "__std_type_info_name"];
/// How many of [`ALIASES`], from the first, have one.
const O_ALIASES: usize = 8;

/// The functions of this DLL that have an `_o_` name (see the file).
const O_NAMES: &str = include_str!("o_names.txt");

fn export(name: &str, target: &str) {
    println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}={target}");
}

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFA40000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, target) in NTDLL {
        export(name, &format!("ntdll.{target}"));
    }
    for name in VCRUNTIME {
        export(name, &format!("vcruntime140.{name}"));
    }
    export("__CxxFrameHandler4", "vcruntime140.__opos_CxxFrameHandler4");
    for name in O_VCRUNTIME {
        export(&format!("_o_{name}"), &format!("vcruntime140.{name}"));
    }
    for (name, function) in ALIASES {
        export(name, function);
    }
    for (name, function) in &ALIASES[..O_ALIASES] {
        export(&format!("_o_{name}"), function);
    }
    for name in O_NAMES.lines().filter(|line| !line.starts_with('#')).flat_map(str::split_whitespace) {
        export(&format!("_o_{name}"), name);
    }
}
