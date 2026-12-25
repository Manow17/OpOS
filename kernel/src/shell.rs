//! The kernel debug shell (keyboard and serial). A diagnostic tool, not the
//! user-facing terminal.

use crate::arch::cpu;
use crate::mm::{heap, kstack, pmm};
use crate::sched::{self, bench};
use crate::{console, input, percpu, power, time, timer};
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;

const PROMPT: &str = "opos> ";

pub fn spawn() {
    sched::spawn_with("shell", 10, None, run);
}

fn run() {
    kprintln!("OpOS kernel shell. Type `help` for the list of commands.");
    kprintln!("OPOS-SHELL-READY");
    let mut line = String::new();
    loop {
        kprint!("{PROMPT}");
        line.clear();
        loop {
            match input::read_byte() {
                b'\n' => {
                    kprintln!();
                    break;
                }
                0x08 => {
                    if line.pop().is_some() {
                        kprint!("\x08 \x08");
                    }
                }
                0x03 => {
                    kprintln!("^C");
                    line.clear();
                    break;
                }
                // (The desktop test's `run opcomp test` line names nine
                // programs: over 200 characters.)
                b @ 0x20..=0x7E if line.len() < 1024 => {
                    line.push(char::from(b));
                    kprint!("{}", char::from(b));
                }
                _ => {}
            }
        }
        execute(line.trim());
    }
}

const HELP: &[(&str, &str)] = &[
    ("help", "this list"),
    ("echo TEXT", "print TEXT"),
    ("version", "kernel version and phase"),
    ("cpus", "per-CPU state and counters"),
    ("threads", "list kernel threads"),
    ("mem", "memory usage"),
    ("uptime", "time since power-on"),
    ("sleep MS", "sleep for MS milliseconds"),
    ("stat [MS]", "measure CPU idle time over MS milliseconds (default 1000)"),
    ("lat", "measure thread wake-up latency"),
    ("ls", "list the boot programs (initrd)"),
    ("run NAME [ARGS]", "start a program and wait for it (a Windows program gets ARGS on its command line)"),
    ("ps", "list processes"),
    ("kill PID", "terminate a process"),
    ("disks", "list disks and their partitions"),
    ("net", "network interfaces, addresses, routes, neighbours, sockets, counters"),
    ("ping ADDR [-n N] [-l SIZE]", "send echo requests, as Windows's ping"),
    ("vol", "list mounted volumes"),
    ("dir PATH", "list a directory, e.g. dir C:\\"),
    ("type PATH", "print the start of a file"),
    ("fsck X:", "check an OpFS volume"),
    ("sync", "write everything to disk"),
    ("install DISK yes", "erase DISK (e.g. disk1) and install OpOS"),
    ("stress X: N", "write N test files, syncing as it goes"),
    ("verify X: K", "check the files of `stress` after a crash"),
    ("reg list|get|set|flush KEY [NAME] [TEXT]", "registry: e.g. reg set HKLM\\SOFTWARE\\Test Name text"),
    ("clear", "clear the screen"),
    ("reboot", "restart the machine"),
];

fn execute(cmd: &str) {
    let (name, args) = cmd.split_once(' ').map_or((cmd, ""), |(n, a)| (n, a.trim()));
    match name {
        "" => {}
        "help" => {
            for (c, d) in HELP {
                kprintln!("  {c:<12} {d}");
            }
        }
        "echo" => kprintln!("{args}"),
        "version" => kprintln!("OpOS {} ({})", crate::VERSION, crate::PHASE),
        "cpus" => cpus(),
        "threads" => threads(),
        "mem" => mem(),
        "uptime" => {
            let ms = time::now_us() / 1000;
            kprintln!("up {}.{:03} s", ms / 1000, ms % 1000);
        }
        "sleep" => match args.parse::<u64>() {
            Ok(ms) if ms <= 600_000 => sched::sleep_ms(ms),
            _ => kprintln!("usage: sleep MS (at most 600000)"),
        },
        "stat" => stat(args.parse().unwrap_or(1000)),
        "lat" => latency(),
        "clear" => console::clear(),
        "ls" => {
            for f in crate::initrd::files() {
                kprintln!("  {:<16} {:>8} bytes", f.name, f.data.len());
            }
        }
        "run" => run_program(args),
        "ps" => ps(),
        "kill" => match args.parse::<u64>().ok().and_then(crate::proc::find) {
            Some(p) => {
                crate::proc::terminate(&p, 1);
                kprintln!("terminating {} ({})", p.pid, p.name);
            }
            None => kprintln!("usage: kill PID (see `ps`)"),
        },
        "reboot" => {
            crate::audio::save_kept();
            crate::registry::flush_all();
            for v in crate::fs::volumes() {
                let _ = v.flush();
            }
            kprintln!("rebooting...");
            power::reboot();
        }
        "disks" => disks(),
        "net" => net(),
        "ping" => ping(args),
        "vol" => {
            for v in crate::fs::volumes() {
                kprintln!("  {}", crate::fs::describe(&v));
            }
        }
        "dir" => dir(args),
        "type" => type_file(args),
        "fsck" => fsck(args),
        "sync" => {
            for v in crate::fs::volumes() {
                match v.flush() {
                    Ok(()) => kprintln!("  {}: written", v.name()),
                    Err(e) => kprintln!("  {}: {:?}", v.name(), e),
                }
            }
        }
        "install" => install(args),
        "stress" => stress(args),
        "verify" => verify(args),
        "reg" => reg(args),
        other => kprintln!("unknown command `{other}` (try `help`)"),
    }
}

