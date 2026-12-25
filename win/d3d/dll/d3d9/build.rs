//! Link settings of d3d9.dll: no code of its own; its exports lead into
//! opd3d.dll.

/// Name and Windows's ordinal.
const FORWARDED: &[(&str, u32)] = &[
    ("Direct3DShaderValidatorCreate9", 24),
    ("D3DPERF_BeginEvent", 27),
    ("D3DPERF_EndEvent", 28),
    ("D3DPERF_GetStatus", 29),
    ("D3DPERF_QueryRepeatFrame", 30),
    ("D3DPERF_SetMarker", 31),
    ("D3DPERF_SetOptions", 32),
    ("D3DPERF_SetRegion", 33),
    ("DebugSetLevel", 34),
    ("DebugSetMute", 35),
    ("Direct3DCreate9", 37),
    ("Direct3DCreate9Ex", 38),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFC60000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in FORWARDED {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=opd3d.{name},@{ordinal}");
    }
}
