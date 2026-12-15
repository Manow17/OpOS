//! Name resolution (Phase 6 piece 7): getaddrinfo, GetAddrInfoW,
//! GetAddrInfoExW and their frees, getnameinfo and GetNameInfoW,
//! gethostbyname, gethostbyaddr and gethostname. Names go to dnsapi
//! (DnsQuery_UTF8), which answers localhost, the computer's own name, the
//! hosts file and DNS; the stack's addresses come from the RESOLVER
//! control code. What Windows does was measured by `win/tests/c/dnsgai.c`
//! and noted where it decides something:
//!
//! * a NULL node is the loopback addresses (`::1`, `127.0.0.1`), or the
//!   wildcard ones with AI_PASSIVE; a NULL node and service is
//!   WSAHOST_NOT_FOUND; the empty node is the computer's addresses;
//! * a numeric node is strict dotted decimal or IPv6 text with a numeric
//!   `%scope`; with AI_NUMERICHOST inet_addr's forms are taken too
//!   (`127.1`), and anything else is WSAHOST_NOT_FOUND; numeric results
//!   carry AI_NUMERICHOST in ai_flags, AI_CANONNAME names them with the
//!   text given; an IPv4 address asked for as AF_INET6 is
//!   WSAHOST_NOT_FOUND unless AI_V4MAPPED maps it;
//! * a service is a number as strtol reads it in base 10 (the whole string;
//!   " 80", "-1" and "65536" are 80, 65535 and 0), or a name of the
//!   services table for the socket type's protocol (WSATYPE_NOT_FOUND if
//!   it has none; WSAHOST_NOT_FOUND with AI_NUMERICSERV);
//! * a family other than AF_UNSPEC, AF_INET and AF_INET6 is
//!   WSAEAFNOSUPPORT, a socket type above SOCK_SEQPACKET
//!   WSAESOCKTNOSUPPORT; the protocol is passed on as given;
//! * names: AAAA then A; results sorted by RFC 6724 (opos-dns's order,
//!   with the stack's addresses as sources), one per address, the hints'
//!   type and protocol in each, the canonical name in the first. For
//!   localhost and the computer's own name the canonical name is the
//!   computer's name;
//! * errors are WSA errors (EAI_* are the same numbers): NXDOMAIN and bad
//!   names WSAHOST_NOT_FOUND, no records WSANO_DATA, timeouts and server
//!   failures WSATRY_AGAIN.

extern crate alloc;

use super::{done, open, quick, set_error, started, wsa, Failure};
use alloc::string::String;
use alloc::vec::Vec;
use core::arch::asm;
use opos_dns::Addr;
use opos_dns::order::{self, Candidate};
use opos_winabi::afd as abi;
use opos_winabi::{peb as P, teb as T};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlAllocateHeap(heap: usize, flags: u32, size: usize) -> *mut u8;
    fn RtlFreeHeap(heap: usize, flags: u32, p: *mut u8) -> u8;
    fn NtSetEvent(h: usize, previous: *mut i32) -> i32;
}

#[link(name = "dnsapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn DnsQuery_UTF8(name: *const u8, qtype: u16, options: u32, extra: usize, results: *mut *mut u8, reserved: usize) -> i32;
    fn DnsFree(p: *mut u8, kind: u32);
}

const WSAHOST_NOT_FOUND: i32 = 11001;
const WSATRY_AGAIN: i32 = 11002;
const WSANO_RECOVERY: i32 = 11003;
const WSANO_DATA: i32 = 11004;
const WSATYPE_NOT_FOUND: i32 = 10109;
const ERROR_INSUFFICIENT_BUFFER: i32 = 122;

const AF_UNSPEC: i32 = 0;
const AF_INET: i32 = 2;
const AF_INET6: i32 = 23;
const SOCK_DGRAM: i32 = 2;
const SOCK_SEQPACKET: i32 = 5;
const IPPROTO_UDP: i32 = 17;

const AI_PASSIVE: i32 = 0x1;
const AI_CANONNAME: i32 = 0x2;
const AI_NUMERICHOST: i32 = 0x4;
const AI_NUMERICSERV: i32 = 0x8;
const AI_ADDRCONFIG: i32 = 0x400;
const AI_V4MAPPED: i32 = 0x800;

const NI_NOFQDN: i32 = 0x1;
const NI_NUMERICHOST: i32 = 0x2;
const NI_NAMEREQD: i32 = 0x4;
const NI_NUMERICSERV: i32 = 0x8;
const NI_DGRAM: i32 = 0x10;

const DNS_TYPE_A: u16 = 1;
const DNS_TYPE_CNAME: u16 = 5;
const DNS_TYPE_PTR: u16 = 12;
const DNS_TYPE_AAAA: u16 = 28;

// --------------------------------------------------------------- heap ----

fn process_heap() -> usize {
    let teb: *const u8;
    // SAFETY: GS points at the TEB in user mode; the PEB and its process
    // heap are fields there.
    unsafe {
        asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly, preserves_flags));
        let peb = (teb.add(T::PEB) as *const *const u8).read();
        (peb.add(P::PROCESS_HEAP) as *const usize).read()
    }
}

/// The heap the resolver's Rust code (and opos-dns) allocates from.
struct ProcessHeap;

// SAFETY: blocks come from the process heap, which is thread-safe; at most
// 16-byte alignment is asked for.
unsafe impl core::alloc::GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        // SAFETY: a plain heap call.
        unsafe { RtlAllocateHeap(process_heap(), 0, l.size()) }
    }
    unsafe fn dealloc(&self, p: *mut u8, _l: core::alloc::Layout) {
        // SAFETY: a block from `alloc`.
        unsafe { RtlFreeHeap(process_heap(), 0, p) };
    }
}

