//! Link settings: a Windows console program with its own entry point (no
//! CRT), importing ntdll, kernel32, advapi32 and ws2_32 (and user32, gdi32 and win32u through opos-winapp).
fn main() {
    for arg in ["/NODEFAULTLIB", "/ENTRY:start", "/SUBSYSTEM:CONSOLE", "/DYNAMICBASE"] {
        println!("cargo:rustc-link-arg-bins={arg}");
    }
}
