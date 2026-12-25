//! Link settings of propsys.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 447.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("InitPropVariantFromCLSID", 13),
    ("InitPropVariantFromFileTime", 15),
    ("InitPropVariantFromStringVector", 25),
    ("InitVariantFromBuffer", 31),
    ("PSCoerceToCanonicalValue", 46),
    ("PSCreateMemoryPropertyStore", 49),
    ("PSFormatForDisplayAlloc", 57),
    ("PSGetPropertyDescriptionByName", 65),
    ("PSGetPropertyDescriptionListFromString", 66),
    ("PSGetPropertyKeyFromName", 68),
    ("PSPropertyKeyFromString", 105),
    ("PSStringFromPropertyKey", 109),
    ("PropVariantChangeType", 111),
    ("PropVariantToBSTR", 124),
    ("PropVariantToBoolean", 125),
    ("PropVariantToGUID", 137),
    ("PropVariantToInt16", 138),
    ("PropVariantToInt64", 146),
    ("PropVariantToString", 151),
    ("PropVariantToStringAlloc", 152),
    ("PropVariantToUInt32", 160),
    ("VariantCompare", 171),
    ("VariantToPropVariant", 206),
    // Not Windows's.
    ("DllMain", 500),
    ("_fltused", 501),
    ("__CxxFrameHandler3", 502),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FF9D0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
