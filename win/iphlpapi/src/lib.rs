//! OpOS's iphlpapi.dll (Phase 6 piece 11): the IP Helper calls programs
//! and OpOS's own `ipconfig`, `netstat` and `ping` use, on the kernel's
//! network stack.
//!
//! * `adapters.rs`: GetAdaptersAddresses, GetAdaptersInfo,
//!   GetNetworkParams;
//! * `iftable.rs`: GetIfTable2(Ex), GetIfEntry2(Ex), FreeMibTable, and the
//!   interface names (if_nametoindex, if_indextoname, the
//!   ConvertInterface* calls: LUID, index, name, GUID, alias);
//! * `routes.rs`: GetIpForwardTable2, GetBestRoute2;
//! * `sockets.rs`: GetExtendedTcpTable, GetExtendedUdpTable;
//! * `icmp.rs`: IcmpCreateFile, Icmp6CreateFile, IcmpSendEcho(2)(Ex),
//!   Icmp6SendEcho2, IcmpParseReplies, Icmp6ParseReplies,
//!   IcmpCloseHandle;
//! * `notify.rs`: NotifyIpInterfaceChange, CancelMibChangeNotify2.
//!
//! Everything comes from the kernel through the AFD control codes of
//! piece 11 (`opos_winabi::afd::NET_*`) on a socket of iphlpapi's own
//! (`nt.rs`), read afresh on every call. What Windows reports for the
//! loopback interface, the errors and the buffer-size rules were measured
//! on Windows 11 (`win/tests/c/iphlp*.c` compares them).
//!
//! `OpOSConfigureInterface(index)` is OpOS's own export: it applies the
//! interface's TCP/IP configuration from the registry at once (Settings'
//! Network page writes the registry where Windows keeps it, then calls
//! this).

#![no_std]

extern crate alloc;

mod adapters;
mod icmp;
mod iftable;
mod notify;
mod nt;
mod routes;
mod sockets;

use alloc::string::String;
use alloc::vec::Vec;
use opos_dllmem as _;
use opos_dllrt as _;
use opos_winabi::afd::{NetAddress, NetInterface};

#[global_allocator]
static ALLOC: nt::ProcessHeap = nt::ProcessHeap;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// The personality routine that the prebuilt `compiler_builtins` names in
/// the unwind data of its 128-bit division (it was built for unwinding).
/// iphlpapi is built with panic=abort, so nothing ever unwinds and this is
/// never called.
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

// ------------------------------------------------------------- errors ----

pub const NO_ERROR: u32 = 0;
pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_INVALID_HANDLE: u32 = 6;
pub const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
pub const ERROR_GEN_FAILURE: u32 = 31;
pub const ERROR_NOT_SUPPORTED: u32 = 50;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_BUFFER_OVERFLOW: u32 = 111;
pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
pub const ERROR_INVALID_NAME: u32 = 123;
pub const ERROR_NO_DATA: u32 = 232;
pub const ERROR_IO_PENDING: u32 = 997;
pub const ERROR_NOACCESS: u32 = 998;
pub const ERROR_NOT_FOUND: u32 = 1168;
pub const ERROR_INVALID_NETNAME: u32 = 1214;

pub const AF_UNSPEC: u32 = 0;
pub const AF_INET: u32 = 2;
pub const AF_INET6: u32 = 23;

/// IF_TYPE_SOFTWARE_LOOPBACK.
pub const IF_TYPE_LOOPBACK: u32 = 24;

// ------------------------------------------------------------ helpers ----

/// The loopback interface (Windows has its own numbers for it).
pub fn is_loopback(i: &NetInterface) -> bool {
    i.if_type == IF_TYPE_LOOPBACK
}

/// The interface's metric, added to its routes' (Windows's automatic
/// metric: 75 for loopback, by speed for the others).
pub fn interface_metric(i: &NetInterface) -> u32 {
    if is_loopback(i) {
        75
    } else {
        match i.mbps {
            m if m >= 2000 => 15,
            m if m >= 200 => 25,
            m if m >= 80 => 35,
            m if m >= 20 => 45,
            m if m >= 4 => 50,
            m if m >= 1 => 55,
            _ => 25,
        }
    }
}

/// The link's speed in bits a second (Windows gives the loopback
/// interface 1073741824).
pub fn link_speed(i: &NetInterface) -> u64 {
    if is_loopback(i) { 1_073_741_824 } else { u64::from(i.mbps) * 1_000_000 }
}

/// An interface's IPv6 zone: its index (0 for loopback addresses).
pub fn scope_of(a: &NetAddress) -> u32 {
    let link_local = a.family == AF_INET6 as u16 && a.addr[0] == 0xFE && a.addr[1] & 0xC0 == 0x80;
    if link_local { a.iface } else { 0 }
}

/// A GUID in memory as its registry text, `{XXXXXXXX-XXXX-...}`.
pub fn guid_text(g: &[u8; 16]) -> String {
    let d1 = u32::from_le_bytes([g[0], g[1], g[2], g[3]]);
    let d2 = u16::from_le_bytes([g[4], g[5]]);
    let d3 = u16::from_le_bytes([g[6], g[7]]);
    alloc::format!("{{{d1:08X}-{d2:04X}-{d3:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}", g[8], g[9], g[10], g[11], g[12], g[13], g[14], g[15])
}

/// Text as UTF-16 (ASCII in, so one unit a byte).
pub fn wide(t: &[u8]) -> Vec<u16> {
    t.iter().map(|&c| u16::from(c)).collect()
}

