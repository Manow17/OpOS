//! ipconfig.exe: the network adapters' addresses, from
//! GetAdaptersAddresses (and, for `/all`, GetNetworkParams and
//! GetAdaptersInfo's lease times), laid out as Windows's ipconfig lays
//! them out. The loopback interface is left out, as there.
//!
//! * `ipconfig`: each adapter's DNS suffix, addresses, masks and gateways;
//! * `ipconfig /all`: the host's name and DNS settings too, and each
//!   adapter's description, physical address, DHCP state, lease, DHCP
//!   server and DNS servers.
//!
//! Changing the configuration (`/release`, `/renew`) is Settings' work on
//! OpOS: see the Network page.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use nettools::{Addr, Out, Rec, ip};

const USAGE: &str = "\r\n\
USAGE:\r\n\
    ipconfig [/? | /all]\r\n\
\r\n\
where\r\n\
    Options:\r\n\
       /?           Display this help message\r\n\
       /all         Display full configuration information.\r\n\
\r\n\
The default is to display only the IP address, subnet mask and\r\n\
default gateway for each adapter bound to TCP/IP.\r\n";

const GAA_FLAG_INCLUDE_PREFIX: u32 = 0x10;
const GAA_FLAG_INCLUDE_GATEWAYS: u32 = 0x80;
const IF_TYPE_ETHERNET: u32 = 6;
const IF_TYPE_PPP: u32 = 23;
const IF_TYPE_LOOPBACK: u32 = 24;
const IF_TYPE_WIRELESS: u32 = 71;
const IF_TYPE_TUNNEL: u32 = 131;
const SUFFIX_ORIGIN_RANDOM: u32 = 4;

/// A labelled line: the label, dots to column 37, then `: ` and the value
/// (as Windows's ipconfig lines up its labels).
fn labelled(label: &str, value: &str) -> String {
    let mut s = String::from("   ");
    s.push_str(label);
    while s.len() < 37 {
        s.push(if s.len() % 2 == 1 { '.' } else { ' ' });
    }
    s.push_str(": ");
    s.push_str(value);
    s
}

/// Lines under one label: the first labelled, the rest lined up below.
fn labelled_list(out: &mut Out, label: &str, values: &[String]) {
    if values.is_empty() {
        out.line(&labelled(label, ""));
    }
    for (i, v) in values.iter().enumerate() {
        if i == 0 {
            out.line(&labelled(label, v));
        } else {
            out.line(&format!("{:39}{v}", ""));
        }
    }
}

fn dad_text(state: u32) -> &'static str {
    match state {
        1 => "(Tentative)",
        2 => "(Duplicate)",
        3 => "(Deprecated)",
        4 => "(Preferred)",
        _ => "(Invalid)",
    }
}

fn heading(if_type: u32) -> &'static str {
    match if_type {
        IF_TYPE_ETHERNET => "Ethernet adapter",
        IF_TYPE_WIRELESS => "Wireless LAN adapter",
        IF_TYPE_TUNNEL => "Tunnel adapter",
        IF_TYPE_PPP => "PPP adapter",
        _ => "Unknown adapter",
    }
}

fn yes_no(b: bool) -> &'static str {
    if b { "Yes" } else { "No" }
}

/// Lease times and DHCP server of an adapter, from GetAdaptersInfo.
struct Lease {
    obtained: u64,
    expires: u64,
    server: String,
}