/// `reg list KEY`, `reg get KEY NAME`, `reg set KEY NAME TEXT` (REG_SZ; KEY
/// and the keys above it are made if missing),
/// `reg flush KEY`. KEY is `HKLM\...`, `HKCU\...`, `HKU\...` or
/// `\Registry\...`. Results print as `OPOS-REG ...` lines for the test
/// harness.
fn reg(args: &str) {
    use crate::registry;
    use alloc::format;
    let mut it = args.splitn(4, ' ');
    let (op, key, name, text) = (it.next().unwrap_or(""), it.next().unwrap_or(""), it.next(), it.next());
    let (head, tail) = key.split_once('\\').unwrap_or((key, ""));
    let base = match head.to_ascii_uppercase().as_str() {
        "HKLM" | "HKEY_LOCAL_MACHINE" => "\\Registry\\Machine",
        "HKCU" | "HKEY_CURRENT_USER" => "\\Registry\\User\\.DEFAULT",
        "HKU" | "HKEY_USERS" => "\\Registry\\User",
        "" if key.starts_with('\\') => "",
        _ => {
            kprintln!("usage: reg list|get|set|flush KEY [NAME] [TEXT] (KEY starts with HKLM, HKCU, HKU or \\Registry)");
            return;
        }
    };
    let path: alloc::vec::Vec<u16> = format!("{base}\\{tail}").encode_utf16().collect();
    let path = if base.is_empty() { key.encode_utf16().collect() } else { path };
    let create = (op == "set").then_some(registry::Create { class: &[], volatile: false });
    if op == "set" {
        // The keys on the way are made too (as `reg add` makes them).
        let sep = u16::from(b'\\');
        for (i, _) in path.iter().enumerate().filter(|&(i, &c)| c == sep && i > 0) {
            let _ = registry::open(None, &path[..i], Some(registry::Create { class: &[], volatile: false }), registry::KEY_ALL_ACCESS);
        }
    }
    let k = match registry::open(None, &path, create, registry::KEY_ALL_ACCESS) {
        Ok((k, _)) => k,
        Err(s) => {
            kprintln!("OPOS-REG error {s:#010x} opening {key}");
            return;
        }
    };
    let utf16 = |s: &str| s.encode_utf16().collect::<alloc::vec::Vec<u16>>();
    let show = |v: &opos_hive::Value| {
        let text: String = if v.kind == 1 || v.kind == 2 {
            char::decode_utf16(v.data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0)).map(|c| c.unwrap_or('?')).collect()
        } else {
            format!("({} bytes of type {})", v.data.len(), v.kind)
        };
        format!("{}={}", String::from_utf16_lossy(&v.name), text)
    };
    match (op, name, text) {
        ("list", None, None) => {
            let mut i = 0;
            while let Ok(s) = registry::enumerate_key(&k, i) {
                kprintln!("  [{}]", String::from_utf16_lossy(&s.name));
                i += 1;
            }
            let mut i = 0;
            while let Ok(line) = registry::with_value(&k, registry::Pick::Index(i), show) {
                kprintln!("  {line}");
                i += 1;
            }
        }
        ("get", Some(n), None) => match registry::with_value(&k, registry::Pick::Name(&utf16(n)), show) {
            Ok(line) => kprintln!("OPOS-REG {line}"),
            Err(s) => kprintln!("OPOS-REG missing {n} ({s:#010x})"),
        },
        ("set", Some(n), Some(t)) => {
            let mut data: alloc::vec::Vec<u8> = t.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
            data.shrink_to_fit();
            match registry::set_value(&k, &utf16(n), 1, &data) {
                Ok(()) => kprintln!("OPOS-REG set {n}"),
                Err(s) => kprintln!("OPOS-REG error {s:#010x} setting {n}"),
            }
        }
        ("flush", None, None) => match registry::flush(&k) {
            Ok(()) => kprintln!("OPOS-REG flushed ({})", if registry::persistent() { "saved" } else { "in memory only" }),
            Err(s) => kprintln!("OPOS-REG error {s:#010x} flushing"),
        },
        _ => kprintln!("usage: reg list|get|set|flush KEY [NAME] [TEXT]"),
    }
}