#[global_allocator]
static ALLOC: ProcessHeap = ProcessHeap;

/// A zeroed block the program frees through us.
fn block(size: usize) -> *mut u8 {
    // SAFETY: HEAP_ZERO_MEMORY.
    unsafe { RtlAllocateHeap(process_heap(), 8, size) }
}

fn free_block(p: *mut u8) {
    if !p.is_null() {
        // SAFETY: a block of ours.
        unsafe { RtlFreeHeap(process_heap(), 0, p) };
    }
}

// ---------------------------------------------------------- the stack ----

/// What the stack says about this machine.
struct Local {
    host: Vec<u8>,
    /// Usable addresses with prefixes, loopback ones marked.
    addrs: Vec<(Addr, u8, bool)>,
    /// Each address's interface index.
    ifaces: Vec<u32>,
}

fn local() -> Local {
    let mut l = Local { host: Vec::new(), addrs: Vec::new(), ifaces: Vec::new() };
    let Ok(s) = open(AF_INET, SOCK_DGRAM, IPPROTO_UDP) else { return l };
    let mut b = [0u8; core::mem::size_of::<abi::ResolverInfo>()];
    let r = quick(s, abi::RESOLVER, &[], &mut b);
    super::closesocket(s);
    if r.is_err() {
        return l;
    }
    let i = abi::ResolverInfo::from_bytes(&b);
    l.host = i.host[..(i.host_len as usize).min(64)].to_vec();
    for a in &i.address[..(i.addresses as usize).min(i.address.len())] {
        let addr = if a.family == AF_INET as u16 { Addr::V4([a.addr[0], a.addr[1], a.addr[2], a.addr[3]]) } else { Addr::V6(a.addr) };
        l.addrs.push((addr, a.prefix, a.flags & abi::ADDRESS_LOOPBACK != 0));
        l.ifaces.push(a.iface);
    }
    l
}

impl Local {
    fn has(&self, v4: bool) -> bool {
        self.addrs.iter().any(|(a, _, lo)| !lo && a.is_v4() == v4)
    }

    /// The source the stack would send from to `d` (RFC 6724's
    /// candidate): loopback to loopback, else an address of the family,
    /// on `d`'s subnet if there is one.
    fn source(&self, d: &Addr) -> Option<(Addr, u8)> {
        if d.is_loopback() {
            return Some(if d.is_v4() { (Addr::LOCALHOST4, 8) } else { (Addr::LOCALHOST6, 128) });
        }
        let mut best: Option<(Addr, u8)> = None;
        for (a, p, lo) in &self.addrs {
            if *lo || a.is_v4() != d.is_v4() {
                continue;
            }
            if order::common_prefix(&a.to_v6(), &d.to_v6()) >= p.saturating_add(if a.is_v4() { 96 } else { 0 }) {
                return Some((*a, *p));
            }
            best.get_or_insert((*a, *p));
        }
        best
    }

    /// The scope id Windows gives a result: an address of ours that is
    /// link-local carries its interface's index.
    fn scope(&self, a: &Addr) -> u32 {
        match a {
            Addr::V6(b) if b[0] == 0xFE && b[1] & 0xC0 == 0x80 => self.addrs.iter().position(|(x, _, _)| x == a).map_or(0, |k| self.ifaces[k]),
            _ => 0,
        }
    }

    fn is_own(&self, a: &Addr) -> bool {
        a.is_loopback() || self.addrs.iter().any(|(x, _, _)| x == a)
    }
}

/// The order RFC 6724 puts the IPv6 addresses `addrs` in (an IPv4-mapped
/// one as its IPv4 address), as indices into `addrs`: SIO_ADDRESS_LIST_SORT.
pub(crate) fn rfc6724_order(addrs: &[[u8; 16]]) -> Vec<usize> {
    let me = local();
    let dests: Vec<Addr> = addrs.iter().map(|a| Addr::V6(*a)).map(|a| a.mapped_v4().map_or(a, Addr::V4)).collect();
    let mut cands: Vec<Candidate> = dests.iter().map(|a| Candidate { dest: *a, source: me.source(a) }).collect();
    order::sort(&mut cands);
    let mut used = alloc::vec![false; dests.len()];
    cands
        .iter()
        .map(|c| {
            let k = (0..dests.len()).find(|&k| !used[k] && dests[k] == c.dest).unwrap_or(0);
            used[k] = true;
            k
        })
        .collect()
}

// ---------------------------------------------------------------- DNS ----

/// What dnsapi found: addresses, the canonical name, aliases, whether the
/// answer is one Windows makes itself (localhost, the computer's name).
struct Found {
    addrs: Vec<Addr>,
    canon: Option<Vec<u8>>,
    aliases: Vec<Vec<u8>>,
    local: bool,
}

/// # Safety
/// `p` is a NUL-terminated string or null.
unsafe fn cstr<'a>(p: *const u8) -> Option<&'a [u8]> {
    if p.is_null() {
        return None;
    }
    let mut n = 0;
    // SAFETY: NUL-terminated.
    while unsafe { p.add(n).read() } != 0 {
        n += 1;
    }
    // SAFETY: as above.
    Some(unsafe { core::slice::from_raw_parts(p, n) })
}

