//! Link settings of d3d12.dll: no code of its own; its exports lead into
//! opd3d.dll.

/// Name and Windows's ordinal.
const FORWARDED: &[(&str, u32)] = &[
    ("D3D12CreateDevice", 101),
    ("D3D12GetDebugInterface", 102),
    ("D3D12CreateRootSignatureDeserializer", 106),
    ("D3D12CreateVersionedRootSignatureDeserializer", 107),
    ("D3D12EnableExperimentalFeatures", 109),
    ("D3D12GetInterface", 110),
    ("D3D12SerializeRootSignature", 115),
    ("D3D12SerializeVersionedRootSignature", 116),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFC50000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in FORWARDED {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=opd3d.{name},@{ordinal}");
    }
}