fn disks() {
    use opos_storage::gpt;
    for (i, d) in crate::drivers::block::disks().iter().enumerate() {
        let mib = d.sectors() * u64::from(d.sector_size()) >> 20;
        kprintln!("  disk{i}: {}, {} MiB", d.describe(), mib);
        match gpt::read(&mut crate::fs::KernelDisk(d.clone())) {
            Ok(Some(t)) => {
                for p in &t.partitions {
                    let kind = match p.type_guid {
                        g if g == gpt::ESP => "EFI system",
                        g if g == gpt::OPFS => "OpFS",
                        g if g == gpt::BASIC_DATA => "basic data",
                        _ => "other",
                    };
                    kprintln!("    {:<10} {:>8} MiB  {:?}  {}", kind, p.sectors() * u64::from(d.sector_size()) >> 20, p.name, p.unique_guid);
                }
            }
            Ok(None) => kprintln!("    no GPT"),
            Err(e) => kprintln!("    partition table: {:?}", e),
        }
    }
}

fn net() {
    use crate::drivers::net::{self, Filter};
    let list = net::interfaces();
    if list.is_empty() {
        kprintln!("  no network interfaces");
    }
    for i in list {
        let d = &i.dev;
        let link = d.link();
        let speed = if link.mbps == 0 { alloc::string::String::new() } else { alloc::format!(", {} Mb/s", link.mbps) };
        kprintln!("  {} {}: {}, MAC {}, MTU {}", i.index, i.name, d.describe(), net::mac_string(&d.mac()), net::MTU);
        let o = d.offloads();
        let offloads = [(o.tx_ipv4_checksum, "IPv4 checksum"), (o.tx_l4_checksum, "TCP/UDP checksum"), (o.rx_checksum, "receive checksum")];
        let offered: alloc::vec::Vec<&str> = offloads.iter().filter(|(on, _)| *on).map(|(_, n)| *n).collect();
        kprintln!(
            "    link {}{speed}; filter: {}; offloads: {}",
            if link.up { "up" } else { "down" },
            match d.filter() {
                Filter::Everything => "every frame",
                Filter::OwnAndMulticast => "own address, broadcast, all multicast",
            },
            if offered.is_empty() { alloc::string::String::from("none") } else { offered.join(", ") }
        );
        let c = d.counters().snapshot();
        kprintln!(
            "    received {} frames, {} bytes, {} errors, {} unclaimed",
            c.rx_frames,
            c.rx_bytes,
            c.rx_errors,
            i.unclaimed.load(core::sync::atomic::Ordering::Relaxed)
        );
        kprintln!(
            "    sent {} frames, {} bytes, {} refused, {} ring full, {} bad completions",
            c.tx_frames,
            c.tx_bytes,
            c.tx_errors,
            c.tx_full,
            c.tx_bad_completions
        );
        kprintln!("    {} interrupts, {} link changes, {} of {} transmit buffers free", c.interrupts, c.link_changes, d.tx_free(), d.tx_capacity());
    }
    net_stack();
}

