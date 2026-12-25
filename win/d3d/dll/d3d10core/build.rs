//! Link settings of d3d10core.dll: no code of its own; its exports lead into
//! opd3d.dll.

/// Name and Windows's ordinal.
const FORWARDED: &[(&str, u32)] = &[
    ("D3D10CoreCreateDevice", 14),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFC90000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in FORWARDED {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=opd3d.{name},@{ordinal}");
    }
}
