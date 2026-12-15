//! netstat.exe: connections and listening ports (GetExtendedTcpTable,
//! GetExtendedUdpTable), the routing table (GetIfTable2,
//! GetIpForwardTable2, GetAdaptersAddresses) and interface statistics
//! (GetIfTable2), laid out as Windows's netstat lays them out.
//!
//! Options: -a (listening ports and UDP too), -n (numbers, no names),
//! -o (owning process), -p proto (TCP, UDP, TCPv6 or UDPv6), -r (the
//! routing table), -e (interface statistics), and an interval in seconds
//! to show them again until Ctrl+C.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use nettools::{AF_INET, AF_INET6, Addr, Out, Rec, ip};

const USAGE: &str = "\r\n\
Displays protocol statistics and current TCP/IP network connections.\r\n\
\r\n\
NETSTAT [-a] [-e] [-n] [-o] [-p proto] [-r] [interval]\r\n\
\r\n\
  -a            Displays all connections and listening ports.\r\n\
  -e            Displays Ethernet statistics.\r\n\
  -n            Displays addresses and port numbers in numerical form.\r\n\
  -o            Displays the owning process ID associated with each connection.\r\n\
  -p proto      Shows connections for the protocol specified by proto; proto\r\n\
                may be any of: TCP, UDP, TCPv6, or UDPv6.\r\n\
  -r            Displays the routing table.\r\n\
  interval      Redisplays selected statistics, pausing interval seconds\r\n\
                between each display.  Press CTRL+C to stop redisplaying\r\n\
                statistics.\r\n";

const RULE: &str = "===========================================================================";

#[derive(Default)]
struct Options {
    all: bool,
    numeric: bool,
    pid: bool,
    routes: bool,
    ethernet: bool,
    proto: Option<String>,
    interval: Option<u32>,
}

fn usage(out: &mut Out, code: u32) -> ! {
    out.put(USAGE);
    out.flush();
    nettools::exit(code)
}

fn options(out: &mut Out) -> Options {
    let mut o = Options::default();
    let args = nettools::arguments();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        if let Ok(n) = a.parse::<u32>() {
            o.interval = Some(n.max(1));
            continue;
        }
        let Some(letters) = nettools::option(a) else { usage(out, 1) };
        for c in letters.chars() {
            match c {
                'a' => o.all = true,
                'n' => o.numeric = true,
                'o' => o.pid = true,
                'r' => o.routes = true,
                'e' => o.ethernet = true,
                'p' => {
                    let Some(p) = args.get(i) else { usage(out, 1) };
                    i += 1;
                    let p = p.to_ascii_lowercase();
                    if !matches!(p.as_str(), "tcp" | "udp" | "tcpv6" | "udpv6") {
                        usage(out, 1);
                    }
                    o.proto = Some(p);
                }
                '?' => usage(out, 0),
                _ => usage(out, 1),
            }
        }
    }
    o
}

const TCP_TABLE_OWNER_PID_ALL: u32 = 5;
const UDP_TABLE_OWNER_PID: u32 = 1;
const LISTEN: u32 = 2;

fn state_text(s: u32) -> &'static str {
    match s {
        1 => "CLOSED",
        2 => "LISTENING",
        3 => "SYN_SENT",
        4 => "SYN_RECEIVED",
        5 => "ESTABLISHED",
        6 => "FIN_WAIT_1",
        7 => "FIN_WAIT_2",
        8 => "CLOSE_WAIT",
        9 => "CLOSING",
        10 => "LAST_ACK",
        11 => "TIME_WAIT",
        12 => "DELETE_TCB",
        _ => "UNKNOWN",
    }
}

/// A port as the tables give it: network order in the low 16 bits.
fn port(raw: u32) -> u16 {
    u16::from_be(raw as u16)
}

struct Row {
    proto: &'static str,
    local: (Addr, u16),
    remote: Option<(Addr, u16)>,
    state: u32,
    pid: u32,
}

fn table(tcp: bool, family: u32) -> Vec<Row> {
    let class = if tcp { TCP_TABLE_OWNER_PID_ALL } else { UDP_TABLE_OWNER_PID };
    // SAFETY: the buffer and size are fill's.
    let Ok(buf) = nettools::fill(|b, n| unsafe {
        if tcp { ip::GetExtendedTcpTable(b, n, 1, family, class, 0) } else { ip::GetExtendedUdpTable(b, n, 1, family, class, 0) }
    }) else {
        return Vec::new();
    };
    let t = Rec(buf.as_ptr().cast());
    let n = t.u32(0) as usize;
    let v6 = family == AF_INET6;
    let size = match (tcp, v6) {
        (true, false) => 24,
        (true, true) => 56,
        (false, false) => 12,
        (false, true) => 28,
    };
    let proto = match (tcp, v6) {
        (true, _) => "TCP",
        (false, _) => "UDP",
    };
    (0..n)
        .map(|i| {
            let r = t.at(4 + i * size);
            match (tcp, v6) {
                (true, false) => Row {
                    proto,
                    local: (Addr::V4(r.bytes(4)), port(r.u32(8))),
                    remote: Some((Addr::V4(r.bytes(12)), port(r.u32(16)))),
                    state: r.u32(0),
                    pid: r.u32(20),
                },
                (true, true) => Row {
                    proto,
                    local: (Addr::V6(r.bytes(0), r.u32(16)), port(r.u32(20))),
                    remote: Some((Addr::V6(r.bytes(24), r.u32(40)), port(r.u32(44)))),
                    state: r.u32(48),
                    pid: r.u32(52),
                },
                (false, false) => Row { proto, local: (Addr::V4(r.bytes(0)), port(r.u32(4))), remote: None, state: 0, pid: r.u32(8) },
                (false, true) => Row { proto, local: (Addr::V6(r.bytes(0), r.u32(16)), port(r.u32(20))), remote: None, state: 0, pid: r.u32(24) },
            }
        })
        .collect()
}

