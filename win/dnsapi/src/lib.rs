//! OpOS's dnsapi.dll (Phase 6 piece 7): DnsQuery_A, DnsQuery_W and
//! DnsQuery_UTF8, DnsRecordListFree and DnsFree, on `opos-dns`'s stub
//! resolver. Windows's DNS client is a service with one cache for the
//! machine; OpOS has no services yet, so each process resolves for itself
//! and keeps its own cache.
//!
//! A query is answered from the first of these that knows the name, in
//! Windows's order (measured by `win/tests/c/dnsquery.c`):
//!
//! * the empty name: the computer's addresses; an address written as text
//!   (IPv4 for type A, IPv6 for AAAA; the other way round is
//!   ERROR_INVALID_NAME): itself, with a TTL of a week;
//! * `localhost` (127.0.0.1, ::1), the computer's own name (its addresses)
//!   and the reverse names of those addresses (the computer's name), TTL
//!   1200 s, in the "question" section as Windows marks them;
//! * the hosts file, `C:\Windows\System32\drivers\etc\hosts`;
//! * the cache, then DNS: the servers in the IP4_ARRAY the program gives
//!   (pExtra), else those of the interfaces (the stack's RESOLVER control
//!   code). A single-label name without a final dot gets the interface's
//!   DNS suffix.
//!
//! Records are Windows's DNS_RECORD (x64): each one heap block holding the
//! record and its strings (ANSI, UTF-8 or UTF-16 as the call was), TTLs of
//! one RRset made the smallest of them (as Windows makes them), the data
//! lengths Windows reports. DnsRecordListFree and DnsFree free them.

#![no_std]

extern crate alloc;

mod net;
mod nt;

use alloc::string::String;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_dllmem as _;
use opos_dllrt as _;
use opos_dns::addr::{parse_v4, parse_v6};
use opos_dns::cache::{Answer, Cache};
use opos_dns::hosts::{self, Hosts, Special};
use opos_dns::message::{RData, rtype};
use opos_dns::resolver::{self, CacheAccess, Resolver, Server};
use opos_dns::{Addr, Name};

#[global_allocator]
static ALLOC: nt::ProcessHeap = nt::ProcessHeap;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

// ------------------------------------------------------------- errors ----

pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_INVALID_NAME: u32 = 123;
pub const ERROR_TIMEOUT: u32 = 1460;
pub const DNS_ERROR_RCODE_FORMAT_ERROR: u32 = 9001;
pub const DNS_ERROR_RCODE_SERVER_FAILURE: u32 = 9002;
pub const DNS_ERROR_RCODE_NAME_ERROR: u32 = 9003;
pub const DNS_INFO_NO_RECORDS: u32 = 9501;
pub const DNS_ERROR_BAD_PACKET: u32 = 9502;
pub const DNS_ERROR_NO_DNS_SERVERS: u32 = 9852;

// ------------------------------------------------------------ options ----

const ACCEPT_TRUNCATED_RESPONSE: u32 = 0x1;
const BYPASS_CACHE: u32 = 0x8;
const NO_WIRE_QUERY: u32 = 0x10;
const NO_LOCAL_NAME: u32 = 0x20;
const NO_HOSTS_FILE: u32 = 0x40;
const WIRE_ONLY: u32 = 0x100;

/// TTLs Windows gives what it answers itself.
const LOCAL_TTL: u32 = 1200;
const NUMERIC_TTL: u32 = 604_800;
const HOSTS_TTL: u32 = 86_400;

// -------------------------------------------------------------- cache ----

/// The process's cache, locked only while it is looked at.
struct Shared {
    lock: AtomicBool,
    cache: UnsafeCell<Option<Cache>>,
}

// SAFETY: `cache` is touched only with `lock` held.
unsafe impl Sync for Shared {}

static SHARED: Shared = Shared { lock: AtomicBool::new(false), cache: UnsafeCell::new(None) };

fn with_cache<R>(f: impl FnOnce(&mut Cache) -> R) -> R {
    while SHARED.lock.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        // SAFETY: a plain call.
        unsafe { nt::SwitchToThread() };
    }
    // SAFETY: the lock is held.
    let r = f(unsafe { &mut *SHARED.cache.get() }.get_or_insert_with(Cache::new));
    SHARED.lock.store(false, Ordering::Release);
    r
}

/// A value read from the system, kept for [`FRESH_MS`] so that a burst of
/// queries (a cached answer above all) does not ask the kernel and read
/// the hosts file for each one.
struct Fresh<T> {
    lock: AtomicBool,
    value: UnsafeCell<Option<(u64, T)>>,
}

