//! Link settings of uiautomationcore.dll: no default libraries, our own entry point and
//! preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 110.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("UiaClientsAreListening", 62),
    ("UiaDisconnectAllProviders", 63),
    ("UiaDisconnectProvider", 64),
    ("UiaGetReservedMixedAttributeValue", 71),
    ("UiaGetReservedNotSupportedValue", 72),
    ("UiaHasServerSideProvider", 79),
    ("UiaHostProviderFromHwnd", 80),
    ("UiaRaiseAsyncContentLoadedEvent", 93),
    ("UiaRaiseAutomationEvent", 94),
    ("UiaRaiseAutomationPropertyChangedEvent", 95),
    ("UiaRaiseChangesEvent", 96),
    ("UiaRaiseNotificationEvent", 97),
    ("UiaRaiseStructureChangedEvent", 98),
    ("UiaRaiseTextEditTextChangedEvent", 99),
    ("UiaReturnRawElementProvider", 102),
    // Not Windows's.
    ("DllMain", 200),
    ("_fltused", 201),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FF900000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