/// A NUL-terminated UTF-16 string at `p` (None for a null pointer).
///
/// # Safety
/// `p` is null or a readable NUL-terminated string.
pub unsafe fn read_wide(p: *const u16) -> Option<Vec<u16>> {
    if p.is_null() {
        return None;
    }
    let mut v = Vec::new();
    let mut k = 0;
    // SAFETY: the caller's string, read to its NUL (at most 64 Ki units).
    unsafe {
        while k < 65_536 {
            let c = p.add(k).read_unaligned();
            if c == 0 {
                break;
            }
            v.push(c);
            k += 1;
        }
    }
    Some(v)
}

/// A NUL-terminated ANSI string at `p` (None for a null pointer).
///
/// # Safety
/// `p` is null or a readable NUL-terminated string.
pub unsafe fn read_ansi(p: *const u8) -> Option<Vec<u8>> {
    if p.is_null() {
        return None;
    }
    let mut v = Vec::new();
    // SAFETY: the caller's string, read to its NUL.
    unsafe {
        while v.len() < 65_536 {
            let c = p.add(v.len()).read();
            if c == 0 {
                break;
            }
            v.push(c);
        }
    }
    Some(v)
}

/// A SOCKADDR_IN or SOCKADDR_IN6 (16 or 28 bytes) for an address.
pub fn sockaddr(family: u16, addr: &[u8; 16], scope: u32) -> ([u8; 28], usize) {
    let mut b = [0u8; 28];
    b[0..2].copy_from_slice(&family.to_le_bytes());
    if family == AF_INET as u16 {
        b[4..8].copy_from_slice(&addr[..4]);
        (b, 16)
    } else {
        b[8..24].copy_from_slice(addr);
        b[24..28].copy_from_slice(&scope.to_le_bytes());
        (b, 28)
    }
}

/// An IPv4 address as text (a.b.c.d).
pub fn ipv4_text(a: &[u8]) -> String {
    alloc::format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3])
}

/// A prefix length as an IPv4 mask (a.b.c.d).
pub fn mask_of(prefix: u8) -> [u8; 4] {
    let m = if prefix == 0 { 0 } else { u32::MAX << (32 - u32::from(prefix.min(32))) };
    m.to_be_bytes()
}

/// A buffer being laid out: records placed in order, each aligned, with
/// pointers to the caller's memory. The first pass (no memory) only
/// measures; the second writes.
pub struct Layout {
    base: *mut u8,
    pub at: usize,
    write: bool,
}

impl Layout {
    pub fn measure() -> Layout {
        Layout { base: core::ptr::null_mut(), at: 0, write: false }
    }

    pub fn write_to(base: *mut u8) -> Layout {
        Layout { base, at: 0, write: true }
    }

    /// Room for `size` bytes aligned to `align`: its offset.
    pub fn take(&mut self, size: usize, align: usize) -> usize {
        self.at = self.at.div_ceil(align) * align;
        let o = self.at;
        self.at += size;
        o
    }

    /// The address of offset `o` in the caller's memory (0 while
    /// measuring).
    pub fn ptr(&self, o: usize) -> u64 {
        if self.write { self.base as u64 + o as u64 } else { 0 }
    }

    pub fn put(&mut self, o: usize, b: &[u8]) {
        if self.write {
            // SAFETY: the second pass writes inside the size the first
            // measured, which the caller's buffer holds.
            unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), self.base.add(o), b.len()) };
        }
    }

    pub fn put_u32(&mut self, o: usize, v: u32) {
        self.put(o, &v.to_le_bytes());
    }

    pub fn put_u64(&mut self, o: usize, v: u64) {
        self.put(o, &v.to_le_bytes());
    }

    /// A NUL-terminated UTF-16 string placed after what is there: its
    /// address.
    pub fn wide_string(&mut self, t: &[u16]) -> u64 {
        let o = self.take(2 * (t.len() + 1), 2);
        let mut b: Vec<u8> = t.iter().flat_map(|c| c.to_le_bytes()).collect();
        b.extend_from_slice(&[0, 0]);
        self.put(o, &b);
        self.ptr(o)
    }

    /// A NUL-terminated ANSI string: its address.
    pub fn ansi_string(&mut self, t: &[u8]) -> u64 {
        let o = self.take(t.len() + 1, 1);
        let mut b = t.to_vec();
        b.push(0);
        self.put(o, &b);
        self.ptr(o)
    }
}

/// Writes `b` at `p`.
///
/// # Safety
/// `p` is writable for `b.len()` bytes.
pub unsafe fn write_bytes(p: *mut u8, b: &[u8]) {
    // SAFETY: the caller's word.
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len()) };
}

// ------------------------------------------------------- OpOS's own ----

/// Applies interface `index`'s TCP/IP configuration as the registry now
/// has it (`Tcpip\Parameters\Interfaces\{GUID}`: EnableDHCP, IPAddress,
/// SubnetMask, DefaultGateway; NameServer is read when used). Returns a
/// Win32 error.
#[unsafe(no_mangle)]
pub extern "system" fn OpOSConfigureInterface(index: u32) -> u32 {
    match nt::configure(index) {
        s if s >= 0 => NO_ERROR,
        s if s == opos_winabi::afd::status::INVALID_PARAMETER => ERROR_FILE_NOT_FOUND,
        _ => ERROR_GEN_FAILURE,
    }
}