/// DnsQuery_UTF8 for `qtype`: the error is dnsapi's status.
fn dns(name: &[u8], qtype: u16) -> Result<Found, i32> {
    let mut z = name.to_vec();
    z.push(0);
    let mut list: *mut u8 = core::ptr::null_mut();
    // SAFETY: our string and pointer.
    let st = unsafe { DnsQuery_UTF8(z.as_ptr(), qtype, 0, 0, &mut list, 0) };
    if st != 0 {
        return Err(st);
    }
    let mut f = Found { addrs: Vec::new(), canon: None, aliases: Vec::new(), local: false };
    let mut p = list;
    while !p.is_null() {
        // SAFETY: a DNS_RECORD dnsapi made (x64 layout).
        unsafe {
            let rtype = (p.add(16) as *const u16).read_unaligned();
            let flags = (p.add(20) as *const u32).read_unaligned();
            let owner = cstr((p.add(8) as *const *const u8).read_unaligned()).unwrap_or(&[]).to_vec();
            match rtype {
                DNS_TYPE_A | DNS_TYPE_AAAA if rtype == qtype => {
                    let a = if rtype == DNS_TYPE_A { Addr::V4((p.add(32) as *const [u8; 4]).read_unaligned()) } else { Addr::V6((p.add(32) as *const [u8; 16]).read_unaligned()) };
                    if !f.addrs.contains(&a) {
                        f.addrs.push(a);
                    }
                    if f.canon.is_none() {
                        f.canon = Some(owner);
                    }
                    f.local |= flags & 3 == 0;
                }
                DNS_TYPE_CNAME => f.aliases.push(owner),
                _ => {}
            }
            p = (p as *const *mut u8).read_unaligned();
        }
    }
    // SAFETY: the list dnsapi gave.
    unsafe { DnsFree(list, 1) };
    if f.addrs.is_empty() {
        return Err(9501);
    }
    Ok(f)
}

/// The Winsock error for dnsapi's status.
fn wsa_of_dns(st: i32) -> i32 {
    match st {
        9003 | 123 | 87 | 9852 => WSAHOST_NOT_FOUND,
        9501 => WSANO_DATA,
        9001 | 9004 | 9005 => WSANO_RECOVERY,
        _ => WSATRY_AGAIN,
    }
}

/// The name a PTR query finds for `a`, if any.
fn reverse(a: &Addr) -> Option<Vec<u8>> {
    let mut z = a.reverse_name().to_bytes();
    z.push(0);
    let mut list: *mut u8 = core::ptr::null_mut();
    // SAFETY: our string and pointer.
    if unsafe { DnsQuery_UTF8(z.as_ptr(), DNS_TYPE_PTR, 0, 0, &mut list, 0) } != 0 {
        return None;
    }
    let mut out = None;
    let mut p = list;
    while !p.is_null() && out.is_none() {
        // SAFETY: a DNS_RECORD dnsapi made.
        unsafe {
            if (p.add(16) as *const u16).read_unaligned() == DNS_TYPE_PTR {
                out = cstr((p.add(32) as *const *const u8).read_unaligned()).map(<[u8]>::to_vec);
            }
            p = (p as *const *mut u8).read_unaligned();
        }
    }
    // SAFETY: the list dnsapi gave.
    unsafe { DnsFree(list, 1) };
    out
}

// ----------------------------------------------------------- services ----

/// The services table: name, port, TCP, UDP (the entries of Windows's
/// `drivers\etc\services` that programs ask for; the numbers are IANA's).
const SERVICES: &[(&str, u16, bool, bool)] = &[
    ("echo", 7, true, true),
    ("discard", 9, true, true),
    ("daytime", 13, true, true),
    ("ftp-data", 20, true, false),
    ("ftp", 21, true, false),
    ("ssh", 22, true, false),
    ("telnet", 23, true, false),
    ("smtp", 25, true, false),
    ("time", 37, true, true),
    ("nameserver", 42, true, true),
    ("domain", 53, true, true),
    ("bootps", 67, false, true),
    ("bootpc", 68, false, true),
    ("tftp", 69, false, true),
    ("finger", 79, true, false),
    ("http", 80, true, false),
    ("kerberos", 88, true, true),
    ("pop3", 110, true, false),
    ("nntp", 119, true, false),
    ("ntp", 123, false, true),
    ("imap", 143, true, false),
    ("snmp", 161, false, true),
    ("irc", 194, true, false),
    ("ldap", 389, true, false),
    ("https", 443, true, true),
    ("microsoft-ds", 445, true, true),
    ("ms-sql-s", 1433, true, true),
];

/// Aliases of the table's names (Windows's file lists them).
const SERVICE_ALIASES: &[(&str, &str)] = &[("www", "http"), ("www-http", "http"), ("mail", "smtp"), ("sink", "discard"), ("null", "discard"), ("timserver", "time"), ("name", "nameserver"), ("dhcps", "bootps"), ("dhcpc", "bootpc"), ("krb5", "kerberos"), ("kerberos-sec", "kerberos"), ("usenet", "nntp"), ("imap4", "imap"), ("MCom", "https")];

fn service_port(name: &[u8], udp: bool) -> Option<u16> {
    let name = SERVICE_ALIASES.iter().find(|(a, _)| a.as_bytes().eq_ignore_ascii_case(name)).map_or(name, |(_, n)| n.as_bytes());
    SERVICES.iter().find(|(n, _, t, u)| n.as_bytes().eq_ignore_ascii_case(name) && if udp { *u } else { *t }).map(|s| s.1)
}

fn service_name(port: u16, udp: bool) -> Option<&'static str> {
    SERVICES.iter().find(|(_, p, t, u)| *p == port && if udp { *u } else { *t }).map(|s| s.0)
}

/// strtol in base 10 over the whole string (leading white space and a
/// sign allowed); None if anything is left.
fn strtol(s: &[u8]) -> Option<i64> {
    let mut k = 0;
    while k < s.len() && matches!(s[k], b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C) {
        k += 1;
    }
    let neg = match s.get(k) {
        Some(b'-') => {
            k += 1;
            true
        }
        Some(b'+') => {
            k += 1;
            false
        }
        _ => false,
    };
    let mut v: i64 = 0;
    while k < s.len() && s[k].is_ascii_digit() {
        v = (v * 10 + i64::from(s[k] - b'0')).min(i64::from(i32::MAX) + 1);
        k += 1;
    }
    if k != s.len() {
        return None;
    }
    let v = if neg { -v } else { v };
    Some(v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)))
}

