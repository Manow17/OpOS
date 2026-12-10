//! Link settings: a Windows GUI program (it gets no console of its own)
//! with its own entry point (no CRT), importing ntdll, kernel32, user32,
//! gdi32, comdlg32 and win32u.
fn main() {
    for arg in ["/NODEFAULTLIB", "/ENTRY:start", "/SUBSYSTEM:WINDOWS", "/DYNAMICBASE"] {
        println!("cargo:rustc-link-arg-bins={arg}");
    }
}