// SAFETY: `value` is touched only with `lock` held.
unsafe impl<T: Send> Sync for Fresh<T> {}

const FRESH_MS: u64 = 1000;

impl<T: Clone> Fresh<T> {
    const fn new() -> Fresh<T> {
        Fresh { lock: AtomicBool::new(false), value: UnsafeCell::new(None) }
    }

    fn with<R>(&self, f: impl FnOnce(&mut Option<(u64, T)>) -> R) -> R {
        while self.lock.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            // SAFETY: a plain call.
            unsafe { nt::SwitchToThread() };
        }
        // SAFETY: the lock is held.
        let r = f(unsafe { &mut *self.value.get() });
        self.lock.store(false, Ordering::Release);
        r
    }

    /// The value, read again (outside the lock) once it is older than
    /// [`FRESH_MS`].
    fn get(&self, read: fn() -> T) -> T {
        // SAFETY: a plain call.
        let now = unsafe { nt::GetTickCount64() };
        if let Some(v) = self.with(|v| v.as_ref().filter(|(at, _)| now.wrapping_sub(*at) < FRESH_MS).map(|(_, v)| v.clone())) {
            return v;
        }
        let v = read();
        self.with(|slot| *slot = Some((now, v.clone())));
        v
    }
}

static CONFIG: Fresh<Config> = Fresh::new();
static HOSTS: Fresh<Hosts> = Fresh::new();

struct ProcessCache;

impl CacheAccess for ProcessCache {
    fn get(&mut self, now: u64, name: &Name, qtype: u16) -> Option<Answer> {
        with_cache(|c| c.get(now, name, qtype))
    }
    fn put(&mut self, now: u64, name: &Name, qtype: u16, answer: Answer, ttl: u32) {
        with_cache(|c| c.put(now, name, qtype, answer, ttl))
    }
}

// ------------------------------------------------------------- lookup ----

/// A record before it is laid out for the program.
pub struct Rec {
    pub section: u32,
    pub rtype: u16,
    pub name: Vec<u8>,
    pub ttl: u32,
    pub data: RData,
}

/// The configuration the stack reports (none without a network stack).
#[derive(Clone)]
struct Config {
    host: Vec<u8>,
    suffix: Option<Name>,
    servers: Vec<Server>,
    /// Usable addresses that are not loopback.
    own: Vec<Addr>,
}

fn config() -> Config {
    CONFIG.get(read_config)
}

fn read_config() -> Config {
    let Some(i) = net::config() else { return Config { host: Vec::new(), suffix: None, servers: Vec::new(), own: Vec::new() } };
    let addr = |family: u32, a: &[u8; 16]| if family == 2 { Addr::V4([a[0], a[1], a[2], a[3]]) } else { Addr::V6(*a) };
    let servers = i.server[..(i.servers as usize).min(i.server.len())].iter().map(|s| Server::on(addr(s.family, &s.addr), s.iface)).collect();
    let own = i.address[..(i.addresses as usize).min(i.address.len())].iter().filter(|a| a.flags & opos_winabi::afd::ADDRESS_LOOPBACK == 0).map(|a| addr(u32::from(a.family), &a.addr)).collect();
    let host = i.host[..(i.host_len as usize).min(i.host.len())].to_vec();
    let suffix = Name::from_bytes(&i.suffix[..(i.suffix_len as usize).min(i.suffix.len())]).ok().filter(|n| !n.is_root());
    Config { host, suffix, servers, own }
}

/// The hosts file (Windows's DNS client watches it; a process here reads
/// it again when what it read is a second old).
fn hosts_file() -> Hosts {
    HOSTS.get(read_hosts)
}

fn read_hosts() -> Hosts {
    let path: Vec<u16> = "C:\\Windows\\System32\\drivers\\etc\\hosts".encode_utf16().chain([0]).collect();
    // SAFETY: a NUL-terminated path; GENERIC_READ, shared, OPEN_EXISTING.
    let h = unsafe { nt::CreateFileW(path.as_ptr(), 0x8000_0000, 7, 0, 3, 0x80, 0) };
    if h == usize::MAX || h == 0 {
        return Hosts::default();
    }
    let mut text = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let mut n = 0u32;
        // SAFETY: our buffer.
        let ok = unsafe { nt::ReadFile(h, buf.as_mut_ptr(), buf.len() as u32, &mut n, 0) };
        if ok == 0 || n == 0 || text.len() >= hosts::MAX_FILE {
            break;
        }
        text.extend_from_slice(&buf[..n as usize]);
    }
    // SAFETY: our handle.
    unsafe { nt::CloseHandle(h) };
    Hosts::parse(&text)
}