/// The protocol stack's side of `net`.
fn net_stack() {
    use alloc::format;
    let ids = crate::net::identities();
    let lines = crate::net::with(|s, _, now| {
        let mut out: Vec<String> = Vec::new();
        for f in s.interfaces() {
            let id = ids.iter().find(|i| i.index == f.index);
            out.push(format!("  {} {}: LUID {:#x}, GUID {}", f.index, id.map_or("?", |i| i.name.as_str()), id.map_or(0, |i| i.luid), id.map_or("?", |i| i.guid.as_str())));
            for a in &f.addrs {
                out.push(format!("    {}/{} {:?} ({:?})", a.ip, a.prefix, a.origin, a.state));
            }
            if let Some(c) = &f.dhcp {
                let lease = match &f.lease {
                    Some(l) => format!(", lease {} s from {}, T1 in {} s", l.lease_s, l.server, l.t1_at().saturating_sub(now) / 1_000_000),
                    None => String::new(),
                };
                out.push(format!("    DHCP {}{lease}", c.state.name()));
            }
            for (ip, e) in f.arp.iter() {
                out.push(format!("    neighbour {ip} {} {:?}", crate::drivers::net::mac_string(&e.mac), e.state));
            }
            let v = &f.v6;
            for a in &v.addrs {
                let life = if a.valid_until == u64::MAX { String::new() } else { format!(", valid {} s, preferred {} s", a.valid_until.saturating_sub(now) / 1_000_000, a.preferred_until.saturating_sub(now) / 1_000_000) };
                out.push(format!("    {}/{} {:?} ({:?}{life})", a.ip, a.prefix, a.origin, a.state));
            }
            if v.enabled {
                out.push(format!("    IPv6 MTU {}, hop limit {}, reachable time {} ms, retransmission {} ms", v.mtu, v.hop_limit, v.reachable_us / 1000, v.retrans_us / 1000));
            }
            for r in &v.routers {
                out.push(format!("    router {} for {} s", r.addr, r.until.saturating_sub(now) / 1_000_000));
            }
            for p in &v.prefixes {
                out.push(format!("    on-link {}/{} for {} s", p.prefix, p.len, p.until.saturating_sub(now) / 1_000_000));
            }
            for (d, _) in &v.rdnss {
                out.push(format!("    DNS server {d}"));
            }
            for (ip, e) in v.nd.iter() {
                out.push(format!("    neighbour {ip} {} {}{}", crate::drivers::net::mac_string(&e.mac), e.state.name(), if e.router { " (router)" } else { "" }));
            }
        }
        for r in s.routes() {
            let via = r.gateway.map_or(String::from("on link"), |g| format!("via {g}"));
            out.push(format!("  route {}/{} {via} on {} (metric {})", r.dest, r.prefix, r.iface, r.metric));
        }
        for k in s.sockets() {
            let addr = |a: Option<opos_net::SockAddr>| a.map_or(String::from("*"), |a| format!("{a}"));
            if k.udp {
                out.push(format!("  UDP {} {} ({} bytes queued, {} dropped)", addr(k.local), addr(k.remote), k.queued, k.dropped));
            } else {
                out.push(format!("  echo socket (identifier {})", k.dropped));
            }
        }
        for t in s.tcp_sockets() {
            let a = |x: Option<opos_net::SockAddr>| x.map_or(String::from("*"), |a| format!("{a}"));
            let detail = match t.state {
                opos_net::tcp::State::Listen => format!("{} waiting to be accepted", t.accept_queue),
                _ => {
                    let mut opts = String::new();
                    if let Some((ours, theirs)) = t.wscale {
                        opts.push_str(&format!(", shifts {ours}/{theirs}"));
                    }
                    if t.sack {
                        opts.push_str(", SACK");
                    }
                    if t.timestamps {
                        opts.push_str(", timestamps");
                    }
                    format!(
                        "{} unread, {} unsent, MSS {}, RTO {} ms, {} {} cwnd {} ssthresh {}, buffers {}/{}{opts}{}",
                        t.unread,
                        t.unsent,
                        t.mss,
                        t.rto_us / 1000,
                        t.congestion,
                        t.phase,
                        t.cwnd,
                        t.ssthresh,
                        t.rcvbuf,
                        t.sndbuf,
                        t.error.map(|e| format!(", {e:?}")).unwrap_or_default()
                    )
                }
            };
            out.push(format!("  TCP {} {} {}{} ({detail})", a(t.local), a(t.remote), t.state.name(), if t.orphan { " (closed)" } else { "" }));
        }
        let st = &s.stats;
        let tc = &st.tcp;
        out.push(format!(
            "  TCP: {} in, {} out, {} active opens, {} passive opens, {} retransmitted ({} fast, {} timeouts), {} resets in, {} out, {} challenge ACKs, {} timed out",
            tc.segs_in, tc.segs_out, tc.active_opens, tc.passive_opens, tc.retransmits, tc.fast_retransmits, tc.timeouts, tc.resets_in, tc.resets_out, tc.challenge_acks, tc.timed_out
        ));
        out.push(format!(
            "  TCP recovery: {} SACK recoveries, {} tail-loss probes ({} repaired a loss), {} D-SACKs in, {} PAWS drops, {} without timestamps, path MTU {} updated ({} refused), {} receive buffers grown",
            tc.sack_recoveries, tc.tlp_probes, tc.tlp_recoveries, tc.dsacks_in, tc.paws_drops, tc.no_timestamp, tc.pmtu_updates, tc.pmtu_refused, tc.rcvbuf_grown
        ));
        out.push(format!(
            "  IPv4: {} in, {} delivered, {} out, {} fragments in, {} reassembled, {} fragments out; ICMP {} in, {} out ({} errors); UDP {} in, {} out; ARP {} in, {} requests, {} replies, {} probes, {} announcements; {} conflicts",
            st.ip_in, st.ip_delivered, st.ip_out, st.fragments_in, st.reassembled, st.fragments_out, st.icmp_in, st.icmp_out, st.icmp_errors_out, st.udp_in, st.udp_out, st.arp_in, st.arp_requests_out, st.arp_replies_out, st.arp_probes_out, st.arp_announcements_out, st.conflicts
        ));
        out.push(format!(
            "  IPv6: {} in, {} delivered, {} out, {} fragments in, {} reassembled, {} fragments out; ICMPv6 {} in, {} out ({} errors); ND {} solicitations, {} advertisements, {} router solicitations, {} router advertisements in, {} redirects in; MLD {} reports; {} duplicate addresses",
            st.ip6_in, st.ip6_delivered, st.ip6_out, st.fragments6_in, st.reassembled6, st.fragments6_out, st.icmp6_in, st.icmp6_out, st.icmp6_errors_out, st.solicits_out, st.adverts_out, st.router_solicits_out, st.router_adverts_in, st.redirects_in, st.mld_reports_out, st.dad_conflicts
        ));
        out.push(format!("  dropped: {} ({} buffered bytes)", st.total_drops(), s.buffered()));
        out
    });
    for l in lines.unwrap_or_default() {
        kprintln!("{l}");
    }
}

