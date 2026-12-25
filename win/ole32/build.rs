//! Link settings of ole32.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports.

const EXPORTS: &[&str] = &[
    "CoCreateInstance",
    "CoGetClassObject",
    "CoInitialize",
    "CoInitializeEx",
    "CoTaskMemAlloc",
    "CoTaskMemFree",
    "CoTaskMemRealloc",
    "CoUninitialize",
    "DllMain",
];

/// Exports that are another DLL's functions of the same name: a thread has
/// one error object, whichever DLL is asked.
const FORWARDED: &[(&str, &[&str])] = &[("oleaut32", &["CreateErrorInfo", "GetErrorInfo", "SetErrorInfo"])];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFB40000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for name in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}");
    }
    for (dll, names) in FORWARDED {
        for name in *names {
            println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}={dll}.{name}");
        }
    }
}
