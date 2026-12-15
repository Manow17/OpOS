//! Name resolution against the harness peer's DNS server, for the network
//! step's `net_dns_peer` (which asks the peer for `dns-serve`, runs this
//! from the initrd and expects exit code 0; otherwise it is the number of
//! failed checks, each also printed). The peer answers as 192.0.2.1 and
//! 192.0.2.2 (`xtask/src/netpeer/dns.rs` lists its names):
//!
//! * DnsQuery_A with both servers named (pExtra): A, AAAA, a CNAME chain,
//!   NXDOMAIN, SERVFAIL from the first server and the answer from the
//!   second, a lost reply retried after Windows's 1 s, a truncated answer
//!   fetched over TCP, forged answers (another id, source port, question,
//!   source address) ignored, a cached answer with its TTL counted down;
//! * getaddrinfo and gethostbyname with the interface's servers (DHCP's):
//!   a name, an alias, a single label with the lease's DNS suffix;
//! * one `OPOS-METRIC net_dns` line: a query answered by the peer, cold
//!   and from the cache (µs);
//! * then `end.peer.test`, which ends the peer's script.

#![no_std]
#![no_main]

use core::sync::atomic::{AtomicUsize, Ordering};
use opos_dllmem as _;
use opos_dllrt as _;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> usize;
    fn WriteFile(h: usize, buf: *const u8, len: u32, written: *mut u32, overlapped: usize) -> i32;
    fn ExitProcess(code: u32) -> !;
    fn QueryPerformanceCounter(c: *mut i64) -> i32;
    fn QueryPerformanceFrequency(f: *mut i64) -> i32;
}

#[link(name = "dnsapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn DnsQuery_A(name: *const u8, qtype: u16, options: u32, extra: *const u32, results: *mut *mut u8, reserved: usize) -> i32;
    fn DnsRecordListFree(p: *mut u8, kind: u32);
}

#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WSAStartup(version: u16, data: *mut u8) -> i32;
    fn getaddrinfo(node: *const u8, service: *const u8, hints: *const i32, res: *mut *mut u8) -> i32;
    fn freeaddrinfo(p: *mut u8);
    fn gethostbyname(name: *const u8) -> *const u8;
}

static FAILURES: AtomicUsize = AtomicUsize::new(0);

fn out(s: &[u8]) {
    let mut n = 0u32;
    // SAFETY: a valid buffer; the standard output handle.
    unsafe { WriteFile(GetStdHandle(-11i32 as u32), s.as_ptr(), s.len() as u32, &mut n, 0) };
}

fn num(mut v: u64, b: &mut [u8; 24]) -> &[u8] {
    let mut k = b.len();
    loop {
        k -= 1;
        b[k] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            return &b[k..];
        }
    }
}

fn check(ok: bool, what: &[u8]) {
    if !ok {
        FAILURES.fetch_add(1, Ordering::Relaxed);
        out(b"FAILED: ");
        out(what);
        out(b"\r\n");
    }
}

fn check_status(got: i32, want: i32, what: &[u8]) {
    if got != want {
        let mut b = [0u8; 24];
        FAILURES.fetch_add(1, Ordering::Relaxed);
        out(b"FAILED: ");
        out(what);
        out(b": status ");
        out(num(got as u32 as u64, &mut b));
        out(b"\r\n");
    }
}

fn now_us() -> u64 {
    let (mut c, mut f) = (0i64, 0i64);
    // SAFETY: plain calls.
    unsafe {
        QueryPerformanceCounter(&mut c);
        QueryPerformanceFrequency(&mut f);
    }
    (c as u128 * 1_000_000 / f.max(1) as u128) as u64
}

/// One record of a list (x64 DNS_RECORD).
struct Rec {
    rtype: u16,
    ttl: u32,
    data: [u8; 16],
}