/// `ping ADDR [-n N] [-l SIZE]`: echo requests a second apart, printed as
/// Windows's ping prints them.
fn ping(args: &str) {
    use opos_net::stack::EchoEvent;
    let mut words = args.split_whitespace();
    let (mut target, mut count, mut size) = (None, 4u32, 32usize);
    while let Some(w) = words.next() {
        match w {
            "-n" => count = words.next().and_then(|n| n.parse().ok()).unwrap_or(0),
            "-l" => size = words.next().and_then(|n| n.parse().ok()).unwrap_or(usize::MAX),
            a => target = opos_net::Ipv4::parse(a).map(opos_net::IpAddr::V4).or_else(|| opos_net::Ipv6::parse(a).map(opos_net::IpAddr::V6)),
        }
    }
    let Some(dst) = target.filter(|_| (1..=1000).contains(&count) && size <= 65_500) else {
        kprintln!("usage: ping ADDR [-n COUNT (1-1000)] [-l SIZE (0-65500)]");
        return;
    };
    let Ok(p) = crate::net::Pinger::open() else {
        kprintln!("ping: no echo socket");
        return;
    };
    kprintln!("Pinging {dst} with {size} bytes of data:");
    let data: alloc::vec::Vec<u8> = (0..size).map(|i| b'a' + (i % 23) as u8).collect();
    let (mut got, mut min, mut max, mut sum) = (0u32, u64::MAX, 0u64, 0u64);
    for seq in 0..count {
        let t = crate::arch::cpu::rdtsc();
        if let Err(e) = p.send(dst, seq as u16, &data, false) {
            kprintln!("PING: transmit failed ({e:?}).");
        } else {
            match p.recv(4_000) {
                Some(EchoEvent::Reply { from, data: d, ttl, .. }) => {
                    let ms = time::ticks_to_us(crate::arch::cpu::rdtsc() - t) / 1000;
                    let shown = if ms == 0 { alloc::string::String::from("<1ms") } else { alloc::format!("={ms}ms") };
                    // Windows prints neither for IPv6.
                    if dst.is_v6() {
                        kprintln!("Reply from {from}: time{shown}");
                    } else {
                        kprintln!("Reply from {from}: bytes={} time{shown} TTL={ttl}", d.len());
                    }
                    got += 1;
                    min = min.min(ms);
                    max = max.max(ms);
                    sum += ms;
                }
                Some(EchoEvent::Error { from, kind, code, .. }) => {
                    let what = match (dst.is_v6(), kind, code) {
                        (true, 1, 0) => "Destination net unreachable.",
                        (true, 1, 4) => "Destination port unreachable.",
                        (true, 1, _) => "Destination host unreachable.",
                        (true, 3, _) => "TTL expired in transit.",
                        (true, _, _) => "Error.",
                        (_, 3, 0) => "Destination net unreachable.",
                        (_, 3, 1) => "Destination host unreachable.",
                        (_, 3, 3) => "Destination port unreachable.",
                        (_, 11, _) => "TTL expired in transit.",
                        _ => "Error.",
                    };
                    kprintln!("Reply from {from}: {what}");
                }
                None => kprintln!("Request timed out."),
            }
        }
        let spent = time::ticks_to_us(crate::arch::cpu::rdtsc() - t) / 1000;
        if seq + 1 < count && spent < 1000 {
            sched::sleep_ms(1000 - spent);
        }
    }
    kprintln!("\nPing statistics for {dst}:");
    kprintln!("    Packets: Sent = {count}, Received = {got}, Lost = {} ({}% loss),", count - got, (count - got) * 100 / count);
    if got > 0 {
        kprintln!("Approximate round trip times in milli-seconds:");
        kprintln!("    Minimum = {min}ms, Maximum = {max}ms, Average = {}ms", sum / u64::from(got));
    }
}

