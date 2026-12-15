//! ping.exe: sends ICMP echo requests through iphlpapi (IcmpSendEcho2,
//! Icmp6SendEcho2) and reports the replies as Windows's ping does.
//!
//! Options: -t, -a, -n count, -l size, -f, -i TTL, -v TOS (accepted and
//! ignored, as on Windows now), -w timeout, -4, -6. Ctrl+Break shows the
//! statistics and goes on; Ctrl+C shows them and stops. The exit code is
//! 0 when some reply came, otherwise 1.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use nettools::{Addr, Out, ip};

const USAGE: &str = "\r\n\
Usage: ping [-t] [-a] [-n count] [-l size] [-f] [-i TTL] [-v TOS]\r\n\
            [-w timeout] [-4] [-6] target_name\r\n\
\r\n\
Options:\r\n\
    -t             Ping the specified host until stopped.\r\n\
                   To see statistics and continue - type Control-Break;\r\n\
                   To stop - type Control-C.\r\n\
    -a             Resolve addresses to hostnames.\r\n\
    -n count       Number of echo requests to send.\r\n\
    -l size        Send buffer size.\r\n\
    -f             Set Don't Fragment flag in packet (IPv4-only).\r\n\
    -i TTL         Time To Live.\r\n\
    -v TOS         Type Of Service (IPv4-only; ignored).\r\n\
    -w timeout     Timeout in milliseconds to wait for each reply.\r\n\
    -4             Force using IPv4.\r\n\
    -6             Force using IPv6.\r\n";

struct Options {
    forever: bool,
    names: bool,
    count: u32,
    size: u16,
    df: bool,
    ttl: u8,
    timeout: u32,
    family: u32,
    target: String,
}

fn fail(out: &mut Out, msg: &str) -> ! {
    out.line(msg);
    out.flush();
    nettools::exit(1)
}

fn options(out: &mut Out) -> Options {
    let mut o = Options { forever: false, names: false, count: 4, size: 32, df: false, ttl: 128, timeout: 4000, family: 0, target: String::new() };
    let args = nettools::arguments();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        let Some(opt) = nettools::option(a) else {
            if !o.target.is_empty() {
                fail(out, &format!("Bad parameter {a}."));
            }
            o.target = a.clone();
            continue;
        };
        let mut value = |name: &str, lo: u64, hi: u64| -> u64 {
            let Some(v) = args.get(i) else { fail(out, &format!("Value must be supplied for option -{name}.")) };
            i += 1;
            match v.parse::<u64>() {
                Ok(n) if (lo..=hi).contains(&n) => n,
                _ => fail(out, &format!("Bad value for option -{name}, valid range is from {lo} to {hi}.")),
            }
        };
        match opt.as_str() {
            "t" => o.forever = true,
            "a" => o.names = true,
            "f" => o.df = true,
            "4" => o.family = nettools::AF_INET,
            "6" => o.family = nettools::AF_INET6,
            "n" => o.count = value("n", 1, u64::from(u32::MAX)) as u32,
            "l" => o.size = value("l", 0, 65500) as u16,
            "i" => o.ttl = value("i", 1, 255) as u8,
            "v" => _ = value("v", 0, 255),
            "w" => o.timeout = value("w", 0, u64::from(u32::MAX)) as u32,
            "?" => {
                out.put(USAGE);
                out.flush();
                nettools::exit(0)
            }
            _ => {
                out.line(&format!("Bad option {a}."));
                out.put(USAGE);
                out.flush();
                nettools::exit(1)
            }
        }
    }
    if o.target.is_empty() {
        out.put(USAGE);
        out.flush();
        nettools::exit(1)
    }
    if o.df && o.family == nettools::AF_INET6 {
        fail(out, "The option -f is only supported for IPv4.");
    }
    o
}

/// What a status other than success says.
fn status_text(s: u32) -> String {
    String::from(match s {
        11002 => "Destination net unreachable.",
        11003 => "Destination host unreachable.",
        11004 => "Destination protocol unreachable.",
        11005 => "Destination port unreachable.",
        11009 => "Packet needs to be fragmented but DF set.",
        11010 => "Request timed out.",
        11013 => "TTL expired in transit.",
        11014 => "TTL expired during reassembly.",
        11015 => "Parameter problem.",
        11018 => "Bad destination.",
        11050 => "General failure.",
        _ => return format!("Error due to lack of resources ({s})."),
    })
}

#[derive(Default)]
struct Stats {
    sent: u32,
    received: u32,
    times: Vec<u32>,
}

fn statistics(out: &mut Out, who: &str, s: &Stats) {
    let lost = s.sent - s.received;
    let loss = if s.sent == 0 { 0 } else { u64::from(lost) * 100 / u64::from(s.sent) };
    out.put(&format!("\r\nPing statistics for {who}:\r\n"));
    out.put(&format!("    Packets: Sent = {}, Received = {}, Lost = {lost} ({loss}% loss),\r\n", s.sent, s.received));
    if !s.times.is_empty() {
        let min = s.times.iter().min().copied().unwrap_or(0);
        let max = s.times.iter().max().copied().unwrap_or(0);
        let avg = s.times.iter().map(|&t| u64::from(t)).sum::<u64>() / s.times.len() as u64;
        out.put("Approximate round trip times in milli-seconds:\r\n");
        out.put(&format!("    Minimum = {min}ms, Maximum = {max}ms, Average = {avg}ms\r\n"));
    }
}

