//! Link settings of dnsapi.dll: no default libraries, our own entry point
//! and preferred base (see opos_winabi::dll), and the exports (by name:
//! programs do not import dnsapi by ordinal).

const EXPORTS: &[&str] = &["DnsQuery_A", "DnsQuery_W", "DnsQuery_UTF8", "DnsRecordListFree", "DnsFree", "DllMain"];

fn main() {
    for arg in ["/NODEFAULTLIB", "/DYNAMICBASE", "/HIGHENTROPYVA", "/SUBSYSTEM:CONSOLE", "/ENTRY:DllMain", "/BASE:0x7FFB10000000"] {
        println!("cargo:rustc-cdylib-link-arg={arg}");
    }
    for name in EXPORTS {
        println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}");
    }
}
