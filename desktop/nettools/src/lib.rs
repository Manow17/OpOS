//! What ping.exe, ipconfig.exe and netstat.exe share: kernel32 for the
//! console and the command line, iphlpapi and ws2_32 through their
//! public calls (so the tools run on Windows as well as OpOS), reading
//! the records iphlpapi returns, and writing addresses as text.
//!
//! They are OpOS's own tools with Windows's main options and the layout
//! of Windows's output, not copies of Windows's programs: see the
//! "Network tools" section of ARCHITECTURE.md.

#![no_std]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use opos_dllmem as _;
use opos_dllrt as _;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCommandLineW() -> *const u16;
    fn ExitProcess(code: u32) -> !;
    fn GetProcessHeap() -> usize;
    fn HeapAlloc(heap: usize, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(heap: usize, flags: u32, p: *mut u8) -> i32;
    fn GetStdHandle(which: u32) -> usize;
    fn GetConsoleMode(h: usize, mode: *mut u32) -> i32;
    fn WriteConsoleW(h: usize, buf: *const u16, n: u32, written: *mut u32, reserved: usize) -> i32;
    fn WriteFile(h: usize, buf: *const u8, n: u32, written: *mut u32, ov: usize) -> i32;
    fn GetLastError() -> u32;
    fn Sleep(ms: u32);
    fn GetTickCount64() -> u64;
    fn SetConsoleCtrlHandler(routine: usize, add: i32) -> i32;
}

#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WSAStartup(version: u16, data: *mut u8) -> i32;
    fn GetAddrInfoW(node: *const u16, service: *const u16, hints: *const i32, res: *mut *mut u8) -> i32;
    fn FreeAddrInfoW(res: *mut u8);
    fn GetNameInfoW(sa: *const u8, len: i32, host: *mut u16, host_len: u32, serv: *mut u16, serv_len: u32, flags: i32) -> i32;
}

/// iphlpapi's calls, as Windows declares them.
pub mod ip {
    #[link(name = "iphlpapi", kind = "raw-dylib")]
    unsafe extern "system" {
        pub fn GetAdaptersAddresses(family: u32, flags: u32, reserved: usize, buf: *mut u8, size: *mut u32) -> u32;
        pub fn GetAdaptersInfo(buf: *mut u8, size: *mut u32) -> u32;
        pub fn GetNetworkParams(buf: *mut u8, size: *mut u32) -> u32;
        pub fn GetIfTable2(table: *mut *mut u8) -> u32;
        pub fn GetIpForwardTable2(family: u16, table: *mut *mut u8) -> u32;
        pub fn FreeMibTable(table: *mut u8);
        pub fn GetExtendedTcpTable(buf: *mut u8, size: *mut u32, order: i32, family: u32, class: u32, reserved: u32) -> u32;
        pub fn GetExtendedUdpTable(buf: *mut u8, size: *mut u32, order: i32, family: u32, class: u32, reserved: u32) -> u32;
        pub fn IcmpCreateFile() -> usize;
        pub fn Icmp6CreateFile() -> usize;
        pub fn IcmpCloseHandle(h: usize) -> i32;
        pub fn IcmpSendEcho2(h: usize, event: usize, apc: usize, ctx: usize, dst: u32, data: *const u8, size: u16, options: *const u8, reply: *mut u8, reply_size: u32, timeout: u32) -> u32;
        pub fn Icmp6SendEcho2(h: usize, event: usize, apc: usize, ctx: usize, src: *const u8, dst: *const u8, data: *const u8, size: u16, options: *const u8, reply: *mut u8, reply_size: u32, timeout: u32) -> u32;
    }
}

/// The personality routine that the prebuilt `compiler_builtins` names in
/// the unwind data of its 128-bit division (it was built for unwinding).
/// The tools are built with panic=abort, so nothing ever unwinds and this
/// is never called (as in opsh).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

/// Allocations come from the process heap.
struct ProcessHeap;

