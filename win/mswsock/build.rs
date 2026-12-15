//! Link settings of mswsock.dll: no default libraries, our own entry point
//! and preferred base (see opos_winabi::dll), and the exports.
//!
//! Measured (`win/tests/c/sockioctl.c`): the functions WSAIoctl gives for
//! the extension GUIDs are in mswsock.dll but are not its exports of the
//! same name, and ConnectEx, DisconnectEx, WSARecvMsg and WSASendMsg are
//! not exported by name. So the extension functions are exports without
//! names (ordinals from 501, past Windows's), which ws2_32 looks up by
//! ordinal; the named exports have Windows's ordinals. Identical code is
//! not folded (/OPT:NOICF), so the two kinds stay apart.

/// Name and ordinal; `true` for an export without a name.
const EXPORTS: &[(&str, u32, bool)] = &[
    ("AcceptEx", 1, false),
    ("GetAcceptExSockaddrs", 4, false),
    ("TransmitFile", 54, false),
    ("WSARecvEx", 55, false),
    // The extension functions (ws2_32's ioctl.rs has the same numbers).
    ("ExtAcceptEx", 501, true),
    ("ConnectEx", 502, true),
    ("DisconnectEx", 503, true),
    ("ExtGetAcceptExSockaddrs", 504, true),
    ("ExtTransmitFile", 505, true),
    ("WSARecvMsg", 506, true),
    ("ExtWSASendMsg", 507, true),
    // Not Windows's.
    ("DllMain", 508, false),
    ("_fltused", 509, false),
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFB00000000", "/OPT:NOICF"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal, noname) in EXPORTS {
        let noname = if *noname { ",NONAME" } else { "" };
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}{noname}");
    }
}