fn time_text(rtt: u32) -> String {
    if rtt == 0 { String::from("time<1ms") } else { format!("time={rtt}ms") }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let mut out = Out::stdout();
    let o = options(&mut out);
    nettools::start_winsock();
    let (addrs, literal) = nettools::resolve(&o.target, o.family);
    let Some(&dst) = addrs.first() else {
        fail(&mut out, &format!("Ping request could not find host {}. Please check the name and try again.", o.target))
    };
    if o.df && dst.is_v6() {
        fail(&mut out, "The option -f is only supported for IPv4.");
    }
    let shown = dst.text();
    let name = if !literal { Some(o.target.clone()) } else if o.names { nettools::name_of(dst) } else { None };
    match &name {
        Some(n) => out.line(&format!("\r\nPinging {n} [{shown}] with {} bytes of data:", o.size)),
        None => out.line(&format!("\r\nPinging {shown} with {} bytes of data:", o.size)),
    }
    nettools::catch_ctrl();
    // SAFETY: plain calls.
    let h = unsafe { if dst.is_v6() { ip::Icmp6CreateFile() } else { ip::IcmpCreateFile() } };
    if h == usize::MAX {
        fail(&mut out, &format!("PING: transmit failed. Error code {}.", nettools::last_error()));
    }
    let data: Vec<u8> = (0..usize::from(o.size)).map(|i| b'a' + (i % 23) as u8).collect();
    // IP_OPTION_INFORMATION: Ttl, Tos, Flags (DF 2), OptionsSize, OptionsData.
    // (Aligned as the structure is: it holds a pointer.)
    let opts: [u64; 2] = [u64::from(o.ttl) | if o.df { 2 << 16 } else { 0 }, 0];
    let mut reply = vec![0u64; (usize::from(o.size) + 8 + 64).div_ceil(8)];
    let reply_size = (reply.len() * 8) as u32;
    let mut stats = Stats::default();
    let mut n = 0u32;
    let mut stopped = false;
    while o.forever || n < o.count {
        n += 1;
        let began = nettools::ticks();
        stats.sent += 1;
        let r = nettools::Rec(reply.as_ptr().cast());
        // SAFETY: the buffers are ours and as large as said.
        let got = unsafe {
            match dst {
                Addr::V4(a) => ip::IcmpSendEcho2(h, 0, 0, 0, u32::from_le_bytes(a), data.as_ptr(), o.size, opts.as_ptr().cast(), reply.as_mut_ptr().cast(), reply_size, o.timeout),
                Addr::V6(..) => {
                    let src = Addr::V6([0; 16], 0).sockaddr(0);
                    let to = dst.sockaddr(0);
                    ip::Icmp6SendEcho2(h, 0, 0, 0, src.as_ptr(), to.as_ptr(), data.as_ptr(), o.size, opts.as_ptr().cast(), reply.as_mut_ptr().cast(), reply_size, o.timeout)
                }
            }
        };
        if got == 0 {
            match nettools::last_error() {
                e @ (11010 | 11050) => out.line(&status_text(e)),
                e if (11000..11050).contains(&e) => out.line(&format!("PING: transmit failed. {}", status_text(e))),
                e => out.line(&format!("PING: transmit failed. Error code {e}.")),
            }
        } else {
            let (from, status, rtt) = match dst {
                Addr::V4(_) => (Addr::V4(r.bytes(0)), r.u32(4), r.u32(8)),
                Addr::V6(..) => (Addr::V6(r.bytes(6), r.u32(22)), r.u32(28), r.u32(32)),
            };
            let from = from.text();
            stats.received += 1;
            if status == 0 {
                stats.times.push(rtt);
                match dst {
                    Addr::V4(_) => out.line(&format!("Reply from {from}: bytes={} {} TTL={}", r.u16(12), time_text(rtt), r.u8(24))),
                    Addr::V6(..) => out.line(&format!("Reply from {from}: {}", time_text(rtt))),
                }
            } else {
                out.line(&format!("Reply from {from}: {}", status_text(status)));
            }
        }
        if nettools::ctrl_break() {
            statistics(&mut out, &shown, &stats);
            out.line("Control-Break");
        }
        if nettools::ctrl_c() {
            stopped = true;
            break;
        }
        if o.forever || n < o.count {
            // About a second between requests; Ctrl+C ends the wait.
            let until = began + 1000;
            while nettools::ticks() < until && !nettools::ctrl_c() {
                nettools::sleep(20);
            }
            if nettools::ctrl_c() {
                stopped = true;
                break;
            }
        }
    }
    // SAFETY: our handle.
    unsafe { ip::IcmpCloseHandle(h) };
    statistics(&mut out, &shown, &stats);
    if stopped {
        out.put("Control-C\r\n^C");
    }
    out.flush();
    nettools::exit(if stats.received > 0 { 0 } else { 1 })
}