// SAFETY: HeapAlloc returns blocks aligned to 16 bytes, more than the
// tools ask for.
unsafe impl core::alloc::GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        // SAFETY: plain heap calls.
        unsafe { HeapAlloc(GetProcessHeap(), 0, l.size()) }
    }
    unsafe fn dealloc(&self, p: *mut u8, _l: core::alloc::Layout) {
        // SAFETY: a block from `alloc`.
        unsafe { HeapFree(GetProcessHeap(), 0, p) };
    }
}

#[global_allocator]
static ALLOC: ProcessHeap = ProcessHeap;

pub const AF_UNSPEC: u32 = 0;
pub const AF_INET: u32 = 2;
pub const AF_INET6: u32 = 23;
pub const NO_ERROR: u32 = 0;
pub const ERROR_BUFFER_OVERFLOW: u32 = 111;
pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

// ------------------------------------------------------------ process ----

pub fn exit(code: u32) -> ! {
    // SAFETY: a plain call.
    unsafe { ExitProcess(code) }
}

pub fn last_error() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetLastError() }
}

pub fn sleep(ms: u32) {
    // SAFETY: a plain call.
    unsafe { Sleep(ms) }
}

pub fn ticks() -> u64 {
    // SAFETY: a plain call.
    unsafe { GetTickCount64() }
}

