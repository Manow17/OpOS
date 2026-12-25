//! Link settings of msimg32.dll: no code of its own; Windows forwards its
//! exports to gdi32, and so does OpOS.
const FORWARDED: &[(&str, &str)] = &[("AlphaBlend", "GdiAlphaBlend"), ("GradientFill", "GdiGradientFill"), ("TransparentBlt", "GdiTransparentBlt")];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFAB8000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, target) in FORWARDED {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=gdi32.{target}");
    }
}
