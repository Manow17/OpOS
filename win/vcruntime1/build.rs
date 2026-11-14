//! Link settings of vcruntime140_1.dll: no code of its own. Its exports are
//! forwarders to vcruntime140.dll, which has the C++ runtime for both
//! layouts of the compilers' exception tables (the Windows one has the
//! newer layout's handler in this DLL, with a copy of what the older one
//! shares; here both use one copy of the per-thread state).
const FORWARDED: &[(&str, &str)] = &[
    ("__CxxFrameHandler4", "__opos_CxxFrameHandler4"),
    ("__NLG_Dispatch2", "__NLG_Dispatch2"),
    ("__NLG_Return2", "__NLG_Return2"),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFA60000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, target) in FORWARDED {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=vcruntime140.{target}");
    }
}