fn dir(args: &str) {
    let Some((vol, rel)) = crate::fs::parse_dos_path(args) else {
        kprintln!("usage: dir X:\\PATH (see `vol`)");
        return;
    };
    let f = match crate::fs::open(&vol, &rel, crate::fs::Disposition::Open, Some(true), false) {
        Ok((f, _)) => f,
        Err(e) => {
            kprintln!("{args}: {e:?}");
            return;
        }
    };
    let (mut files, mut dirs, mut bytes) = (0, 0, 0);
    let mut cookie = 0;
    loop {
        match f.readdir(cookie) {
            Ok(Some((e, next))) => {
                cookie = next;
                if e.info.dir {
                    dirs += 1;
                    kprintln!("  {:<12} {}", "<DIR>", e.name);
                } else {
                    files += 1;
                    bytes += e.info.size;
                    kprintln!("  {:>12} {}", e.info.size, e.name);
                }
            }
            Ok(None) => break,
            Err(e) => {
                kprintln!("  error: {e:?}");
                break;
            }
        }
    }
    kprintln!("  {files} file(s), {bytes} bytes; {dirs} director(ies)");
}

fn type_file(args: &str) {
    let Some((vol, rel)) = crate::fs::parse_dos_path(args) else {
        kprintln!("usage: type X:\\PATH");
        return;
    };
    match crate::fs::open(&vol, &rel, crate::fs::Disposition::Open, Some(false), false) {
        Ok((f, _)) => {
            let mut buf = [0u8; 4096];
            match f.read(0, &mut buf) {
                Ok(n) => kprintln!("{}", alloc::string::String::from_utf8_lossy(&buf[..n])),
                Err(e) => kprintln!("{args}: {e:?}"),
            }
        }
        Err(e) => kprintln!("{args}: {e:?}"),
    }
}

fn fsck(args: &str) {
    let Some(v) = args.chars().next().and_then(crate::fs::volume) else {
        kprintln!("usage: fsck X:");
        return;
    };
    match &mut *v.fs.lock() {
        crate::fs::FsKind::Opfs(f) => match f.fsck() {
            Ok(e) if e.is_empty() => kprintln!("  {}: clean", v.name()),
            Ok(e) => {
                for line in &e {
                    kprintln!("  {line}");
                }
                kprintln!("  {}: {} problem(s)", v.name(), e.len());
            }
            Err(e) => kprintln!("  {}: {:?}", v.name(), e),
        },
        crate::fs::FsKind::Fat(_) => kprintln!("  {}: FAT volumes have no checker yet", v.name()),
        crate::fs::FsKind::System => {}
    }
}

fn install(args: &str) {
    let mut a = args.split_whitespace();
    let (disk, confirm) = (a.next(), a.next());
    let Some(n) = disk.and_then(|d| d.strip_prefix("disk")).and_then(|d| d.parse::<usize>().ok()) else {
        kprintln!("usage: install diskN yes   (see `disks`; everything on the disk is erased)");
        return;
    };
    if confirm != Some("yes") {
        kprintln!("this erases everything on disk{n}; type `install disk{n} yes` to go ahead");
        return;
    }
    kprintln!("installing OpOS on disk{n}...");
    match crate::fs::install::install(n) {
        Ok(r) => {
            kprintln!("installed: {} boot program(s), {} sound(s), {} KiB copied", r.programs, r.sounds, r.bytes_copied >> 10);
            kprintln!("  EFI system partition {}", r.esp);
            kprintln!("  OpOS partition       {}", r.system);
            kprintln!("OPOS-INSTALLED disk{n}");
        }
        Err(e) => kprintln!("install failed: {e}"),
    }
}

// The files of `stress`: file k has a size and contents that depend only
// on k, so a check after a crash knows exactly what each should hold.
fn stress_size(k: u64) -> u64 {
    4096 * ((k * 37) % 300) + (k * 13) % 4096
}

fn stress_byte(k: u64, o: u64) -> u8 {
    (o.wrapping_mul(31) ^ k.wrapping_mul(7) ^ (o >> 12)) as u8
}

fn stress_args(args: &str) -> Option<(alloc::sync::Arc<crate::fs::Volume>, u64)> {
    let mut a = args.split_whitespace();
    let v = a.next()?.chars().next().and_then(crate::fs::volume)?;
    Some((v, a.next()?.parse().ok()?))
}

fn stress(args: &str) {
    use crate::fs::{Disposition, open};
    let Some((v, n)) = stress_args(args) else {
        kprintln!("usage: stress X: COUNT");
        return;
    };
    if let Err(e) = open(&v, "\\stress", Disposition::OpenIf, Some(true), true) {
        kprintln!("stress: {e:?}");
        return;
    }
    for k in 0..n {
        let name = alloc::format!("\\stress\\f{k}");
        let size = stress_size(k);
        let r = open(&v, &name, Disposition::OverwriteIf, Some(false), false).and_then(|(f, _)| {
            let mut chunk = alloc::vec![0u8; 64 * 1024];
            let mut o = 0;
            while o < size {
                let n = (size - o).min(chunk.len() as u64) as usize;
                for (i, b) in chunk[..n].iter_mut().enumerate() {
                    *b = stress_byte(k, o + i as u64);
                }
                f.write(o, &chunk[..n])?;
                o += n as u64;
            }
            Ok(())
        });
        if let Err(e) = r {
            kprintln!("stress: {name}: {e:?}");
            return;
        }
        if k % 5 == 4 {
            match v.flush() {
                Ok(()) => kprintln!("OPOS-SYNCED {k}"),
                Err(e) => {
                    kprintln!("stress: sync: {e:?}");
                    return;
                }
            }
        }
    }
    kprintln!("OPOS-STRESS-DONE {n}");
}

