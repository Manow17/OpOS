//! Name resolution (Phase 6 piece 7), run by the harness's network step:
//! the peer serves DNS on 192.0.2.1 (the lease's server) and 192.0.2.2
//! (`xtask/src/netpeer/dns.rs`), and w32dns.exe asks both through
//! dnsapi.dll and ws2_32.dll as a Windows program would.
//!
//! * `net_dns_peer`: A, AAAA, a CNAME chain, NXDOMAIN, SERVFAIL and the
//!   next server, a lost reply retried, a truncated answer over TCP,
//!   forged answers ignored, the cache, getaddrinfo with the lease's
//!   server and suffix, gethostbyname's aliases. OPOS-METRIC `net_dns`
//!   (printed by w32dns.exe: a query answered by the peer, cold and cached).

use super::TestResult;
use super::net::{ask, verdict};
use alloc::format;

pub fn net_dns_peer() -> TestResult {
    super::netstack::peer_ready()?;
    ask("dns-serve");
    let status = super::run_user("w32dns.exe", 0, 120_000)?;
    let v = verdict(30_000)?;
    if status != 0 {
        return Err(format!("w32dns.exe: {} check(s) failed (status {:#x}); the peer says {v:?}", status, status as u32));
    }
    // The lost query is the one dropped; four forged answers to spoof.
    if !(v.starts_with("served ") && v.ends_with(", dropped 1, spoofed 4")) {
        return Err(format!("dns-serve: the peer says {v:?}"));
    }
    Ok(())
}
