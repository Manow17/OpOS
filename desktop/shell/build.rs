//! Link settings: a Windows console program with its own entry point (no
//! CRT), importing kernel32, user32, gdi32, advapi32 and win32u.
fn main() {
    for arg in ["/NODEFAULTLIB", "/ENTRY:start", "/SUBSYSTEM:CONSOLE", "/DYNAMICBASE"] {
        println!("cargo:rustc-link-arg-bins={arg}");
    }
}