// -------------------------------------------------------- getaddrinfo ----

#[derive(Clone, Copy, Default)]
struct Hints {
    flags: i32,
    family: i32,
    socktype: i32,
    protocol: i32,
}

struct Entry {
    addr: Addr,
    scope: u32,
    flags: i32,
}

struct Results {
    entries: Vec<Entry>,
    port: u16,
    canon: Option<Vec<u8>>,
    hints: Hints,
}

/// A numeric node: the address and its scope.
fn numeric(node: &[u8], loose: bool) -> Option<(Addr, u32)> {
    let mut z = node.to_vec();
    z.push(0);
    let mut b4 = [0u8; 4];
    // SAFETY: our string and buffer.
    if unsafe { super::conv::inet_pton(AF_INET, z.as_ptr(), b4.as_mut_ptr()) } == 1 {
        return Some((Addr::V4(b4), 0));
    }
    let (text, scope) = match node.iter().position(|&c| c == b'%') {
        Some(k) => {
            let s = core::str::from_utf8(&node[k + 1..]).ok()?;
            if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            (&node[..k], s.parse::<u32>().ok()?)
        }
        None => (node, 0),
    };
    let mut z = text.to_vec();
    z.push(0);
    let mut b6 = [0u8; 16];
    // SAFETY: our string and buffer.
    if unsafe { super::conv::inet_pton(AF_INET6, z.as_ptr(), b6.as_mut_ptr()) } == 1 {
        return Some((Addr::V6(b6), scope));
    }
    if loose && scope == 0 && !node.is_empty() {
        let v = super::conv::parse_bsd(node);
        if v != 0xFFFF_FFFF || node == b"255.255.255.255" {
            return Some((Addr::V4(v.to_ne_bytes()), 0));
        }
    }
    None
}

fn resolve(node: Option<&[u8]>, service: Option<&[u8]>, hints: Hints, wide: bool) -> Result<Results, i32> {
    started()?;
    if node.is_none() && service.is_none() {
        return Err(WSAHOST_NOT_FOUND);
    }
    // Measured: a canonical name for no node is WSAEINVAL.
    if node.is_none() && hints.flags & AI_CANONNAME != 0 {
        return Err(wsa::WSAEINVAL);
    }
    if !matches!(hints.family, AF_UNSPEC | AF_INET | AF_INET6) {
        return Err(wsa::WSAEAFNOSUPPORT);
    }
    if !(0..=SOCK_SEQPACKET).contains(&hints.socktype) {
        return Err(wsa::WSAESOCKTNOSUPPORT);
    }
    let port = match service {
        None => 0,
        Some(s) => match strtol(s) {
            Some(v) => v as u16,
            None if hints.flags & AI_NUMERICSERV != 0 => return Err(WSAHOST_NOT_FOUND),
            None => service_port(s, hints.socktype == SOCK_DGRAM).ok_or(WSATYPE_NOT_FOUND)?,
        },
    };
    let want4 = hints.family != AF_INET6;
    let want6 = hints.family != AF_INET;
    let mut r = Results { entries: Vec::new(), port, canon: None, hints };
    let Some(node) = node else {
        let passive = hints.flags & AI_PASSIVE != 0;
        if want6 {
            r.entries.push(Entry { addr: if passive { Addr::V6([0; 16]) } else { Addr::LOCALHOST6 }, scope: 0, flags: 0 });
        }
        if want4 {
            r.entries.push(Entry { addr: if passive { Addr::V4([0; 4]) } else { Addr::LOCALHOST4 }, scope: 0, flags: 0 });
        }
        return Ok(r);
    };
    if let Some((a, scope)) = numeric(node, hints.flags & AI_NUMERICHOST != 0) {
        let entry = match (a, hints.family) {
            (Addr::V4(_), AF_INET6) if hints.flags & AI_V4MAPPED != 0 => Entry { addr: Addr::V6(a.to_v6()), scope: 0, flags: 0 },
            (Addr::V4(_), AF_INET6) | (Addr::V6(_), AF_INET) => return Err(WSAHOST_NOT_FOUND),
            _ => Entry { addr: a, scope, flags: AI_NUMERICHOST },
        };
        r.entries.push(entry);
        if hints.flags & AI_CANONNAME != 0 {
            r.canon = Some(node.to_vec());
            if wide && port != 0 {
                // Measured: GetAddrInfoW names a numeric node the way
                // WSAAddressToString writes it, with the port.
                let text = numeric_text(&a, scope);
                let mut c = Vec::new();
                if !a.is_v4() {
                    c.push(b'[');
                }
                c.extend_from_slice(&text);
                if !a.is_v4() {
                    c.push(b']');
                }
                c.push(b':');
                c.extend_from_slice(&decimal(u32::from(port)));
                r.canon = Some(c);
            }
        }
        return Ok(r);
    }
    if hints.flags & AI_NUMERICHOST != 0 {
        return Err(WSAHOST_NOT_FOUND);
    }
    let me = local();
    let config_ok = |v4: bool| hints.flags & AI_ADDRCONFIG == 0 || me.has(v4);
    let mut found: Vec<Addr> = Vec::new();
    let mut canon: Option<Vec<u8>> = None;
    let mut is_local = false;
    let mut first_err = None;
    for (v4, qtype) in [(false, DNS_TYPE_AAAA), (true, DNS_TYPE_A)] {
        if !(if v4 { want4 } else { want6 }) {
            continue;
        }
        match dns(node, qtype) {
            // Addresses Windows makes itself (localhost, the computer's
            // own name) are not subject to AI_ADDRCONFIG.
            Ok(f) if f.local || config_ok(v4) => {
                is_local |= f.local;
                if canon.is_none() {
                    canon = f.canon;
                }
                found.extend(f.addrs);
            }
            Ok(_) => {}
            Err(e) => {
                first_err.get_or_insert(e);
            }
        }
    }
    if found.is_empty() && hints.family == AF_INET6 && hints.flags & AI_V4MAPPED != 0 {
        if let Ok(f) = dns(node, DNS_TYPE_A) {
            canon = f.canon;
            is_local = f.local;
            found.extend(f.addrs.iter().map(|a| Addr::V6(a.to_v6())));
        }
    }
    if found.is_empty() {
        return Err(first_err.map_or(WSANO_DATA, wsa_of_dns));
    }
    let mut cands: Vec<Candidate> = found.iter().map(|a| Candidate { dest: *a, source: me.source(a) }).collect();
    order::sort(&mut cands);
    r.entries = cands.into_iter().map(|c| Entry { addr: c.dest, scope: me.scope(&c.dest), flags: 0 }).collect();
    if hints.flags & AI_CANONNAME != 0 {
        r.canon = if is_local { Some(me.host.clone()) } else { canon };
    }
    Ok(r)
}

