//! Link settings of iphlpapi.dll: no default libraries, our own entry
//! point and preferred base (see opos_winabi::dll), and the exports (by
//! name: programs do not import iphlpapi by ordinal).

const EXPORTS: &[&str] = &[
    "GetAdaptersAddresses",
    "GetAdaptersInfo",
    "GetNetworkParams",
    "GetIfTable2",
    "GetIfTable2Ex",
    "GetIfEntry2",
    "GetIfEntry2Ex",
    "FreeMibTable",
    "GetIpForwardTable2",
    "GetBestRoute2",
    "GetExtendedTcpTable",
    "GetExtendedUdpTable",
    "if_nametoindex",
    "if_indextoname",
    "ConvertInterfaceIndexToLuid",
    "ConvertInterfaceLuidToIndex",
    "ConvertInterfaceLuidToNameW",
    "ConvertInterfaceLuidToNameA",
    "ConvertInterfaceNameToLuidW",
    "ConvertInterfaceNameToLuidA",
    "ConvertInterfaceLuidToGuid",
    "ConvertInterfaceGuidToLuid",
    "ConvertInterfaceLuidToAlias",
    "ConvertInterfaceAliasToLuid",
    "IcmpCreateFile",
    "Icmp6CreateFile",
    "IcmpCloseHandle",
    "IcmpSendEcho",
    "IcmpSendEcho2",
    "IcmpSendEcho2Ex",
    "Icmp6SendEcho2",
    "IcmpParseReplies",
    "Icmp6ParseReplies",
    "NotifyIpInterfaceChange",
    "CancelMibChangeNotify2",
    "OpOSConfigureInterface",
    "DllMain",
];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFB20000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for name in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}");
    }
}
