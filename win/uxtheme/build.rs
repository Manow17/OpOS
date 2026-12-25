//! Link settings of uxtheme.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 1000.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("BeginBufferedAnimation", 5),
    ("BeginBufferedPaint", 6),
    ("BufferedPaintClear", 37),
    ("BufferedPaintInit", 38),
    ("BufferedPaintRenderAnimation", 39),
    ("BufferedPaintSetAlpha", 40),
    ("BufferedPaintStopAllAnimations", 41),
    ("BufferedPaintUnInit", 42),
    ("DrawThemeBackgroundEx", 47),
    ("CloseThemeData", 51),
    ("DrawThemeBackground", 55),
    ("DrawThemeEdge", 56),
    ("DrawThemeIcon", 57),
    ("DrawThemeParentBackground", 58),
    ("DrawThemeParentBackgroundEx", 59),
    ("OpenThemeDataEx", 61),
    ("DrawThemeText", 70),
    ("DrawThemeTextEx", 71),
    ("EnableThemeDialogTexture", 89),
    ("EnableTheming", 103),
    ("EndBufferedAnimation", 114),
    ("EndBufferedPaint", 129),
    ("GetBufferedPaintBits", 146),
    ("GetBufferedPaintDC", 147),
    ("GetBufferedPaintTargetDC", 148),
    ("GetBufferedPaintTargetRect", 149),
    ("GetCurrentThemeName", 150),
    ("GetThemeAppProperties", 153),
    ("GetThemeBackgroundContentRect", 154),
    ("GetThemeBackgroundExtent", 155),
    ("GetThemeBackgroundRegion", 156),
    ("GetThemeBitmap", 157),
    ("GetThemeBool", 158),
    ("GetThemeColor", 159),
    ("GetThemeDocumentationProperty", 160),
    ("GetThemeEnumValue", 161),
    ("GetThemeFilename", 162),
    ("GetThemeFont", 163),
    ("GetThemeInt", 164),
    ("GetThemeIntList", 165),
    ("GetThemeMargins", 166),
    ("GetThemeMetric", 167),
    ("GetThemePartSize", 168),
    ("GetThemePosition", 169),
    ("GetThemePropertyOrigin", 170),
    ("GetThemeRect", 171),
    ("GetThemeStream", 172),
    ("GetThemeString", 173),
    ("GetThemeSysBool", 174),
    ("GetThemeSysColor", 175),
    ("GetThemeSysColorBrush", 176),
    ("GetThemeSysFont", 177),
    ("GetThemeSysInt", 178),
    ("GetThemeSysSize", 179),
    ("GetThemeSysString", 180),
    ("GetThemeTextExtent", 181),
    ("GetThemeTextMetrics", 182),
    ("GetThemeTransitionDuration", 184),
    ("GetWindowTheme", 185),
    ("HitTestThemeBackground", 186),
    ("IsAppThemed", 187),
    ("IsCompositionActive", 188),
    ("IsThemeActive", 189),
    ("IsThemeBackgroundPartiallyTransparent", 190),
    ("IsThemeDialogTextureEnabled", 191),
    ("IsThemePartDefined", 192),
    ("OpenThemeData", 193),
    ("OpenThemeDataForDpi", 194),
    ("SetThemeAppProperties", 195),
    ("SetWindowTheme", 196),
    ("SetWindowThemeAttribute", 197),
    // Not Windows's.
    ("DllMain", 1100),
    ("_fltused", 1101),
    ("__CxxFrameHandler3", 1102),
];

/// What Windows exports by ordinal only.
const NAMELESS: &[(&str, u32)] = &[
    ("ShouldAppsUseDarkMode", 132),
    ("SetPreferredAppMode", 135),
    ("ShouldSystemUseDarkMode", 138),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFDD0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
    for (name, ordinal) in NAMELESS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal},NONAME");
    }
}
