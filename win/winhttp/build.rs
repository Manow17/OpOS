//! Link settings of winhttp.dll: no default libraries, our own entry point
//! and preferred base (see opos_winabi::dll), and the exports with Windows's
//! ordinals.
//!
//! Every function the DLL exports must be listed: one left out would get a
//! number of the linker's choosing, which could be one of Windows's. What is
//! not Windows's (the entry point, the compiler's markers) is numbered after
//! Windows's last, 92.

/// Name and ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("WinHttpAddRequestHeaders", 5),
    ("WinHttpCheckPlatform", 8),
    ("WinHttpCloseHandle", 9),
    ("WinHttpConnect", 10),
    ("WinHttpCrackUrl", 26),
    ("WinHttpCreateProxyResolver", 29),
    ("WinHttpCreateUrl", 32),
    ("WinHttpFreeProxyResult", 34),
    ("WinHttpGetDefaultProxyConfiguration", 39),
    ("WinHttpGetIEProxyConfigForCurrentUser", 40),
    ("WinHttpGetProxyForUrl", 41),
    ("WinHttpGetProxyForUrlEx", 42),
    ("WinHttpGetProxyResult", 45),
    ("WinHttpOpen", 51),
    ("WinHttpOpenRequest", 52),
    ("WinHttpQueryAuthSchemes", 58),
    ("WinHttpQueryDataAvailable", 60),
    ("WinHttpQueryHeaders", 61),
    ("WinHttpQueryOption", 63),
    ("WinHttpReadData", 64),
    ("WinHttpReceiveResponse", 68),
    ("WinHttpSendRequest", 74),
    ("WinHttpSetCredentials", 75),
    ("WinHttpSetOption", 77),
    ("WinHttpSetStatusCallback", 80),
    ("WinHttpSetTimeouts", 81),
    ("WinHttpTimeFromSystemTime", 82),
    ("WinHttpTimeToSystemTime", 83),
    ("WinHttpWebSocketClose", 85),
    ("WinHttpWebSocketCompleteUpgrade", 86),
    ("WinHttpWebSocketQueryCloseStatus", 87),
    ("WinHttpWebSocketReceive", 88),
    ("WinHttpWebSocketSend", 89),
    ("WinHttpWebSocketShutdown", 90),
    ("WinHttpWriteData", 91),
    // Not Windows's.
    ("DllMain", 200),
    ("_fltused", 201),
    ("__CxxFrameHandler3", 202),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFDB0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
