//! Link settings: Windows console programs with their own entry point (no
//! CRT), importing kernel32, ws2_32 and iphlpapi.
fn main() {
    for arg in ["/NODEFAULTLIB", "/ENTRY:start", "/SUBSYSTEM:CONSOLE", "/DYNAMICBASE"] {
        println!("cargo:rustc-link-arg-bins={arg}");
    }
}