/// DnsQuery_A for `name` (NUL-terminated) of `qtype`: the status and the
/// records.
fn query(name: &[u8], qtype: u16, options: u32, servers: bool) -> (i32, [Option<Rec>; 40]) {
    const NONE: Option<Rec> = None;
    let mut recs = [NONE; 40];
    // IP4_ARRAY: two addresses, in network order.
    let arr: [u32; 3] = [2, u32::from_ne_bytes([192, 0, 2, 1]), u32::from_ne_bytes([192, 0, 2, 2])];
    let mut list: *mut u8 = core::ptr::null_mut();
    // SAFETY: our string, array and pointer.
    let st = unsafe { DnsQuery_A(name.as_ptr(), qtype, options, if servers { arr.as_ptr() } else { core::ptr::null() }, &mut list, 0) };
    let mut p = list;
    let mut k = 0;
    while !p.is_null() && k < recs.len() {
        // SAFETY: a DNS_RECORD dnsapi made.
        unsafe {
            let mut data = [0u8; 16];
            core::ptr::copy_nonoverlapping(p.add(32), data.as_mut_ptr(), 16);
            recs[k] = Some(Rec { rtype: (p.add(16) as *const u16).read_unaligned(), ttl: (p.add(24) as *const u32).read_unaligned(), data });
            p = (p as *const *mut u8).read_unaligned();
        }
        k += 1;
    }
    if !list.is_null() {
        // SAFETY: the list dnsapi gave.
        unsafe { DnsRecordListFree(list, 1) };
    }
    (st, recs)
}

fn count(recs: &[Option<Rec>]) -> usize {
    recs.iter().filter(|r| r.is_some()).count()
}

fn first_a(recs: &[Option<Rec>]) -> Option<[u8; 4]> {
    recs.iter().flatten().find(|r| r.rtype == 1).map(|r| [r.data[0], r.data[1], r.data[2], r.data[3]])
}

const BYPASS: u32 = 0x8;

fn with_servers() {
    let (st, r) = query(b"a.peer.test\0", 1, BYPASS, true);
    check_status(st, 0, b"a.peer.test");
    check(count(&r) == 1 && first_a(&r) == Some([198, 51, 100, 1]) && r[0].as_ref().is_some_and(|x| x.ttl == 60), b"a.peer.test: one A, 198.51.100.1, TTL 60");

    let (st, r) = query(b"six.peer.test\0", 28, BYPASS, true);
    check_status(st, 0, b"six.peer.test AAAA");
    check(r[0].as_ref().is_some_and(|x| x.rtype == 28 && x.data == [0x20, 1, 0xd, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]), b"six.peer.test: AAAA 2001:db8::1");
    let (st, _) = query(b"six.peer.test\0", 1, BYPASS, true);
    check_status(st, 9501, b"six.peer.test A: no records");

    let (st, r) = query(b"alias.peer.test\0", 1, BYPASS, true);
    check_status(st, 0, b"alias.peer.test");
    check(count(&r) == 2 && r[0].as_ref().is_some_and(|x| x.rtype == 5) && first_a(&r) == Some([198, 51, 100, 2]), b"alias.peer.test: the CNAME, then A 198.51.100.2");

    let (st, _) = query(b"missing.peer.test\0", 1, BYPASS, true);
    check_status(st, 9003, b"missing.peer.test: NXDOMAIN");

    let (st, r) = query(b"fail.peer.test\0", 1, BYPASS, true);
    check_status(st, 0, b"fail.peer.test (SERVFAIL, then the next server)");
    check(first_a(&r) == Some([198, 51, 100, 3]), b"fail.peer.test: the second server's answer");

    let t = now_us();
    let (st, r) = query(b"lossy.peer.test\0", 1, BYPASS, true);
    let took = now_us() - t;
    check_status(st, 0, b"lossy.peer.test (the first reply lost)");
    check(first_a(&r) == Some([198, 51, 100, 4]), b"lossy.peer.test: the retry's answer");
    check((800_000..3_000_000).contains(&took), b"lossy.peer.test: answered after the retry at 1 s");

    let (st, r) = query(b"big.peer.test\0", 1, BYPASS, true);
    check_status(st, 0, b"big.peer.test (truncated, then TCP)");
    check(count(&r) == 30 && first_a(&r) == Some([198, 51, 101, 0]), b"big.peer.test: 30 records over TCP");

    let (st, r) = query(b"spoof.peer.test\0", 1, BYPASS, true);
    check_status(st, 0, b"spoof.peer.test");
    check(count(&r) == 1 && first_a(&r) == Some([198, 51, 100, 5]), b"spoof.peer.test: only the real answer");

    // Cold, then from the cache (no query: the peer would see it).
    let t0 = now_us();
    let (st, r) = query(b"time.peer.test\0", 1, 0, true);
    let cold = now_us() - t0;
    check_status(st, 0, b"time.peer.test, cold");
    let t1 = now_us();
    let (st2, r2) = query(b"TIME.peer.test\0", 1, 0, true);
    let cached = now_us() - t1;
    check_status(st2, 0, b"time.peer.test, cached");
    check(first_a(&r) == Some([198, 51, 100, 6]) && first_a(&r2) == Some([198, 51, 100, 6]), b"time.peer.test: 198.51.100.6 both times");
    check(r2[0].as_ref().is_some_and(|x| x.ttl <= 300 && x.ttl >= 290), b"time.peer.test: the cached TTL counted down from 300");
    let mut b = [0u8; 24];
    out(b"OPOS-METRIC net_dns cold_us=");
    out(num(cold, &mut b));
    out(b" cached_us=");
    out(num(cached, &mut b));
    out(b"\r\n");
}