/// ADDRINFOA / ADDRINFOW (48 bytes on x64) or ADDRINFOEXW (72).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    A,
    W,
    ExW,
}

impl Layout {
    fn size(self) -> usize {
        if self == Layout::ExW { 72 } else { 48 }
    }
    fn next(self) -> usize {
        if self == Layout::ExW { 64 } else { 40 }
    }
}

/// The list for the program: each entry one block with its address and
/// (the first) its canonical name.
fn build(r: &Results, layout: Layout) -> *mut u8 {
    let mut head: *mut u8 = core::ptr::null_mut();
    let mut tail: *mut u8 = core::ptr::null_mut();
    for (k, e) in r.entries.iter().enumerate() {
        let canon: Option<Vec<u8>> = if k == 0 {
            r.canon.as_ref().map(|c| match layout {
                Layout::A => c.iter().copied().chain([0]).collect(),
                _ => String::from_utf8_lossy(c).encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect(),
            })
        } else {
            None
        };
        let (family, alen) = if e.addr.is_v4() { (AF_INET, 16usize) } else { (AF_INET6, 28usize) };
        let base = layout.size();
        let total = base + 32 + canon.as_ref().map_or(0, Vec::len);
        let p = block(total);
        if p.is_null() {
            free_list(head, layout);
            return core::ptr::null_mut();
        }
        // SAFETY: a zeroed block of `total` bytes, every write inside it.
        unsafe {
            let h = &r.hints;
            (p as *mut i32).write(e.flags);
            (p.add(4) as *mut i32).write(family);
            (p.add(8) as *mut i32).write(h.socktype);
            (p.add(12) as *mut i32).write(h.protocol);
            (p.add(16) as *mut usize).write(alen);
            let sa = p.add(base);
            (sa as *mut u16).write(family as u16);
            (sa.add(2) as *mut [u8; 2]).write(r.port.to_be_bytes());
            match e.addr {
                Addr::V4(a) => (sa.add(4) as *mut [u8; 4]).write(a),
                Addr::V6(a) => {
                    (sa.add(8) as *mut [u8; 16]).write(a);
                    (sa.add(24) as *mut u32).write_unaligned(e.scope);
                }
            }
            (p.add(32) as *mut usize).write(sa as usize);
            if let Some(c) = &canon {
                let at = p.add(base + 32);
                core::ptr::copy_nonoverlapping(c.as_ptr(), at, c.len());
                (p.add(24) as *mut usize).write(at as usize);
            }
            if tail.is_null() {
                head = p;
            } else {
                (tail.add(layout.next()) as *mut usize).write(p as usize);
            }
        }
        tail = p;
    }
    head
}

fn free_list(mut p: *mut u8, layout: Layout) {
    while !p.is_null() {
        // SAFETY: a block of ours (the program gives back what it got).
        let next = unsafe { (p.add(layout.next()) as *const *mut u8).read() };
        free_block(p);
        p = next;
    }
}

/// # Safety
/// `hints` is null or an ADDRINFO (the first four ints are read).
unsafe fn hints_of(hints: *const i32) -> Hints {
    if hints.is_null() {
        return Hints::default();
    }
    // SAFETY: the caller's structure.
    unsafe { Hints { flags: hints.read(), family: hints.add(1).read(), socktype: hints.add(2).read(), protocol: hints.add(3).read() } }
}

fn wide_to_utf8(p: *const u16) -> Option<Vec<u8>> {
    if p.is_null() {
        return None;
    }
    let mut n = 0;
    // SAFETY: NUL-terminated (the caller's string).
    while unsafe { p.add(n).read() } != 0 {
        n += 1;
    }
    // SAFETY: as above.
    Some(String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(p, n) }).into_bytes())
}

/// getaddrinfo's ending: the result (0) or the error, also set as the
/// thread's last error (as Windows does).
fn finish(r: Result<Results, i32>, layout: Layout, out: *mut *mut u8) -> i32 {
    if out.is_null() {
        set_error(wsa::WSAEINVAL);
        return wsa::WSAEINVAL;
    }
    // SAFETY: the caller's pointer.
    unsafe { out.write(core::ptr::null_mut()) };
    match r {
        Ok(r) => {
            let list = build(&r, layout);
            if list.is_null() {
                set_error(wsa::WSAENOBUFS);
                return wsa::WSAENOBUFS;
            }
            // SAFETY: as above.
            unsafe { out.write(list) };
            set_error(0);
            0
        }
        Err(e) => {
            set_error(e);
            e
        }
    }
}