fn local(name: &[u8], rtype: u16, ttl: u32, data: RData) -> Rec {
    Rec { section: 0, rtype, name: name.to_vec(), ttl, data }
}

fn addr_record(name: &[u8], a: &Addr, ttl: u32, section: u32) -> Rec {
    match a {
        Addr::V4(v) => Rec { section, rtype: rtype::A, name: name.to_vec(), ttl, data: RData::A(*v) },
        Addr::V6(v) => Rec { section, rtype: rtype::AAAA, name: name.to_vec(), ttl, data: RData::Aaaa(*v) },
    }
}

/// Resolves `text` (bytes as the program gave them, UTF-8 or ANSI) for
/// `qtype`.
pub fn query(text: &[u8], qtype: u16, options: u32, extra: Option<Vec<Server>>) -> Result<Vec<Rec>, u32> {
    let cfg = config();
    let want_v4 = qtype == rtype::A;
    // The computer's own addresses of the family asked for; loopback's
    // when it has none at all (no network yet), as for Windows offline.
    let own = |name: &[u8]| -> Vec<Rec> {
        if !matches!(qtype, rtype::A | rtype::AAAA) {
            return Vec::new();
        }
        if cfg.own.is_empty() {
            return alloc::vec![addr_record(name, if want_v4 { &Addr::LOCALHOST4 } else { &Addr::LOCALHOST6 }, LOCAL_TTL, 0)];
        }
        cfg.own.iter().filter(|a| a.is_v4() == want_v4).map(|a| addr_record(name, a, LOCAL_TTL, 0)).collect()
    };
    if text.is_empty() {
        // The computer's own addresses, named after it.
        let recs = own(&cfg.host);
        return if recs.is_empty() { Err(DNS_INFO_NO_RECORDS) } else { Ok(recs) };
    }
    if let Ok(s) = core::str::from_utf8(text) {
        if let Some(a) = parse_v4(s) {
            return if qtype == rtype::A { Ok(alloc::vec![local(text, rtype::A, NUMERIC_TTL, RData::A(a))]) } else { Err(ERROR_INVALID_NAME) };
        }
        if let Some(a) = parse_v6(s) {
            return if qtype == rtype::AAAA { Ok(alloc::vec![local(text, rtype::AAAA, NUMERIC_TTL, RData::Aaaa(a))]) } else { Err(ERROR_INVALID_NAME) };
        }
    }
    let name = Name::from_bytes(text).ok().filter(|n| !n.is_root()).ok_or(ERROR_INVALID_NAME)?;
    let absolute = text.ends_with(b".");
    if options & NO_LOCAL_NAME == 0 {
        match hosts::special(&name, &cfg.host, cfg.suffix.as_ref()) {
            Some(Special::Localhost) => {
                return match qtype {
                    rtype::A => Ok(alloc::vec![local(text, rtype::A, LOCAL_TTL, RData::A([127, 0, 0, 1]))]),
                    rtype::AAAA => Ok(alloc::vec![local(text, rtype::AAAA, LOCAL_TTL, RData::Aaaa(Addr::LOCALHOST6.to_v6()))]),
                    _ => Err(DNS_INFO_NO_RECORDS),
                };
            }
            Some(Special::OwnName) if matches!(qtype, rtype::A | rtype::AAAA) => {
                let recs = own(text);
                return if recs.is_empty() { Err(DNS_INFO_NO_RECORDS) } else { Ok(recs) };
            }
            _ => {}
        }
        if qtype == rtype::PTR {
            if let Some(a) = Addr::from_reverse_name(&name) {
                if (a.is_loopback() || cfg.own.contains(&a)) && !cfg.host.is_empty() {
                    let mut owner = text.to_vec();
                    if !absolute {
                        owner.push(b'.');
                    }
                    let host = Name::from_bytes(&cfg.host).map_err(|_| ERROR_INVALID_NAME)?;
                    return Ok(alloc::vec![local(&owner, rtype::PTR, LOCAL_TTL, RData::Ptr(host))]);
                }
            }
        }
    }
    if options & NO_HOSTS_FILE == 0 && matches!(qtype, rtype::A | rtype::AAAA | rtype::PTR) {
        let h = hosts_file();
        if qtype == rtype::PTR {
            if let Some(n) = Addr::from_reverse_name(&name).and_then(|a| h.reverse(&a).cloned()) {
                return Ok(alloc::vec![Rec { section: 1, rtype: rtype::PTR, name: name.to_bytes(), ttl: HOSTS_TTL, data: RData::Ptr(n) }]);
            }
        } else {
            let found = h.lookup(&name, want_v4);
            if !found.is_empty() {
                return Ok(found.iter().map(|a| addr_record(&name.to_bytes(), a, HOSTS_TTL, 1)).collect());
            }
            if h.knows(&name) {
                return Err(DNS_INFO_NO_RECORDS);
            }
        }
    }
    let qname = match &cfg.suffix {
        Some(s) if !absolute && name.label_count() == 1 => name.join(s).map_err(|_| ERROR_INVALID_NAME)?,
        _ => name,
    };
    let servers = extra.unwrap_or(cfg.servers);
    let mut r = Resolver::new(servers);
    r.accept_truncated = options & ACCEPT_TRUNCATED_RESPONSE != 0;
    let bypass = options & (BYPASS_CACHE | WIRE_ONLY) != 0;
    let answer = if options & NO_WIRE_QUERY != 0 {
        let mut t = net::Afd::new().map_err(|_| ERROR_TIMEOUT)?;
        use opos_dns::resolver::Transport;
        let now = t.now();
        ProcessCache.get(now, &qname, qtype).ok_or(DNS_INFO_NO_RECORDS)?
    } else {
        let mut t = net::Afd::new().map_err(|_| ERROR_TIMEOUT)?;
        r.resolve_with(&mut t, &mut ProcessCache, &qname, qtype, bypass).map_err(|e| match e {
            resolver::Error::Timeout | resolver::Error::Network => ERROR_TIMEOUT,
            resolver::Error::Server(c) => 9000 + u32::from(c),
            resolver::Error::NoServers => DNS_ERROR_NO_DNS_SERVERS,
            resolver::Error::BadPacket => DNS_ERROR_BAD_PACKET,
            resolver::Error::BadName => ERROR_INVALID_NAME,
        })?
    };
    match answer {
        Answer::NxDomain => Err(DNS_ERROR_RCODE_NAME_ERROR),
        Answer::NoData => Err(DNS_INFO_NO_RECORDS),
        Answer::Records(v) => {
            let mut recs: Vec<Rec> = v.into_iter().map(|r| Rec { section: 1, rtype: r.rtype, name: r.name.to_bytes(), ttl: r.ttl, data: r.data }).collect();
            // One RRset, one TTL: the smallest (as Windows gives it).
            for k in 0..recs.len() {
                let min = recs.iter().filter(|o| o.rtype == recs[k].rtype && o.name.eq_ignore_ascii_case(&recs[k].name)).map(|o| o.ttl).min().unwrap_or(recs[k].ttl);
                recs[k].ttl = min;
            }
            if recs.is_empty() { Err(DNS_INFO_NO_RECORDS) } else { Ok(recs) }
        }
    }
}

