//! Link settings of ntdll.dll: no default libraries, our own entry point
//! and preferred base (see opos_winabi::dll), and the functions written in
//! assembly (`global_asm!`), which are exported by name here.
const ENTRY: &str = "/NOENTRY";
const BASE: &str = "/BASE:0x7FFA00000000";

/// Assembly functions (src/except.rs, src/apc.rs, opos-dllrt).
const ASSEMBLY: &[&str] = &["KiUserExceptionDispatcher", "KiUserApcDispatcher", "__chkstk"];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", ENTRY, BASE] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for name in ASSEMBLY {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}");
    }
}
