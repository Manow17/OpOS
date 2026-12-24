//! Link settings: Windows programs with their own entry point (no CRT).
fn main() {
    for arg in ["/NODEFAULTLIB", "/ENTRY:start", "/DYNAMICBASE"] {
        println!("cargo:rustc-link-arg-bins={arg}");
    }
    for (program, kind) in [("cubes", "WINDOWS"), ("particles", "WINDOWS"), ("gpuresize", "WINDOWS"), ("gpudesk", "CONSOLE")] {
        println!("cargo:rustc-link-arg-bin={program}=/SUBSYSTEM:{kind}");
    }
}