/// The arguments after the program's name, split as the C runtime does
/// for the common cases (spaces, quoted runs).
pub fn arguments() -> Vec<String> {
    // SAFETY: kernel32 keeps the command line for the process's lifetime.
    let line = unsafe {
        let p = GetCommandLineW();
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(core::slice::from_raw_parts(p, n))
    };
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut any) = (false, false);
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            ' ' | '\t' if !quoted => {
                if any {
                    out.push(core::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    if !out.is_empty() {
        out.remove(0); // the program's name
    }
    out
}

/// An option (`-x` or `/x`, any case): its letters, lowercase.
pub fn option(arg: &str) -> Option<String> {
    let rest = arg.strip_prefix('-').or_else(|| arg.strip_prefix('/'))?;
    (!rest.is_empty()).then(|| rest.to_ascii_lowercase())
}

// ------------------------------------------------------------- output ----

/// Standard output: a console gets UTF-16, anything else UTF-8.
pub struct Out {
    h: usize,
    console: bool,
    text: String,
}

impl Out {
    pub fn stdout() -> Out {
        // SAFETY: plain calls.
        let h = unsafe { GetStdHandle(-11i32 as u32) };
        let mut mode = 0;
        // SAFETY: as above.
        let console = unsafe { GetConsoleMode(h, &mut mode) } != 0;
        Out { h, console, text: String::new() }
    }

    /// Adds text; it goes out at the end of each line.
    pub fn put(&mut self, s: &str) {
        self.text.push_str(s);
        if self.text.ends_with('\n') || self.text.len() > 4096 {
            self.flush();
        }
    }

    pub fn line(&mut self, s: &str) {
        self.text.push_str(s);
        self.put("\r\n");
    }

    pub fn flush(&mut self) {
        if self.text.is_empty() {
            return;
        }
        let mut n = 0u32;
        if self.console {
            let w: Vec<u16> = self.text.encode_utf16().collect();
            // SAFETY: a valid buffer.
            unsafe { WriteConsoleW(self.h, w.as_ptr(), w.len() as u32, &mut n, 0) };
        } else {
            // SAFETY: a valid buffer.
            unsafe { WriteFile(self.h, self.text.as_ptr(), self.text.len() as u32, &mut n, 0) };
        }
        self.text.clear();
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        self.flush();
    }
}

// ------------------------------------------------------------- Ctrl+C ----

static CTRL_C: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
static CTRL_BREAK: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

unsafe extern "system" fn on_ctrl(event: u32) -> i32 {
    use core::sync::atomic::Ordering::Release;
    match event {
        0 => CTRL_C.store(true, Release),
        1 => CTRL_BREAK.store(true, Release),
        _ => return 0,
    }
    1
}

/// Ctrl+C and Ctrl+Break are the program's to handle ([`ctrl_c`],
/// [`ctrl_break`]).
pub fn catch_ctrl() {
    // SAFETY: a routine that lives as long as the program.
    unsafe { SetConsoleCtrlHandler(on_ctrl as *const () as usize, 1) };
}

pub fn ctrl_c() -> bool {
    CTRL_C.load(core::sync::atomic::Ordering::Acquire)
}

/// Whether Ctrl+Break was pressed since the last call.
pub fn ctrl_break() -> bool {
    CTRL_BREAK.swap(false, core::sync::atomic::Ordering::AcqRel)
}

// ----------------------------------------------------------- records ----

/// A record iphlpapi wrote, read field by field at Windows's offsets.
#[derive(Clone, Copy)]
pub struct Rec(pub *const u8);

impl Rec {
    pub fn is_null(self) -> bool {
        self.0.is_null()
    }
    pub fn u8(self, at: usize) -> u8 {
        // SAFETY: the record is iphlpapi's and `at` is inside it.
        unsafe { self.0.add(at).read() }
    }
    pub fn u16(self, at: usize) -> u16 {
        // SAFETY: as above.
        unsafe { self.0.add(at).cast::<u16>().read_unaligned() }
    }
    pub fn u32(self, at: usize) -> u32 {
        // SAFETY: as above.
        unsafe { self.0.add(at).cast::<u32>().read_unaligned() }
    }
    pub fn u64(self, at: usize) -> u64 {
        // SAFETY: as above.
        unsafe { self.0.add(at).cast::<u64>().read_unaligned() }
    }
    pub fn ptr(self, at: usize) -> Rec {
        Rec(self.u64(at) as *const u8)
    }
    pub fn bytes<const N: usize>(self, at: usize) -> [u8; N] {
        let mut b = [0; N];
        // SAFETY: as above.
        unsafe { core::ptr::copy_nonoverlapping(self.0.add(at), b.as_mut_ptr(), N) };
        b
    }
    pub fn at(self, at: usize) -> Rec {
        // SAFETY: inside the record.
        Rec(unsafe { self.0.add(at) })
    }
    /// A terminated UTF-16 string the record points to.
    pub fn wide_at(self, at: usize) -> String {
        wide_text(self.ptr(at).0.cast())
    }
    /// A terminated UTF-16 string inside the record, of at most `n` units.
    pub fn wide_in(self, at: usize, n: usize) -> String {
        let mut v = Vec::new();
        for i in 0..n {
            let c = self.u16(at + 2 * i);
            if c == 0 {
                break;
            }
            v.push(c);
        }
        String::from_utf16_lossy(&v)
    }
    /// A terminated 8-bit string inside the record.
    pub fn ansi_in(self, at: usize, n: usize) -> String {
        let mut s = String::new();
        for i in 0..n {
            let c = self.u8(at + i);
            if c == 0 {
                break;
            }
            s.push(c as char);
        }
        s
    }
    /// A SOCKET_ADDRESS (pointer, length) at `at`: the address it names.
    pub fn socket_address(self, at: usize) -> Option<Addr> {
        let p = self.ptr(at);
        (!p.is_null()).then(|| Addr::from_sockaddr(p))?
    }
}

pub fn wide_text(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: a terminated string.
    unsafe {
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(core::slice::from_raw_parts(p, n))
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

/// A buffer that a "how much room?" call fills: grows it until the call
/// stops asking for more.
pub fn fill(mut call: impl FnMut(*mut u8, *mut u32) -> u32) -> Result<Vec<u64>, u32> {
    let mut size = 16 * 1024u32;
    for _ in 0..8 {
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let mut n = size;
        match call(buf.as_mut_ptr().cast(), &mut n) {
            NO_ERROR => return Ok(buf),
            ERROR_BUFFER_OVERFLOW | ERROR_INSUFFICIENT_BUFFER => size = n.max(size) + 4096,
            e => return Err(e),
        }
    }
    Err(ERROR_BUFFER_OVERFLOW)
}

/// The adapters, as GetAdaptersAddresses gives them.
pub fn adapters(flags: u32) -> Result<Vec<u64>, u32> {
    // SAFETY: the buffer and size are fill's.
    fill(|b, n| unsafe { ip::GetAdaptersAddresses(AF_UNSPEC, flags, 0, b, n) })
}

/// Walks a list linked through `Next` at offset 8.
pub fn list(first: Rec) -> impl Iterator<Item = Rec> {
    let mut p = first;
    core::iter::from_fn(move || {
        if p.is_null() {
            return None;
        }
        let r = p;
        p = r.ptr(8);
        Some(r)
    })
}

// ----------------------------------------------------------- addresses ----

/// An IPv4 or IPv6 address, with its IPv6 scope.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Addr {
    V4([u8; 4]),
    V6([u8; 16], u32),
}

impl Addr {
    /// A SOCKADDR_IN or SOCKADDR_IN6.
    pub fn from_sockaddr(p: Rec) -> Option<Addr> {
        match u32::from(p.u16(0)) {
            AF_INET => Some(Addr::V4(p.bytes(4))),
            AF_INET6 => Some(Addr::V6(p.bytes(8), p.u32(24))),
            _ => None,
        }
    }

    /// A SOCKADDR_INET (28 bytes) for the address and a port.
    pub fn sockaddr(self, port: u16) -> [u8; 28] {
        let mut s = [0u8; 28];
        match self {
            Addr::V4(a) => {
                s[0..2].copy_from_slice(&(AF_INET as u16).to_le_bytes());
                s[2..4].copy_from_slice(&port.to_be_bytes());
                s[4..8].copy_from_slice(&a);
            }
            Addr::V6(a, scope) => {
                s[0..2].copy_from_slice(&(AF_INET6 as u16).to_le_bytes());
                s[2..4].copy_from_slice(&port.to_be_bytes());
                s[8..24].copy_from_slice(&a);
                s[24..28].copy_from_slice(&scope.to_le_bytes());
            }
        }
        s
    }

    pub fn is_v6(self) -> bool {
        matches!(self, Addr::V6(..))
    }

    pub fn is_unspecified(self) -> bool {
        match self {
            Addr::V4(a) => a == [0; 4],
            Addr::V6(a, _) => a == [0; 16],
        }
    }

    pub fn is_link_local(self) -> bool {
        matches!(self, Addr::V6(a, _) if a[0] == 0xfe && a[1] & 0xc0 == 0x80)
    }

    /// The address as text, with `%scope` for a scoped IPv6 address.
    pub fn text(self) -> String {
        match self {
            Addr::V4(a) => v4_text(a),
            Addr::V6(a, 0) => v6_text(a),
            Addr::V6(a, s) => format!("{}%{s}", v6_text(a)),
        }
    }

    /// The address without its scope.
    pub fn bare(self) -> String {
        match self {
            Addr::V4(a) => v4_text(a),
            Addr::V6(a, _) => v6_text(a),
        }
    }
}

pub fn v4_text(a: [u8; 4]) -> String {
    format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3])
}

/// RFC 5952 text: lowercase, the longest run of two or more zero groups
/// (the first, if two are as long) as `::`, IPv4-mapped addresses with
/// their dotted tail.
pub fn v6_text(a: [u8; 16]) -> String {
    let g: [u16; 8] = core::array::from_fn(|i| u16::from_be_bytes([a[2 * i], a[2 * i + 1]]));
    if g[..5] == [0; 5] && g[5] == 0xffff {
        return format!("::ffff:{}", v4_text([a[12], a[13], a[14], a[15]]));
    }
    let (mut best, mut best_len) = (8, 1);
    let mut i = 0;
    while i < 8 {
        if g[i] == 0 {
            let start = i;
            while i < 8 && g[i] == 0 {
                i += 1;
            }
            if i - start > best_len {
                (best, best_len) = (start, i - start);
            }
        } else {
            i += 1;
        }
    }
    let hex = |r: &[u16]| r.iter().map(|x| format!("{x:x}")).collect::<Vec<_>>().join(":");
    if best == 8 {
        hex(&g)
    } else {
        format!("{}::{}", hex(&g[..best]), hex(&g[best + best_len..]))
    }
}

/// The mask of a prefix length, as dotted text.
pub fn mask_text(prefix: u8) -> String {
    let m = if prefix == 0 { 0 } else { u32::MAX << (32 - u32::from(prefix.min(32))) };
    v4_text(m.to_be_bytes())
}

/// What WSAStartup needs doing once.
pub fn start_winsock() {
    let mut data = [0u8; 512];
    // SAFETY: room for WSADATA.
    unsafe { WSAStartup(0x202, data.as_mut_ptr()) };
}

const AI_NUMERICHOST: i32 = 4;

/// The addresses of a name or a literal (`family` 0 for both), in the
/// order the resolver gives them, and whether it was a literal.
pub fn resolve(name: &str, family: u32) -> (Vec<Addr>, bool) {
    let w = wide(name);
    let mut out = Vec::new();
    let mut literal = false;
    for flags in [AI_NUMERICHOST, 0] {
        let mut hints = [0i32; 12];
        hints[0] = flags;
        hints[1] = family as i32;
        let mut res: *mut u8 = core::ptr::null_mut();
        // SAFETY: valid strings and hints.
        if unsafe { GetAddrInfoW(w.as_ptr(), core::ptr::null(), hints.as_ptr(), &mut res) } != 0 {
            continue;
        }
        let mut p = Rec(res);
        while !p.is_null() {
            if let Some(a) = Addr::from_sockaddr(p.ptr(32)) {
                if !out.contains(&a) {
                    out.push(a);
                }
            }
            p = p.ptr(40);
        }
        // SAFETY: the resolver's list.
        unsafe { FreeAddrInfoW(res) };
        literal = flags == AI_NUMERICHOST;
        break;
    }
    (out, literal)
}

const NI_NAMEREQD: i32 = 4;
const NI_NUMERICSERV: i32 = 8;

/// The name of an address, if the resolver has one.
pub fn name_of(a: Addr) -> Option<String> {
    let sa = a.sockaddr(0);
    let len = if a.is_v6() { 28 } else { 16 };
    let mut host = [0u16; 1025];
    // SAFETY: valid buffers.
    let r = unsafe { GetNameInfoW(sa.as_ptr(), len, host.as_mut_ptr(), 1025, core::ptr::null_mut(), 0, NI_NAMEREQD | NI_NUMERICSERV) };
    (r == 0).then(|| wide_text(host.as_ptr()))
}

/// The name of a port, if the services list has one.
pub fn service_of(port: u16, udp: bool) -> Option<String> {
    let sa = Addr::V4([127, 0, 0, 1]).sockaddr(port);
    let mut serv = [0u16; 64];
    // NI_DGRAM for UDP.
    let flags = if udp { 16 } else { 0 };
    // SAFETY: valid buffers.
    let r = unsafe { GetNameInfoW(sa.as_ptr(), 16, core::ptr::null_mut(), 0, serv.as_mut_ptr(), 64, flags) };
    let s = wide_text(serv.as_ptr());
    (r == 0 && !s.is_empty() && s.parse::<u16>().is_err()).then_some(s)
}

// --------------------------------------------------------------- time ----

/// A FILETIME as "Monday, December 14, 2026 9:41:12 PM" (as ipconfig
/// writes lease times; OpOS's local time is UTC).
pub fn long_date(filetime: u64) -> String {
    let secs = filetime / 10_000_000;
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, rem % 3600 / 60, rem % 60);
    // 1 January 1601 was a Monday.
    const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    const MONTHS: [&str; 12] =
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let weekday = WEEKDAYS[(days % 7) as usize];
    let (y, mo, d) = civil(days);
    let (h12, ampm) = match h {
        0 => (12, "AM"),
        1..=11 => (h, "AM"),
        12 => (12, "PM"),
        _ => (h - 12, "PM"),
    };
    format!("{weekday}, {} {d}, {y} {h12}:{m:02}:{s:02} {ampm}", MONTHS[mo as usize - 1])
}

/// Year, month and day of a day count from 1 January 1601.
fn civil(days: u64) -> (u64, u64, u64) {
    let mut y = 1601;
    let mut d = days;
    loop {
        let len = if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) { 366 } else { 365 };
        if d < len {
            break;
        }
        d -= len;
        y += 1;
    }
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let months = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut m = 0;
    while d >= months[m] {
        d -= months[m];
        m += 1;
    }
    (y, m as u64 + 1, d + 1)
}
