//! Link settings of dwmapi.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 1000.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("DwmEnableComposition", 102),
    ("DwmAttachMilContent", 116),
    ("DwmDefWindowProc", 117),
    ("DwmDetachMilContent", 118),
    ("DwmEnableBlurBehindWindow", 119),
    ("DwmEnableMMCSS", 120),
    ("DwmExtendFrameIntoClientArea", 121),
    ("DwmFlush", 122),
    ("DwmGetColorizationColor", 123),
    ("DwmGetCompositionTimingInfo", 125),
    ("DwmGetGraphicsStreamClient", 126),
    ("DwmGetGraphicsStreamTransformHint", 129),
    ("DwmGetTransportAttributes", 130),
    ("DwmGetWindowAttribute", 134),
    ("DwmInvalidateIconicBitmaps", 146),
    ("DwmIsCompositionEnabled", 149),
    ("DwmModifyPreviousDxFrameDuration", 198),
    ("DwmQueryThumbnailSourceSize", 205),
    ("DwmRegisterThumbnail", 206),
    ("DwmSetDxFrameDuration", 208),
    ("DwmSetIconicLivePreviewBitmap", 209),
    ("DwmSetIconicThumbnail", 210),
    ("DwmSetPresentParameters", 211),
    ("DwmSetWindowAttribute", 212),
    ("DwmUnregisterThumbnail", 216),
    ("DwmUpdateThumbnailProperties", 217),
    // Not Windows's.
    ("DllMain", 1100),
    ("_fltused", 1101),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFD40000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
