//! Link settings of wsock32.dll (Winsock 1.1): no default libraries, our
//! own entry point and preferred base (see opos_winabi::dll). As on
//! Windows, most of its calls are forwarders to ws2_32 with wsock32's own
//! ordinals (which differ from ws2_32's from 10 on); getsockopt,
//! setsockopt, recv and recvfrom are its own code (lib.rs). AcceptEx,
//! GetAcceptExSockaddrs, TransmitFile and WSARecvEx are forwarded to
//! mswsock (piece 6).

/// wsock32's name and ordinal, forwarded to ws2_32's call of that name.
const FORWARDED: &[(&str, u32)] = &[
    ("accept", 1),
    ("bind", 2),
    ("closesocket", 3),
    ("connect", 4),
    ("getpeername", 5),
    ("getsockname", 6),
    ("htonl", 8),
    ("htons", 9),
    ("inet_addr", 10),
    ("inet_ntoa", 11),
    ("ioctlsocket", 12),
    ("listen", 13),
    ("ntohl", 14),
    ("ntohs", 15),
    ("select", 18),
    ("send", 19),
    ("sendto", 20),
    ("shutdown", 22),
    ("socket", 23),
    ("gethostbyaddr", 51),
    ("gethostbyname", 52),
    ("getprotobyname", 53),
    ("getprotobynumber", 54),
    ("getservbyname", 55),
    ("getservbyport", 56),
    ("gethostname", 57),
    ("WSAAsyncSelect", 101),
    ("WSAAsyncGetHostByAddr", 102),
    ("WSAAsyncGetHostByName", 103),
    ("WSAAsyncGetProtoByNumber", 104),
    ("WSAAsyncGetProtoByName", 105),
    ("WSAAsyncGetServByPort", 106),
    ("WSAAsyncGetServByName", 107),
    ("WSACancelAsyncRequest", 108),
    ("WSASetBlockingHook", 109),
    ("WSAUnhookBlockingHook", 110),
    ("WSAGetLastError", 111),
    ("WSASetLastError", 112),
    ("WSACancelBlockingCall", 113),
    ("WSAIsBlocking", 114),
    ("WSAStartup", 115),
    ("WSACleanup", 116),
    ("__WSAFDIsSet", 151),
];

/// wsock32's name and ordinal, forwarded to mswsock's call of that name.
const MSWSOCK: &[(&str, u32)] = &[("WSARecvEx", 1107), ("TransmitFile", 1140), ("AcceptEx", 1141), ("GetAcceptExSockaddrs", 1142)];

/// wsock32's own calls.
const OWN: &[(&str, u32)] = &[("getsockopt", 7), ("recv", 16), ("recvfrom", 17), ("setsockopt", 21), ("DllMain", 1143), ("_fltused", 1144)];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFAF0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in FORWARDED {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=ws2_32.{name},@{ordinal}");
    }
    for (name, ordinal) in MSWSOCK {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}=mswsock.{name},@{ordinal}");
    }
    for (name, ordinal) in OWN {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
}