/// # Safety
/// The strings are null or NUL-terminated; `hints` null or an ADDRINFOA;
/// `res` writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn getaddrinfo(node: *const u8, service: *const u8, hints: *const i32, res: *mut *mut u8) -> i32 {
    // SAFETY: the caller's arguments.
    let r = unsafe { resolve(cstr(node), cstr(service), hints_of(hints), false) };
    finish(r, Layout::A, res)
}

/// # Safety
/// As for [`getaddrinfo`], the strings UTF-16.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAddrInfoW(node: *const u16, service: *const u16, hints: *const i32, res: *mut *mut u8) -> i32 {
    let (n, s) = (wide_to_utf8(node), wide_to_utf8(service));
    // SAFETY: the caller's hints.
    let r = resolve(n.as_deref(), s.as_deref(), unsafe { hints_of(hints) }, true);
    finish(r, Layout::W, res)
}

/// GetAddrInfoExW: the default name space only (NS_ALL 0, NS_DNS 12);
/// the timeout is not used (dnsapi's schedule applies). With an
/// OVERLAPPED the call is made at once and its completion reported as
/// Windows reports a finished asynchronous call: the status in
/// `Internal`, the event set, the routine called; WSA_IO_PENDING returned.
///
/// # Safety
/// As for [`GetAddrInfoW`]; `overlapped` null or an OVERLAPPED.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAddrInfoExW(
    name: *const u16,
    service: *const u16,
    namespace: u32,
    _provider: usize,
    hints: *const i32,
    res: *mut *mut u8,
    _timeout: usize,
    overlapped: *mut usize,
    routine: Option<unsafe extern "system" fn(u32, u32, *mut usize)>,
    handle: *mut usize,
) -> i32 {
    const NS_ALL: u32 = 0;
    const NS_DNS: u32 = 12;
    if !handle.is_null() {
        // SAFETY: the caller's pointer.
        unsafe { handle.write(0) };
    }
    let r = if namespace != NS_ALL && namespace != NS_DNS {
        Err(wsa::WSAEINVAL)
    } else {
        let (n, s) = (wide_to_utf8(name), wide_to_utf8(service));
        // SAFETY: the caller's hints.
        resolve(n.as_deref(), s.as_deref(), unsafe { hints_of(hints) }, true)
    };
    let e = finish(r, Layout::ExW, res);
    if overlapped.is_null() {
        return e;
    }
    // SAFETY: the caller's OVERLAPPED: Internal, InternalHigh, offsets,
    // hEvent.
    unsafe {
        overlapped.write(e as u32 as usize);
        overlapped.add(1).write(0);
        let ev = overlapped.add(3).read();
        if ev != 0 {
            NtSetEvent(ev, core::ptr::null_mut());
        }
        if let Some(f) = routine {
            f(e as u32, 0, overlapped);
        }
    }
    set_error(wsa::WSA_IO_PENDING);
    wsa::WSA_IO_PENDING
}

/// # Safety
/// `p` is null or a list getaddrinfo returned.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn freeaddrinfo(p: *mut u8) {
    free_list(p, Layout::A);
}

/// # Safety
/// `p` is null or a list GetAddrInfoW returned.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeAddrInfoW(p: *mut u8) {
    free_list(p, Layout::W);
}

/// # Safety
/// `p` is null or a list GetAddrInfoExW returned.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeAddrInfoExW(p: *mut u8) {
    free_list(p, Layout::ExW);
}

// -------------------------------------------------------- getnameinfo ----

/// The address and port of a SOCKADDR (the scope of an IPv6 one).
///
/// # Safety
/// `sa` is null or readable for `len` bytes.
unsafe fn sockaddr(sa: *const u8, len: i32) -> Result<(Addr, u16, u32), i32> {
    if sa.is_null() {
        return Err(wsa::WSAEFAULT);
    }
    // SAFETY: at least the family, then as much as `len` says.
    unsafe {
        if len < 2 {
            return Err(wsa::WSAEFAULT);
        }
        let family = i32::from((sa as *const u16).read_unaligned());
        let port = u16::from_be_bytes([sa.add(2).read(), sa.add(3).read()]);
        match family {
            AF_INET if len >= 16 => Ok((Addr::V4((sa.add(4) as *const [u8; 4]).read()), port, 0)),
            AF_INET6 if len >= 28 => Ok((Addr::V6((sa.add(8) as *const [u8; 16]).read()), port, (sa.add(24) as *const u32).read_unaligned())),
            AF_INET | AF_INET6 => Err(wsa::WSAEFAULT),
            _ => Err(wsa::WSAEAFNOSUPPORT),
        }
    }
}

