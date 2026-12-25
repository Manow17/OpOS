//! Link settings of dxgi.dll: no code of its own; its exports lead into
//! opd3d.dll.

/// Name and Windows's ordinal.
const FORWARDED: &[(&str, u32)] = &[
    ("CreateDXGIFactory", 10),
    ("CreateDXGIFactory1", 11),
    ("CreateDXGIFactory2", 12),
    ("DXGIDeclareAdapterRemovalSupport", 17),
    ("DXGIGetDebugInterface1", 19),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFC30000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in FORWARDED {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=opd3d.{name},@{ordinal}");
    }
}
