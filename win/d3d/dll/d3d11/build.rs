//! Link settings of d3d11.dll: no code of its own; its exports lead into
//! opd3d.dll.

/// Name and Windows's ordinal.
const FORWARDED: &[(&str, u32)] = &[
    ("CreateDirect3D11DeviceFromDXGIDevice", 16),
    ("CreateDirect3D11SurfaceFromDXGISurface", 17),
    ("D3D11CreateDevice", 22),
    ("D3D11CreateDeviceAndSwapChain", 23),
    ("D3D11On12CreateDevice", 24),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFC40000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in FORWARDED {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=opd3d.{name},@{ordinal}");
    }
}
