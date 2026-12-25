//! Link settings of imm32.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 1000.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("ImmAssociateContext", 43),
    ("ImmAssociateContextEx", 44),
    ("ImmConfigureIMEA", 45),
    ("ImmConfigureIMEW", 46),
    ("ImmCreateContext", 47),
    ("ImmDestroyContext", 50),
    ("ImmDisableIME", 53),
    ("ImmDisableLegacyIME", 55),
    ("ImmDisableTextFrameService", 56),
    ("ImmEnumInputContext", 57),
    ("ImmEscapeA", 60),
    ("ImmEscapeW", 61),
    ("ImmGetCandidateListA", 65),
    ("ImmGetCandidateListCountA", 66),
    ("ImmGetCandidateListCountW", 67),
    ("ImmGetCandidateListW", 68),
    ("ImmGetCandidateWindow", 69),
    ("ImmGetCompositionFontA", 70),
    ("ImmGetCompositionFontW", 71),
    ("ImmGetCompositionStringA", 72),
    ("ImmGetCompositionStringW", 73),
    ("ImmGetCompositionWindow", 74),
    ("ImmGetContext", 75),
    ("ImmGetConversionListA", 76),
    ("ImmGetConversionListW", 77),
    ("ImmGetConversionStatus", 78),
    ("ImmGetDefaultIMEWnd", 79),
    ("ImmGetDescriptionA", 80),
    ("ImmGetDescriptionW", 81),
    ("ImmGetGuideLineA", 82),
    ("ImmGetGuideLineW", 83),
    ("ImmGetIMEFileNameA", 88),
    ("ImmGetIMEFileNameW", 89),
    ("ImmGetImeMenuItemsA", 91),
    ("ImmGetImeMenuItemsW", 92),
    ("ImmGetOpenStatus", 93),
    ("ImmGetProperty", 94),
    ("ImmGetStatusWindowPos", 97),
    ("ImmGetVirtualKey", 98),
    ("ImmInstallIMEA", 99),
    ("ImmInstallIMEW", 100),
    ("ImmIsIME", 101),
    ("ImmIsUIMessageA", 102),
    ("ImmIsUIMessageW", 103),
    ("ImmNotifyIME", 110),
    ("ImmRegisterWordA", 113),
    ("ImmRegisterWordW", 114),
    ("ImmReleaseContext", 115),
    ("ImmSetCandidateWindow", 119),
    ("ImmSetCompositionFontA", 120),
    ("ImmSetCompositionFontW", 121),
    ("ImmSetCompositionStringA", 122),
    ("ImmSetCompositionStringW", 123),
    ("ImmSetCompositionWindow", 124),
    ("ImmSetConversionStatus", 125),
    ("ImmSetOpenStatus", 127),
    ("ImmSetStatusWindowPos", 128),
    ("ImmSimulateHotKey", 130),
    ("ImmUnregisterWordA", 136),
    ("ImmUnregisterWordW", 137),
    // Not Windows's.
    ("DllMain", 1100),
    ("_fltused", 1101),
    ("__CxxFrameHandler3", 1102),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFD30000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