/// The address as getnameinfo writes it (`%scope` after an IPv6 one that
/// has a scope).
fn numeric_text(a: &Addr, scope: u32) -> Vec<u8> {
    let mut out = [0u8; 64];
    let (family, bytes): (i32, [u8; 16]) = match a {
        Addr::V4(v) => (AF_INET, [v[0], v[1], v[2], v[3], 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
        Addr::V6(v) => (AF_INET6, *v),
    };
    // SAFETY: our buffers.
    let p = unsafe { super::conv::inet_ntop(family, bytes.as_ptr(), out.as_mut_ptr(), out.len()) };
    let mut v = if p.is_null() { Vec::new() } else { out[..out.iter().position(|&c| c == 0).unwrap_or(0)].to_vec() };
    if !a.is_v4() && scope != 0 {
        v.push(b'%');
        v.extend_from_slice(&decimal(scope));
    }
    v
}

/// `v` in decimal (without the formatting machinery, which would bring
/// the unwinding tables of the prebuilt `alloc` with it).
fn decimal(mut v: u32) -> Vec<u8> {
    let mut d = Vec::new();
    while v > 0 || d.is_empty() {
        d.push(b'0' + (v % 10) as u8);
        v /= 10;
    }
    d.reverse();
    d
}

/// getnameinfo on UTF-8: the host and service texts.
fn name_info(sa: *const u8, len: i32, want_host: bool, want_serv: bool, flags: i32) -> Result<(Vec<u8>, Vec<u8>), i32> {
    started()?;
    // SAFETY: the caller's address of `len` bytes.
    let (addr, port, scope) = unsafe { sockaddr(sa, len) }?;
    let mut host = Vec::new();
    if want_host {
        host = if flags & NI_NUMERICHOST != 0 {
            numeric_text(&addr, scope)
        } else {
            let me = local();
            let name = if me.is_own(&addr) && !me.host.is_empty() { Some(me.host.clone()) } else { reverse(&addr) };
            match name {
                Some(n) if flags & NI_NOFQDN != 0 && !me.is_own(&addr) => n.split(|&c| c == b'.').next().unwrap_or(&[]).to_vec(),
                Some(n) => n,
                None if flags & NI_NAMEREQD != 0 => return Err(WSAHOST_NOT_FOUND),
                None => numeric_text(&addr, scope),
            }
        };
    }
    let mut serv = Vec::new();
    if want_serv {
        let named = if flags & NI_NUMERICSERV != 0 { None } else { service_name(port, flags & NI_DGRAM != 0) };
        serv = match named {
            Some(n) => n.as_bytes().to_vec(),
            None => decimal(u32::from(port)),
        };
    }
    Ok((host, serv))
}

/// # Safety
/// `sa` readable for `len` bytes; `host` and `serv` null or writable for
/// their lengths.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn getnameinfo(sa: *const u8, len: i32, host: *mut u8, host_len: u32, serv: *mut u8, serv_len: u32, flags: i32) -> i32 {
    let want_host = !host.is_null() && host_len > 0;
    let want_serv = !serv.is_null() && serv_len > 0;
    let r = name_info(sa, len, want_host, want_serv, flags).and_then(|(h, s)| {
        // Measured: a buffer too small for the text and its NUL is
        // ERROR_INSUFFICIENT_BUFFER.
        if (want_host && h.len() >= host_len as usize) || (want_serv && s.len() >= serv_len as usize) {
            return Err(ERROR_INSUFFICIENT_BUFFER);
        }
        // SAFETY: the caller's buffers, long enough (checked above).
        unsafe {
            if want_host {
                core::ptr::copy_nonoverlapping(h.as_ptr(), host, h.len());
                host.add(h.len()).write(0);
            }
            if want_serv {
                core::ptr::copy_nonoverlapping(s.as_ptr(), serv, s.len());
                serv.add(s.len()).write(0);
            }
        }
        Ok(())
    });
    match r {
        Ok(()) => 0,
        Err(e) => {
            set_error(e);
            e
        }
    }
}

/// # Safety
/// As for [`getnameinfo`], the buffers UTF-16 (lengths in characters).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNameInfoW(sa: *const u8, len: i32, host: *mut u16, host_len: u32, serv: *mut u16, serv_len: u32, flags: i32) -> i32 {
    let want_host = !host.is_null() && host_len > 0;
    let want_serv = !serv.is_null() && serv_len > 0;
    let r = name_info(sa, len, want_host, want_serv, flags).and_then(|(h, s)| {
        let h: Vec<u16> = String::from_utf8_lossy(&h).encode_utf16().collect();
        let s: Vec<u16> = String::from_utf8_lossy(&s).encode_utf16().collect();
        if (want_host && h.len() >= host_len as usize) || (want_serv && s.len() >= serv_len as usize) {
            return Err(ERROR_INSUFFICIENT_BUFFER);
        }
        // SAFETY: the caller's buffers, long enough (checked above).
        unsafe {
            if want_host {
                core::ptr::copy_nonoverlapping(h.as_ptr(), host, h.len());
                host.add(h.len()).write(0);
            }
            if want_serv {
                core::ptr::copy_nonoverlapping(s.as_ptr(), serv, s.len());
                serv.add(s.len()).write(0);
            }
        }
        Ok(())
    });
    match r {
        Ok(()) => 0,
        Err(e) => {
            set_error(e);
            e
        }
    }
}

// ------------------------------------------------------ gethostbyname ----

/// The hostent each thread was last given (Windows keeps one per thread;
/// it lasts until the thread's next call).
static HOSTENTS: [core::sync::atomic::AtomicUsize; 128] = [const { core::sync::atomic::AtomicUsize::new(0) }; 128];
static HOSTENT_OWNER: [core::sync::atomic::AtomicUsize; 128] = [const { core::sync::atomic::AtomicUsize::new(0) }; 128];

fn thread_id() -> usize {
    let teb: *const u8;
    // SAFETY: GS points at the TEB; ClientId's thread is a field there.
    unsafe {
        asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly, preserves_flags));
        (teb.add(T::CLIENT_ID_THREAD) as *const usize).read()
    }
}

/// Keeps `p` as this thread's hostent, freeing the one before.
fn keep_hostent(p: *mut u8) {
    use core::sync::atomic::Ordering::*;
    let me = thread_id();
    let slot = (0..HOSTENTS.len()).find(|&k| HOSTENT_OWNER[k].load(Acquire) == me).or_else(|| (0..HOSTENTS.len()).find(|&k| HOSTENT_OWNER[k].compare_exchange(0, me, AcqRel, Acquire).is_ok()));
    let k = slot.unwrap_or(me % HOSTENTS.len());
    HOSTENT_OWNER[k].store(me, Release);
    free_block(HOSTENTS[k].swap(p as usize, AcqRel) as *mut u8);
}

