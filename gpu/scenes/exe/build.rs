//! Link settings: a Windows program with its own entry point (no CRT).
fn main() {
    for arg in ["/NODEFAULTLIB", "/ENTRY:start", "/SUBSYSTEM:CONSOLE", "/DYNAMICBASE"] {
        println!("cargo:rustc-link-arg-bins={arg}");
    }
}
