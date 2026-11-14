//! Link settings of the boot programs: freestanding Windows-format
//! executables with no CRT, no imports and our own entry point.
fn main() {
    for arg in ["/NODEFAULTLIB", "/ENTRY:opos_start", "/SUBSYSTEM:CONSOLE", "/DYNAMICBASE"] {
        println!("cargo:rustc-link-arg-bins={arg}");
    }
}