/// getaddrinfo's IPv4 addresses for `name`.
fn gai(name: &[u8]) -> (i32, [[u8; 4]; 4], usize, u16) {
    let mut list: *mut u8 = core::ptr::null_mut();
    // hints: AF_INET, SOCK_STREAM.
    let hints = [0i32, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    // SAFETY: our strings and pointers.
    let r = unsafe { getaddrinfo(name.as_ptr(), b"80\0".as_ptr(), hints.as_ptr(), &mut list) };
    let mut out = [[0u8; 4]; 4];
    let (mut n, mut port) = (0, 0);
    let mut p = list;
    while !p.is_null() && n < 4 {
        // SAFETY: an ADDRINFOA ws2_32 made; ai_addr at 32, ai_next at 40.
        unsafe {
            let sa = (p.add(32) as *const *const u8).read();
            port = u16::from_be_bytes([sa.add(2).read(), sa.add(3).read()]);
            core::ptr::copy_nonoverlapping(sa.add(4), out[n].as_mut_ptr(), 4);
            p = (p.add(40) as *const *mut u8).read();
        }
        n += 1;
    }
    if !list.is_null() {
        // SAFETY: the list getaddrinfo gave.
        unsafe { freeaddrinfo(list) };
    }
    (r, out, n, port)
}

fn system_servers() {
    let mut wsa = [0u8; 512];
    // SAFETY: a WSADATA-sized buffer.
    check(unsafe { WSAStartup(0x0202, wsa.as_mut_ptr()) } == 0, b"WSAStartup");
    let (r, a, n, port) = gai(b"a.peer.test\0");
    check(r == 0 && n == 1 && a[0] == [198, 51, 100, 1] && port == 80, b"getaddrinfo(a.peer.test, 80)");
    let (r, a, n, _) = gai(b"short\0");
    check(r == 0 && n == 1 && a[0] == [198, 51, 100, 7], b"getaddrinfo(short): the lease's suffix added");
    let (r, _, _, _) = gai(b"missing.peer.test\0");
    check(r == 11001, b"getaddrinfo(missing.peer.test): WSAHOST_NOT_FOUND");
    // SAFETY: our string; the hostent ws2_32 keeps for this thread.
    unsafe {
        let h = gethostbyname(b"alias.peer.test\0".as_ptr());
        check(!h.is_null(), b"gethostbyname(alias.peer.test)");
        if !h.is_null() {
            let name = (h as *const *const u8).read();
            let aliases = (h.add(8) as *const *const *const u8).read();
            let addrs = (h.add(24) as *const *const *const u8).read();
            let s = |p: *const u8| {
                let mut n = 0;
                while p.add(n).read() != 0 {
                    n += 1;
                }
                core::slice::from_raw_parts(p, n)
            };
            check(s(name) == b"target.peer.test", b"gethostbyname: the canonical name is the alias's target");
            check(!aliases.read().is_null() && s(aliases.read()) == b"alias.peer.test", b"gethostbyname: the alias");
            check(core::slice::from_raw_parts(addrs.read(), 4) == [198, 51, 100, 2], b"gethostbyname: 198.51.100.2");
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    with_servers();
    system_servers();
    let (st, _) = query(b"end.peer.test\0", 1, BYPASS, true);
    check_status(st, 0, b"end.peer.test");
    let failures = FAILURES.load(Ordering::Relaxed) as u32;
    out(if failures == 0 { b"w32dns: all checks passed\r\n" } else { b"w32dns: some checks FAILED\r\n" });
    // SAFETY: plain call.
    unsafe { ExitProcess(failures) }
}