// ------------------------------------------------------------ records ----

/// DNS_CHARSET.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Charset {
    Unicode = 1,
    Utf8 = 2,
    Ansi = 3,
}

/// Offsets in DNS_RECORD (x64).
const NEXT: usize = 0;
const NAME: usize = 8;
const TYPE: usize = 16;
const DATA_LENGTH: usize = 18;
const FLAGS: usize = 20;
const TTL: usize = 24;
const DATA: usize = 32;

fn encode(s: &[u8], cs: Charset) -> Vec<u8> {
    match cs {
        Charset::Unicode => {
            let mut v: Vec<u8> = String::from_utf8_lossy(s).encode_utf16().flat_map(u16::to_le_bytes).collect();
            v.extend_from_slice(&[0, 0]);
            v
        }
        _ => {
            let mut v = s.to_vec();
            v.push(0);
            v
        }
    }
}

/// Lays out one record in one heap block; returns it (or null).
fn layout(r: &Rec, cs: Charset) -> *mut u8 {
    let wide = cs == Charset::Unicode;
    // (data bytes, pointer slots: (offset in data, string)).
    let mut data: Vec<u8> = Vec::new();
    let mut strings: Vec<(usize, Vec<u8>)> = Vec::new();
    let length: u16;
    match &r.data {
        RData::A(a) => {
            data.extend_from_slice(a);
            length = 4;
        }
        RData::Aaaa(a) => {
            data.extend_from_slice(a);
            length = 16;
        }
        RData::Cname(n) | RData::Ptr(n) | RData::Ns(n) => {
            data.resize(8, 0);
            strings.push((0, encode(&n.to_bytes(), cs)));
            length = 8;
        }
        RData::Mx { preference, exchange } => {
            data.resize(16, 0);
            data[8..10].copy_from_slice(&preference.to_le_bytes());
            strings.push((0, encode(&exchange.to_bytes(), cs)));
            length = 16;
        }
        RData::Srv { priority, weight, port, target } => {
            data.resize(16, 0);
            data[8..10].copy_from_slice(&priority.to_le_bytes());
            data[10..12].copy_from_slice(&weight.to_le_bytes());
            data[12..14].copy_from_slice(&port.to_le_bytes());
            strings.push((0, encode(&target.to_bytes(), cs)));
            length = 16;
        }
        RData::Soa(s) => {
            data.resize(40, 0);
            for (k, v) in [s.serial, s.refresh, s.retry, s.expire, s.minimum].iter().enumerate() {
                data[16 + 4 * k..20 + 4 * k].copy_from_slice(&v.to_le_bytes());
            }
            strings.push((0, encode(&s.mname.to_bytes(), cs)));
            strings.push((8, encode(&s.rname.to_bytes(), cs)));
            length = 40;
        }
        RData::Txt(list) => {
            let n = list.len();
            data.resize(8 + 8 * n, 0);
            data[0..4].copy_from_slice(&(n as u32).to_le_bytes());
            for (k, s) in list.iter().enumerate() {
                strings.push((8 + 8 * k, encode(s, cs)));
            }
            // Measured: 16 + 8n for ANSI and UTF-8, 8 + 8n for UTF-16.
            length = (if wide { 8 + 8 * n } else { 16 + 8 * n }) as u16;
        }
        RData::Other(b) => {
            data.resize(4, 0);
            data[0..4].copy_from_slice(&(b.len() as u32).to_le_bytes());
            data.extend_from_slice(b);
            length = data.len().min(0xFFFF) as u16;
        }
    }
    let name = encode(&r.name, cs);
    let data_len = data.len().max(8).next_multiple_of(8);
    let total = DATA + data_len + name.len() + strings.iter().map(|s| s.1.len()).sum::<usize>() + 8;
    // SAFETY: a zeroed block of `total` bytes.
    let p = unsafe { nt::RtlAllocateHeap(nt::process_heap(), 8, total) };
    if p.is_null() {
        return p;
    }
    // SAFETY: every write is inside the block (offsets counted above).
    unsafe {
        let mut at = DATA + data_len;
        core::ptr::copy_nonoverlapping(name.as_ptr(), p.add(at), name.len());
        (p.add(NAME) as *mut usize).write_unaligned(p.add(at) as usize);
        at += name.len();
        core::ptr::copy_nonoverlapping(data.as_ptr(), p.add(DATA), data.len());
        for (off, s) in &strings {
            if wide && at % 2 == 1 {
                at += 1;
            }
            core::ptr::copy_nonoverlapping(s.as_ptr(), p.add(at), s.len());
            (p.add(DATA + off) as *mut usize).write_unaligned(p.add(at) as usize);
            at += s.len();
        }
        (p.add(TYPE) as *mut u16).write_unaligned(r.rtype);
        (p.add(DATA_LENGTH) as *mut u16).write_unaligned(length);
        (p.add(FLAGS) as *mut u32).write_unaligned((r.section & 3) | ((cs as u32) << 3));
        (p.add(TTL) as *mut u32).write_unaligned(r.ttl);
        (p.add(NEXT) as *mut usize).write_unaligned(0);
    }
    p
}

