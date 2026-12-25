//! Link settings of ws2_32.dll: no default libraries, our own entry point
//! and preferred base (see opos_winabi::dll), and the exports with
//! Windows's ordinals (programs may import by ordinal; wsock32.lib
//! does). Pieces 6, 7 and 8 add their calls to [`EXPORTS`].
//!
//! Every function the DLL exports must be listed: one left out would get
//! a number of the linker's choosing, which could be one of Windows's.
//! What is not Windows's (the entry point, the compiler's marker, and
//! WSARecvMsg, which only mswsock calls and which has no name: Windows's
//! ws2_32 exports none) is numbered after Windows's last (WEP, 500).

/// Name and Windows's ordinal.
const EXPORTS: &[(&str, u32)] = &[
    ("accept", 1),
    ("bind", 2),
    ("closesocket", 3),
    ("connect", 4),
    ("getpeername", 5),
    ("getsockname", 6),
    ("getsockopt", 7),
    ("htonl", 8),
    ("htons", 9),
    ("ioctlsocket", 10),
    ("inet_addr", 11),
    ("inet_ntoa", 12),
    ("listen", 13),
    ("ntohl", 14),
    ("ntohs", 15),
    ("recv", 16),
    ("recvfrom", 17),
    ("select", 18),
    ("send", 19),
    ("sendto", 20),
    ("setsockopt", 21),
    ("shutdown", 22),
    ("socket", 23),
    ("FreeAddrInfoExW", 25),
    ("FreeAddrInfoW", 26),
    ("GetAddrInfoExCancel", 28),
    ("GetAddrInfoExOverlappedResult", 29),
    ("GetAddrInfoExW", 30),
    ("GetAddrInfoW", 31),
    ("GetHostNameW", 32),
    ("GetNameInfoW", 33),
    ("InetNtopW", 34),
    ("InetPtonW", 35),
    ("WSAAddressToStringA", 42),
    ("WSAAddressToStringW", 43),
    ("WSACloseEvent", 45),
    ("WSAConnect", 46),
    ("WSACreateEvent", 50),
    ("gethostbyaddr", 51),
    ("gethostbyname", 52),
    ("getprotobyname", 53),
    ("getprotobynumber", 54),
    ("getservbyname", 55),
    ("getservbyport", 56),
    ("gethostname", 57),
    ("WSADuplicateSocketA", 58),
    ("WSADuplicateSocketW", 59),
    ("WSAEnumNetworkEvents", 64),
    ("WSAEnumProtocolsA", 65),
    ("WSAEnumProtocolsW", 66),
    ("WSAEventSelect", 67),
    ("WSAGetOverlappedResult", 68),
    ("WSAHtonl", 74),
    ("WSAHtons", 75),
    ("WSAIoctl", 78),
    ("WSANtohl", 86),
    ("WSANtohs", 87),
    ("WSAPoll", 88),
    ("WSARecv", 91),
    ("WSARecvDisconnect", 92),
    ("WSARecvFrom", 93),
    ("WSAResetEvent", 95),
    ("WSASend", 96),
    ("WSASendDisconnect", 97),
    ("WSASendMsg", 98),
    ("WSASendTo", 99),
    ("WSASetEvent", 100),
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
    ("WSASocketA", 119),
    ("WSASocketW", 120),
    ("WSAStringToAddressA", 121),
    ("WSAStringToAddressW", 122),
    ("WSAWaitForMultipleEvents", 124),
    ("__WSAFDIsSet", 151),
    ("freeaddrinfo", 191),
    ("getaddrinfo", 192),
    ("getnameinfo", 193),
    ("inet_ntop", 194),
    ("inet_pton", 195),
    // Not Windows's.
    ("DllMain", 501),
    ("_fltused", 502),
];

/// WSARecvMsg's ordinal (mswsock imports it by this number).
const RECV_MSG: u32 = 503;

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFAE0000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for (name, ordinal) in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},@{ordinal}");
    }
    println!("cargo:rustc-cdylib-link-arg=/EXPORT:WSARecvMsg,@{RECV_MSG},NONAME");
}