fn verify(args: &str) {
    use crate::fs::{Disposition, open};
    let Some((v, synced)) = stress_args(args) else {
        kprintln!("usage: verify X: LAST-SYNCED");
        return;
    };
    let (mut complete, mut partial, mut bad) = (0u64, 0u64, 0u64);
    let mut k = 0;
    loop {
        let name = alloc::format!("\\stress\\f{k}");
        let f = match open(&v, &name, Disposition::Open, Some(false), false) {
            Ok((f, _)) => f,
            Err(_) if k > synced => break,
            Err(e) => {
                kprintln!("verify: synced file {name} is missing: {e:?}");
                bad += 1;
                k += 1;
                continue;
            }
        };
        let size = f.info().map(|i| i.size).unwrap_or(u64::MAX);
        let want = stress_size(k);
        // Every file holds a prefix of its contents; synced ones are whole.
        let mut ok = size <= want && (k > synced || size == want);
        let mut buf = alloc::vec![0u8; 64 * 1024];
        let mut o = 0;
        while ok && o < size {
            let n = (size - o).min(buf.len() as u64) as usize;
            match f.read(o, &mut buf[..n]) {
                Ok(m) if m == n => ok = buf[..n].iter().enumerate().all(|(i, &b)| b == stress_byte(k, o + i as u64)),
                _ => ok = false,
            }
            o += n as u64;
        }
        if !ok {
            kprintln!("verify: {name}: size {size} (should be {want}) or contents wrong");
            bad += 1;
        } else if size == want {
            complete += 1;
        } else {
            partial += 1;
        }
        k += 1;
    }
    let clean = match &mut *v.fs.lock() {
        crate::fs::FsKind::Opfs(f) => f.fsck().map(|e| e.is_empty()).unwrap_or(false),
        crate::fs::FsKind::Fat(_) | crate::fs::FsKind::System => true,
    };
    let verdict = if bad == 0 && clean { "ok" } else { "FAILED" };
    kprintln!("OPOS-VERIFY {verdict} complete={complete} partial={partial} bad={bad} fsck={}", if clean { "clean" } else { "errors" });
}

fn run_program(args: &str) {
    let (name, rest) = args.split_once(' ').map_or((args, ""), |(n, r)| (n, r.trim()));
    if name.is_empty() {
        kprintln!("usage: run NAME [ARGUMENTS]");
        return;
    }
    let name = if name.contains('.') { alloc::string::String::from(name) } else { alloc::format!("{name}.exe") };
    match crate::proc::spawn_args(&name, rest) {
        Ok(p) => {
            kprintln!("started {} as process {}", p.name, p.pid);
            // While it runs, what is typed is console input (Ctrl+C
            // included), fed in by a helper thread.
            crate::wincon::set_foreground(p.pid);
            let stop = alloc::sync::Arc::new(core::sync::atomic::AtomicBool::new(false));
            let forwarder = {
                let stop = stop.clone();
                sched::spawn("console-input", move || {
                    let console = crate::wincon::system();
                    while let Some(b) = input::read_byte_or_stop(&stop) {
                        console.input_byte(b);
                    }
                })
            };
            let status = crate::proc::wait_exit(&p, 600_000);
            stop.store(true, Ordering::Release);
            input::wake_readers();
            forwarder.join();
            crate::wincon::set_foreground(0);
            match status {
                Some(s) => kprintln!("OPOS-RUN {} exit={:#010x} {}", p.name, s as u32, crate::ntstatus::name(s)),
                None => kprintln!("{} is still running after 10 minutes", p.name),
            }
        }
        Err(e) => kprintln!("cannot start {name}: {:#010x} {}", e as u32, crate::ntstatus::name(e)),
    }
}

fn ps() {
    kprintln!("  {:<6} {:<14} {:>7} {:>8} {:>8} {:>10}", "pid", "name", "threads", "handles", "regions", "commit KiB");
    for p in crate::proc::processes() {
        kprintln!(
            "  {:<6} {:<14} {:>7} {:>8} {:>8} {:>10}",
            p.pid,
            p.name,
            p.thread_count(),
            p.handles.lock().len(),
            p.aspace.region_count(),
            p.aspace.committed_pages() * 4
        );
    }
}