/// The records as a DNS_RECORD list (null for none, or when memory runs
/// out: then what was made is freed).
fn list(recs: &[Rec], cs: Charset) -> Result<*mut u8, u32> {
    let mut head: *mut u8 = core::ptr::null_mut();
    let mut tail: *mut u8 = core::ptr::null_mut();
    for r in recs {
        let p = layout(r, cs);
        if p.is_null() {
            free_list(head);
            return Err(14);
        }
        if tail.is_null() {
            head = p;
        } else {
            // SAFETY: the record before, ours.
            unsafe { (tail.add(NEXT) as *mut usize).write_unaligned(p as usize) };
        }
        tail = p;
    }
    Ok(head)
}

fn free_list(mut p: *mut u8) {
    while !p.is_null() {
        // SAFETY: a record of ours (the program gives back what it got).
        let next = unsafe { (p.add(NEXT) as *const usize).read_unaligned() } as *mut u8;
        // SAFETY: as above.
        unsafe { nt::RtlFreeHeap(nt::process_heap(), 0, p) };
        p = next;
    }
}

// ------------------------------------------------------------ exports ----

/// The servers of an IP4_ARRAY (AddrCount, then the addresses).
///
/// # Safety
/// `extra` is null or an IP4_ARRAY.
unsafe fn servers_of(extra: *const u32) -> Option<Vec<Server>> {
    if extra.is_null() {
        return None;
    }
    // SAFETY: the caller's array.
    let n = (unsafe { extra.read() } as usize).min(16);
    if n == 0 {
        return None;
    }
    // SAFETY: as above.
    Some((0..n).map(|k| Server::new(Addr::V4(unsafe { extra.add(1 + k).read() }.to_le_bytes()))).collect())
}