fn endpoint(a: &str, v6: bool, port: &str) -> String {
    if v6 { format!("[{a}]:{port}") } else { format!("{a}:{port}") }
}

/// Names for addresses and ports, each looked up once.
struct Names {
    host: String,
    hosts: BTreeMap<Addr, String>,
    services: BTreeMap<(u16, bool), String>,
}

impl Names {
    fn host_of(&mut self, a: Addr) -> String {
        let loopback = matches!(a, Addr::V4([127, ..])) || a == Addr::V6([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1], 0);
        if a.is_unspecified() || loopback {
            return self.host.clone();
        }
        self.hosts.entry(a).or_insert_with(|| nettools::name_of(a).filter(|n| !n.is_empty()).unwrap_or_else(|| a.text())).clone()
    }

    fn service_of(&mut self, p: u16, udp: bool) -> String {
        self.services.entry((p, udp)).or_insert_with(|| nettools::service_of(p, udp).unwrap_or_else(|| format!("{p}"))).clone()
    }
}

fn connections(out: &mut Out, o: &Options, names: &mut Names) {
    let show = |p: &str| o.proto.as_deref().is_none_or(|x| x == p);
    let mut rows = Vec::new();
    if show("tcp") {
        rows.extend(table(true, AF_INET));
    }
    if show("tcpv6") {
        rows.extend(table(true, AF_INET6));
    }
    if o.all && show("udp") {
        rows.extend(table(false, AF_INET));
    }
    if o.all && show("udpv6") {
        rows.extend(table(false, AF_INET6));
    }
    out.line("\r\nActive Connections\r\n");
    if o.pid {
        out.line("  Proto  Local Address          Foreign Address        State           PID");
    } else {
        out.line("  Proto  Local Address          Foreign Address        State");
    }
    for r in &rows {
        if r.remote.is_some() && r.state == LISTEN && !o.all {
            continue;
        }
        let udp = r.remote.is_none();
        let v6 = r.local.0.is_v6();
        let local = endpoint(&r.local.0.text(), v6, &if o.numeric { format!("{}", r.local.1) } else { names.service_of(r.local.1, udp) });
        let remote = match r.remote {
            None => String::from("*:*"),
            Some((a, p)) if o.numeric => endpoint(&a.text(), v6, &format!("{p}")),
            Some((a, p)) => {
                let h = names.host_of(a);
                let p = if p == 0 { String::from("0") } else { names.service_of(p, false) };
                if h.contains(':') { endpoint(&h, v6, &p) } else { format!("{h}:{p}") }
            }
        };
        let state = if udp { "" } else { state_text(r.state) };
        let mut line = format!("  {:<7}{:<23}{:<23}", r.proto, pad(local), pad(remote));
        if o.pid {
            line.push_str(&format!("{state:<16}{}", r.pid));
        } else {
            line.push_str(state);
        }
        out.line(line.trim_end());
    }
}

/// A column's text, with a space after it if it fills the column.
fn pad(s: String) -> String {
    if s.len() >= 23 { format!("{s} ") } else { s }
}

/// Each interface's IPv4 address and metrics, from GetAdaptersAddresses.
struct IfInfo {
    v4: Option<Addr>,
    metric4: u32,
    metric6: u32,
}

fn interface_info() -> BTreeMap<u32, IfInfo> {
    let mut m = BTreeMap::new();
    let Ok(buf) = nettools::adapters(0) else { return m };
    for a in nettools::list(Rec(buf.as_ptr().cast())) {
        let v4 = nettools::list(a.ptr(24)).filter_map(|u| u.socket_address(16)).find(|x| !x.is_v6());
        m.insert(a.u32(4), IfInfo { v4, metric4: a.u32(216), metric6: a.u32(220) });
    }
    m
}