fn leases() -> Vec<(u32, Lease)> {
    // SAFETY: the buffer and size are fill's.
    let Ok(buf) = nettools::fill(|b, n| unsafe { ip::GetAdaptersInfo(b, n) }) else { return Vec::new() };
    let mut v = Vec::new();
    let mut p = Rec(buf.as_ptr().cast());
    while !p.is_null() {
        let filetime = |t: u64| (t + 11_644_473_600) * 10_000_000;
        let (o, e) = (p.u64(688), p.u64(696));
        v.push((p.u32(416), Lease { obtained: if o == 0 { 0 } else { filetime(o) }, expires: if e == 0 { 0 } else { filetime(e) }, server: p.ansi_in(536 + 8, 16) }));
        p = p.ptr(0);
    }
    v
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let mut out = Out::stdout();
    let mut all = false;
    for a in nettools::arguments() {
        match nettools::option(&a).as_deref() {
            Some("all") => all = true,
            Some("?") => {
                out.put(USAGE);
                out.flush();
                nettools::exit(0)
            }
            _ => {
                out.line("\r\nError: unrecognized or incomplete command line.");
                out.put(USAGE);
                out.flush();
                nettools::exit(1)
            }
        }
    }
    let buf = match nettools::adapters(GAA_FLAG_INCLUDE_PREFIX | GAA_FLAG_INCLUDE_GATEWAYS) {
        Ok(b) => b,
        Err(e) => {
            out.line(&format!("\r\nOpOS IP Configuration\r\n\r\nAn internal error occurred: {e}"));
            out.flush();
            nettools::exit(1)
        }
    };
    let adapters: Vec<Rec> = nettools::list(Rec(buf.as_ptr().cast())).filter(|a| a.u32(100) != IF_TYPE_LOOPBACK).collect();
    out.line("\r\nOpOS IP Configuration\r\n");
    let leases = if all { leases() } else { Vec::new() };
    if all {
        // SAFETY: the buffer and size are fill's.
        let params = nettools::fill(|b, n| unsafe { ip::GetNetworkParams(b, n) }).ok();
        let f = params.as_ref().map(|p| Rec(p.as_ptr().cast()));
        let host = f.map(|f| f.ansi_in(0, 132)).unwrap_or_default();
        let domain = f.map(|f| f.ansi_in(132, 132)).unwrap_or_default();
        let node = match f.map_or(8, |f| f.u32(320)) {
            1 => "Broadcast",
            2 => "Peer-Peer",
            4 => "Mixed",
            _ => "Hybrid",
        };
        out.line(&labelled("Host Name ", &host));
        out.line(&labelled("Primary Dns Suffix ", &domain));
        out.line(&labelled("Node Type ", node));
        out.line(&labelled("IP Routing Enabled", yes_no(f.is_some_and(|f| f.u32(584) != 0))));
        out.line(&labelled("WINS Proxy Enabled", yes_no(f.is_some_and(|f| f.u32(588) != 0))));
        let mut search: Vec<String> = Vec::new();
        if !domain.is_empty() {
            search.push(domain.clone());
        }
        for a in &adapters {
            let s = nettools::wide_text(a.ptr(56).0.cast());
            if !s.is_empty() && !search.contains(&s) {
                search.push(s);
            }
        }
        if !search.is_empty() {
            labelled_list(&mut out, "DNS Suffix Search List", &search);
        }
    }
    for a in &adapters {
        let up = a.u32(104) == 1;
        let index = a.u32(4);
        let friendly = a.wide_at(72);
        let suffix = a.wide_at(56);
        let dhcp = a.u32(92) & 0x4 != 0;
        out.line(&format!("\r\n{} {friendly}:\r\n", heading(a.u32(100))));
        if !up {
            out.line(&labelled("Media State ", "Media disconnected"));
        }
        out.line(&labelled("Connection-specific DNS Suffix ", &suffix));
        if all {
            out.line(&labelled("Description ", &a.wide_at(64)));
            let mac: [u8; 8] = a.bytes(80);
            let n = (a.u32(88) as usize).min(8);
            let text: Vec<String> = mac[..n].iter().map(|b| format!("{b:02X}")).collect();
            out.line(&labelled("Physical Address", &text.join("-")));
            out.line(&labelled("DHCP Enabled", yes_no(dhcp)));
            out.line(&labelled("Autoconfiguration Enabled ", "Yes"));
        }
        if !up {
            continue;
        }
        let state = |u: Rec| if all { dad_text(u.u32(40)) } else { "" };
        let mut global = Vec::new();
        let mut temporary = Vec::new();
        let mut link = Vec::new();
        let mut v4 = Vec::new();
        for u in nettools::list(a.ptr(24)) {
            let Some(addr) = u.socket_address(16) else { continue };
            match addr {
                Addr::V4(_) => v4.push((addr, u.u8(56), state(u))),
                Addr::V6(..) if addr.is_link_local() => link.push(format!("{}{}", addr.text(), state(u))),
                Addr::V6(..) if u.u32(36) == SUFFIX_ORIGIN_RANDOM => temporary.push(format!("{}{}", addr.bare(), state(u))),
                Addr::V6(..) => global.push(format!("{}{}", addr.bare(), state(u))),
            }
        }
        let end = if all { " " } else { "" };
        for g in &global {
            out.line(&labelled("IPv6 Address", &format!("{g}{end}")));
        }
        for t in &temporary {
            out.line(&labelled("Temporary IPv6 Address", &format!("{t}{end}")));
        }
        for l in &link {
            out.line(&labelled("Link-local IPv6 Address ", &format!("{l}{end}")));
        }
        for (addr, prefix, st) in &v4 {
            out.line(&labelled("IPv4 Address", &format!("{}{st}{end}", addr.bare())));
            out.line(&labelled("Subnet Mask ", &nettools::mask_text(*prefix)));
        }
        let lease = leases.iter().find(|(i, _)| *i == index).map(|(_, l)| l);
        if all && dhcp {
            if let Some(l) = lease.filter(|l| l.obtained != 0) {
                out.line(&labelled("Lease Obtained", &nettools::long_date(l.obtained)));
                out.line(&labelled("Lease Expires ", &nettools::long_date(l.expires)));
            }
        }
        let gateways: Vec<String> = nettools::list(a.ptr(208)).filter_map(|g| g.socket_address(16)).map(|g| g.text()).collect();
        labelled_list(&mut out, "Default Gateway ", &gateways);
        if all {
            if dhcp {
                let server = a.socket_address(232).map(|s| s.text()).or_else(|| lease.map(|l| l.server.clone())).unwrap_or_default();
                out.line(&labelled("DHCP Server ", &server));
            }
            let dns: Vec<String> = nettools::list(a.ptr(48)).filter_map(|d| d.socket_address(16)).map(|d| d.bare()).collect();
            if !dns.is_empty() {
                labelled_list(&mut out, "DNS Servers ", &dns);
            }
            out.line(&labelled("NetBIOS over Tcpip", "Enabled"));
        }
    }
    out.flush();
    nettools::exit(0)
}