/// # Safety
/// `results` is null or writable.
unsafe fn answer(name: Option<Vec<u8>>, qtype: u16, options: u32, extra: *const u32, results: *mut *mut u8, cs: Charset) -> i32 {
    if !results.is_null() {
        // SAFETY: the caller's pointer.
        unsafe { results.write(core::ptr::null_mut()) };
    }
    let Some(name) = name else { return ERROR_INVALID_PARAMETER as i32 };
    // SAFETY: the caller's array.
    let servers = unsafe { servers_of(extra) };
    let recs = match query(&name, qtype, options, servers) {
        Ok(r) => r,
        Err(e) => return e as i32,
    };
    if results.is_null() {
        return 0;
    }
    match list(&recs, cs) {
        Ok(head) => {
            // SAFETY: the caller's pointer.
            unsafe { results.write(head) };
            0
        }
        Err(e) => e as i32,
    }
}

/// # Safety
/// `s` is null or NUL-terminated.
unsafe fn bytes_of(s: *const u8) -> Option<Vec<u8>> {
    if s.is_null() {
        return None;
    }
    let mut n = 0;
    // SAFETY: NUL-terminated.
    while unsafe { s.add(n).read() } != 0 && n < 4096 {
        n += 1;
    }
    // SAFETY: as above.
    Some(unsafe { core::slice::from_raw_parts(s, n) }.to_vec())
}

/// # Safety
/// `name` is null or a NUL-terminated string; `extra` null or an
/// IP4_ARRAY; `results` null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DnsQuery_A(name: *const u8, qtype: u16, options: u32, extra: *const u32, results: *mut *mut u8, _reserved: usize) -> i32 {
    // SAFETY: the caller's arguments.
    unsafe { answer(bytes_of(name), qtype, options, extra, results, Charset::Ansi) }
}

/// # Safety
/// As for [`DnsQuery_A`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DnsQuery_UTF8(name: *const u8, qtype: u16, options: u32, extra: *const u32, results: *mut *mut u8, _reserved: usize) -> i32 {
    // SAFETY: the caller's arguments.
    unsafe { answer(bytes_of(name), qtype, options, extra, results, Charset::Utf8) }
}

/// # Safety
/// As for [`DnsQuery_A`], `name` UTF-16.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DnsQuery_W(name: *const u16, qtype: u16, options: u32, extra: *const u32, results: *mut *mut u8, _reserved: usize) -> i32 {
    let name = if name.is_null() {
        None
    } else {
        let mut n = 0;
        // SAFETY: NUL-terminated.
        while unsafe { name.add(n).read() } != 0 && n < 4096 {
            n += 1;
        }
        // SAFETY: as above.
        let units = unsafe { core::slice::from_raw_parts(name, n) };
        Some(String::from_utf16_lossy(units).into_bytes())
    };
    // SAFETY: the caller's arguments.
    unsafe { answer(name, qtype, options, extra, results, Charset::Unicode) }
}

/// DnsFreeFlat (0) frees one block; DnsFreeRecordList (1) a list.
///
/// # Safety
/// `p` is null or what a DnsQuery call returned.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DnsFree(p: *mut u8, kind: u32) {
    if p.is_null() {
        return;
    }
    if kind == 0 {
        // SAFETY: one block of ours.
        unsafe { nt::RtlFreeHeap(nt::process_heap(), 0, p) };
    } else {
        free_list(p);
    }
}

/// # Safety
/// As for [`DnsFree`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DnsRecordListFree(p: *mut u8, kind: u32) {
    // SAFETY: as above.
    unsafe { DnsFree(p, kind) }
}
