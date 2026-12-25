//! Link settings of d3d10_1.dll: no code of its own; its exports lead into
//! opd3d.dll.

/// Name and Windows's ordinal.
const FORWARDED: &[(&str, u32)] = &[
    ("D3D10CompileEffectFromMemory", 1),
    ("D3D10CompileShader", 2),
    ("D3D10CreateBlob", 3),
    ("D3D10CreateDevice1", 4),
    ("D3D10CreateDeviceAndSwapChain1", 5),
    ("D3D10CreateEffectFromMemory", 6),
    ("D3D10CreateEffectPoolFromMemory", 7),
    ("D3D10CreateStateBlock", 8),
    ("D3D10DisassembleEffect", 9),
    ("D3D10DisassembleShader", 10),
    ("D3D10GetGeometryShaderProfile", 11),
    ("D3D10GetInputAndOutputSignatureBlob", 12),
    ("D3D10GetInputSignatureBlob", 13),
    ("D3D10GetOutputSignatureBlob", 14),
    ("D3D10GetPixelShaderProfile", 15),
    ("D3D10GetShaderDebugInfo", 16),
    ("D3D10GetVertexShaderProfile", 18),
    ("D3D10PreprocessShader", 19),
    ("D3D10ReflectShader", 20),
    ("D3D10StateBlockMaskDifference", 22),
    ("D3D10StateBlockMaskDisableAll", 23),
    ("D3D10StateBlockMaskDisableCapture", 24),
    ("D3D10StateBlockMaskEnableAll", 25),
    ("D3D10StateBlockMaskEnableCapture", 26),
    ("D3D10StateBlockMaskGetSetting", 27),
    ("D3D10StateBlockMaskIntersect", 28),
    ("D3D10StateBlockMaskUnion", 29),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFC80000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in FORWARDED {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=opd3d.{name},@{ordinal}");
    }
}