fn cpus() {
    let online = percpu::online_count();
    let total = percpu::all().count();
    kprintln!("CPUs online: {online}/{total}, timer: {:?}", timer::mode());
    kprintln!(
        "  system calls {}, FPU state {} bytes per user thread",
        crate::syscall::count(),
        crate::arch::fpu::area_size()
    );
    for p in percpu::all() {
        let since = p.stats.online_tsc.load(Ordering::Relaxed);
        let up = cpu::rdtsc().saturating_sub(since).max(1);
        let idle = p.stats.idle_ticks();
        kprintln!(
            "  cpu{:<2} apic {:<3} {}  idle {:>5.1}%  switches {:<7} irqs {:<7} timer {:<6} ipis {}",
            p.index,
            p.apic_id,
            if p.online.load(Ordering::Relaxed) { "online " } else { "offline" },
            idle as f64 * 100.0 / up as f64,
            p.stats.context_switches.load(Ordering::Relaxed),
            p.stats.interrupts.load(Ordering::Relaxed),
            p.stats.timer_interrupts.load(Ordering::Relaxed),
            p.stats.ipis.load(Ordering::Relaxed),
        );
    }
}

fn threads() {
    let mut list = sched::threads();
    list.sort_by_key(|t| t.id);
    kprintln!("  {:<4} {:<14} {:<9} {:>4} {:>4} {:>10}", "id", "name", "state", "prio", "cpu", "run ms");
    for t in list {
        kprintln!(
            "  {:<4} {:<14} {:<9} {:>4} {:>4} {:>10}",
            t.id,
            t.name,
            t.state().name(),
            t.priority(),
            t.last_cpu(),
            time::ticks_to_ms(t.run_time())
        );
    }
}

fn mem() {
    let p = pmm::stats();
    let h = heap::stats();
    let k = kstack::stats();
    kprintln!("  physical  {} MiB managed, {} MiB free, {} KiB in use", p.managed >> 20, p.free >> 20, (p.managed - p.free) >> 10);
    kprintln!("  heap      {} KiB small ({} KiB in use), {} KiB large", h.small_reserved >> 10, h.small_in_use >> 10, h.large >> 10);
    kprintln!("  stacks    {} live, {} slots mapped ({} KiB each)", k.live, k.slots, kstack::STACK_SIZE >> 10);
    kprintln!(
        "  user      {} KiB in user pages and {} cached image template(s)",
        pmm::user_frames() * 4,
        crate::proc::image::cached()
    );
    let (charged, limit) = crate::mm::aspace::commit_stats();
    kprintln!("  commit    {} KiB of {} KiB committed", charged * 4, limit * 4);
}

/// Idle percentage and timer interrupts per CPU over `ms` milliseconds.
pub fn measure_idle(ms: u64) -> Vec<(usize, f64, u64)> {
    let snap = |p: &percpu::PerCpu| (p.stats.idle_ticks(), p.stats.timer_interrupts.load(Ordering::Relaxed));
    let before: Vec<_> = percpu::online().map(|p| (p.index, snap(p))).collect();
    let t0 = cpu::rdtsc();
    sched::sleep_ms(ms);
    let elapsed = cpu::rdtsc() - t0;
    before
        .into_iter()
        .filter_map(|(i, (idle0, irq0))| {
            let p = percpu::get(i)?;
            let (idle1, irq1) = snap(p);
            Some((i, (idle1 - idle0) as f64 * 100.0 / elapsed as f64, irq1 - irq0))
        })
        .collect()
}

fn stat(ms: u64) {
    let results = measure_idle(ms.clamp(10, 60_000));
    let mut total = 0.0;
    let mut irqs = 0;
    for (i, idle, timer_irqs) in &results {
        kprintln!("  cpu{i:<2} idle {idle:>5.1}%  timer interrupts {timer_irqs}");
        total += idle;
        irqs += timer_irqs;
    }
    let avg = total / results.len().max(1) as f64;
    kprintln!("OPOS-IDLE pct={avg:.1} timer_irqs={irqs} ms={ms}");
}

fn latency() {
    let cpus = percpu::online_count();
    let report = |label: &str, l: bench::Latency| {
        kprintln!(
            "  {label:<10} min {:>6.1} us  avg {:>6.1} us  max {:>7.1} us  ({} samples)",
            l.min_ns as f64 / 1000.0,
            l.avg_ns as f64 / 1000.0,
            l.max_ns as f64 / 1000.0,
            l.samples
        );
    };
    report("same CPU", bench::wake_latency(0, 0, 200));
    // Another online CPU (not necessarily index 1: an AP may have failed).
    if let Some(other) = percpu::online().map(|p| p.index).find(|&i| i != 0) {
        report("cross CPU", bench::wake_latency(0, other, 200));
    } else if cpus > 1 {
        kprintln!("  cross CPU  (no second CPU online)");
    }
}