fn routes(out: &mut Out) {
    out.line(RULE);
    out.line("Interface List");
    let mut table: *mut u8 = core::ptr::null_mut();
    // SAFETY: an out pointer.
    if unsafe { ip::GetIfTable2(&mut table) } == 0 {
        let t = Rec(table);
        let mut rows: Vec<Rec> = (0..t.u32(0) as usize).map(|i| t.at(8 + i * 1352)).collect();
        rows.sort_by_key(|r| (r.u32(1128) == 24, r.u32(8)));
        for r in rows {
            let n = (r.u32(1056) as usize).min(8);
            let mac: [u8; 8] = r.bytes(1060);
            let mut s = format!("{:>3}...", r.u32(8));
            if n == 0 {
                s.push_str(&".".repeat(24));
            } else {
                for b in &mac[..n] {
                    s.push_str(&format!("{b:02x} "));
                }
                s.push_str("......");
            }
            s.push_str(&r.wide_in(542, 257));
            out.line(&s);
        }
        // SAFETY: iphlpapi's table.
        unsafe { ip::FreeMibTable(table) };
    }
    out.line(RULE);
    let info = interface_info();
    for (family, title) in [(AF_INET, "IPv4"), (AF_INET6, "IPv6")] {
        out.line(&format!("\r\n{title} Route Table"));
        out.line(RULE);
        out.line("Active Routes:");
        if family == AF_INET {
            out.line("Network Destination        Netmask          Gateway       Interface  Metric");
        } else {
            out.line(" If Metric Network Destination      Gateway");
        }
        let mut table: *mut u8 = core::ptr::null_mut();
        // SAFETY: an out pointer.
        if unsafe { ip::GetIpForwardTable2(family as u16, &mut table) } == 0 {
            let t = Rec(table);
            for i in 0..t.u32(0) as usize {
                let r = t.at(8 + i * 104);
                let index = r.u32(8);
                let (Some(dest), Some(hop)) = (Addr::from_sockaddr(r.at(12)), Addr::from_sockaddr(r.at(44))) else { continue };
                let prefix = r.u8(40);
                let gateway = if hop.is_unspecified() { String::from("On-link") } else { hop.bare() };
                let ifi = info.get(&index);
                if family == AF_INET {
                    let metric = r.u32(84) + ifi.map_or(0, |x| x.metric4);
                    let via = ifi.and_then(|x| x.v4).map_or(String::new(), |a| a.bare());
                    out.line(&format!("{:>17}{:>17}{:>17}{:>16}{:>8}", dest.bare(), nettools::mask_text(prefix), gateway, via, metric));
                } else {
                    let metric = r.u32(84) + ifi.map_or(0, |x| x.metric6);
                    out.line(&format!("{index:>3}{metric:>7} {:<24} {gateway}", format!("{}/{prefix}", dest.bare())));
                }
            }
            // SAFETY: iphlpapi's table.
            unsafe { ip::FreeMibTable(table) };
        }
        out.line(RULE);
        out.line("Persistent Routes:");
        out.line("  None");
    }
}

fn ethernet(out: &mut Out) {
    let mut rx = [0u64; 6];
    let mut tx = [0u64; 5];
    let mut table: *mut u8 = core::ptr::null_mut();
    // SAFETY: an out pointer.
    if unsafe { ip::GetIfTable2(&mut table) } == 0 {
        let t = Rec(table);
        for i in 0..t.u32(0) as usize {
            let r = t.at(8 + i * 1352);
            if r.u32(1128) == 24 {
                continue;
            }
            for (k, v) in rx.iter_mut().enumerate() {
                *v += r.u64(1208 + 8 * k);
            }
            for (k, v) in tx.iter_mut().enumerate() {
                *v += r.u64(1280 + 8 * k);
            }
        }
        // SAFETY: iphlpapi's table.
        unsafe { ip::FreeMibTable(table) };
    }
    out.line("Interface Statistics\r\n");
    out.line("                           Received            Sent\r\n");
    for (k, label) in ["Bytes", "Unicast packets", "Non-unicast packets", "Discards", "Errors"].iter().enumerate() {
        out.line(&format!("{label:<19}{:>16}{:>16}", rx[k], tx[k]));
    }
    out.line(&format!("{:<19}{:>16}", "Unknown protocols", rx[5]));
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let mut out = Out::stdout();
    let o = options(&mut out);
    nettools::start_winsock();
    nettools::catch_ctrl();
    // SAFETY: the buffer and size are fill's.
    let host = nettools::fill(|b, n| unsafe { ip::GetNetworkParams(b, n) }).map(|p| Rec(p.as_ptr().cast()).ansi_in(0, 132)).unwrap_or_default();
    let mut names = Names { host, hosts: BTreeMap::new(), services: BTreeMap::new() };
    loop {
        if o.routes {
            routes(&mut out);
        } else if o.ethernet {
            ethernet(&mut out);
        } else {
            connections(&mut out, &o, &mut names);
        }
        out.flush();
        let Some(secs) = o.interval else { break };
        let until = nettools::ticks() + u64::from(secs) * 1000;
        while nettools::ticks() < until && !nettools::ctrl_c() {
            nettools::sleep(50);
        }
        if nettools::ctrl_c() {
            out.put("^C");
            break;
        }
    }
    out.flush();
    nettools::exit(0)
}