/// A HOSTENT (x64: name, aliases, type and length, address list) in one
/// block; the addresses are all of `family`.
fn hostent(name: &[u8], aliases: &[Vec<u8>], family: i32, addrs: &[Addr]) -> *mut u8 {
    let alen = if family == AF_INET { 4 } else { 16 };
    let ptrs = (aliases.len() + 1) + (addrs.len() + 1);
    let strings: usize = name.len() + 1 + aliases.iter().map(|a| a.len() + 1).sum::<usize>();
    let total = 32 + ptrs * 8 + addrs.len() * alen + strings + 8;
    let p = block(total);
    if p.is_null() {
        return p;
    }
    // SAFETY: a zeroed block of `total` bytes, every write inside it.
    unsafe {
        let alias_list = p.add(32) as *mut usize;
        let addr_list = alias_list.add(aliases.len() + 1);
        let mut at = p.add(32 + ptrs * 8);
        for (k, a) in addrs.iter().enumerate() {
            match a {
                Addr::V4(v) => core::ptr::copy_nonoverlapping(v.as_ptr(), at, 4),
                Addr::V6(v) => core::ptr::copy_nonoverlapping(v.as_ptr(), at, 16),
            }
            addr_list.add(k).write(at as usize);
            at = at.add(alen);
        }
        core::ptr::copy_nonoverlapping(name.as_ptr(), at, name.len());
        (p as *mut usize).write(at as usize);
        at = at.add(name.len() + 1);
        for (k, a) in aliases.iter().enumerate() {
            core::ptr::copy_nonoverlapping(a.as_ptr(), at, a.len());
            alias_list.add(k).write(at as usize);
            at = at.add(a.len() + 1);
        }
        (p.add(8) as *mut usize).write(alias_list as usize);
        (p.add(16) as *mut i16).write(family as i16);
        (p.add(18) as *mut i16).write(alen as i16);
        (p.add(24) as *mut usize).write(addr_list as usize);
    }
    p
}

fn host_by_name(name: Option<&[u8]>) -> Result<*mut u8, i32> {
    started()?;
    let me = local();
    let name = name.unwrap_or(&[]);
    let (title, aliases, addrs): (Vec<u8>, Vec<Vec<u8>>, Vec<Addr>) = if name.is_empty() {
        let mut a: Vec<Addr> = me.addrs.iter().filter(|(x, _, lo)| !lo && x.is_v4()).map(|x| x.0).collect();
        if a.is_empty() {
            a.push(Addr::LOCALHOST4);
        }
        (me.host.clone(), Vec::new(), a)
    } else if let Some((a @ Addr::V4(_), _)) = numeric(name, false) {
        (name.to_vec(), Vec::new(), alloc::vec![a])
    } else {
        let f = dns(name, DNS_TYPE_A).map_err(wsa_of_dns)?;
        let title = if f.local { me.host.clone() } else { f.canon.unwrap_or_else(|| name.to_vec()) };
        (title, f.aliases, f.addrs)
    };
    let p = hostent(&title, &aliases, AF_INET, &addrs);
    if p.is_null() {
        return Err(wsa::WSAENOBUFS);
    }
    keep_hostent(p);
    Ok(p)
}

impl Failure for *mut u8 {
    const FAILED: *mut u8 = core::ptr::null_mut();
}

/// # Safety
/// `name` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn gethostbyname(name: *const u8) -> *mut u8 {
    // SAFETY: the caller's string.
    done(host_by_name(unsafe { cstr(name) }))
}

/// Measured: a null address is WSAEINVAL; an AF_INET address is read as
/// four bytes whatever the length says.
///
/// # Safety
/// `addr` is null or readable for four bytes (sixteen for AF_INET6).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn gethostbyaddr(addr: *const u8, len: i32, kind: i32) -> *mut u8 {
    done((|| {
        started()?;
        if addr.is_null() {
            return Err(wsa::WSAEINVAL);
        }
        let a = match kind {
            // SAFETY: the caller's address.
            AF_INET => Addr::V4(unsafe { (addr as *const [u8; 4]).read_unaligned() }),
            AF_INET6 if len >= 16 => Addr::V6(unsafe { (addr as *const [u8; 16]).read_unaligned() }),
            AF_INET6 => return Err(wsa::WSAEFAULT),
            _ => return Err(wsa::WSAEAFNOSUPPORT),
        };
        let me = local();
        let name = if me.is_own(&a) && !me.host.is_empty() { me.host.clone() } else { reverse(&a).ok_or(WSAHOST_NOT_FOUND)? };
        let p = hostent(&name, &[], if a.is_v4() { AF_INET } else { AF_INET6 }, &[a]);
        if p.is_null() {
            return Err(wsa::WSAENOBUFS);
        }
        keep_hostent(p);
        Ok(p)
    })())
}

/// Measured: a null buffer, or one too short for the name and its NUL, is
/// WSAEFAULT.
///
/// # Safety
/// `name` is null or writable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn gethostname(name: *mut u8, len: i32) -> i32 {
    done((|| {
        started()?;
        let host = local().host;
        if name.is_null() || len < 0 || (len as usize) <= host.len() {
            return Err(wsa::WSAEFAULT);
        }
        // SAFETY: the caller's buffer, long enough (checked above).
        unsafe {
            core::ptr::copy_nonoverlapping(host.as_ptr(), name, host.len());
            name.add(host.len()).write(0);
        }
        Ok(0)
    })())
}
