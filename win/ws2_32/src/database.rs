//! Services and protocols by name and by number (getservbyname and its
//! kin), and the calls that find a host, a service or a protocol and answer
//! with a window message (WSAAsyncGetHostByName and its kin).
//!
//! Measured on Windows 11 (win/tests/c/sockdb.c): the tables are those of
//! `drivers\etc\services` and `protocol`; a name or a number that is not
//! there, and a protocol there is no table of, is WSANO_DATA; no name is
//! WSAEINVAL; without a protocol TCP's entry comes first. A task is made
//! even for a window that is none, whose message then goes nowhere; a
//! buffer too small is WSAENOBUFS in the message, with the size it takes.

use super::entries::{Named, What};
use super::resolver::{self, SERVICE_ALIASES, SERVICES, WSANO_DATA, cstr};
use super::{CloseHandle, CreateThread, done, fail, started, wsa};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

/// Number and name; the alias is the name in capitals (but for IPv6's).
const PROTOCOLS: &[(u8, &str, &str)] = &[
    (0, "ip", "IP"),
    (1, "icmp", "ICMP"),
    (3, "ggp", "GGP"),
    (6, "tcp", "TCP"),
    (8, "egp", "EGP"),
    (12, "pup", "PUP"),
    (17, "udp", "UDP"),
    (20, "hmp", "HMP"),
    (22, "xns-idp", "XNS-IDP"),
    (27, "rdp", "RDP"),
    (41, "ipv6", "IPv6"),
    (43, "ipv6-route", "IPv6-Route"),
    (44, "ipv6-frag", "IPv6-Frag"),
    (50, "esp", "ESP"),
    (51, "ah", "AH"),
    (58, "ipv6-icmp", "IPv6-ICMP"),
    (59, "ipv6-nonxt", "IPv6-NoNxt"),
    (60, "ipv6-opts", "IPv6-Opts"),
    (66, "rvd", "RVD"),
];

/// Whether `protocol` asks for TCP's and for UDP's services.
fn protocols(protocol: Option<&[u8]>) -> (bool, bool) {
    let is = |p: &[u8]| protocol.is_none_or(|q| q.eq_ignore_ascii_case(p));
    (is(b"tcp"), is(b"udp"))
}

fn service(find: impl Fn(&str, u16) -> bool, protocol: Option<&[u8]>) -> Result<Named, i32> {
    let (tcp, udp) = protocols(protocol);
    let wanted = |over_udp: bool| SERVICES.iter().find(|s| if over_udp { s.3 } else { s.2 } && find(s.0, s.1)).map(|s| (s, over_udp));
    let found = tcp.then(|| wanted(false)).flatten().or_else(|| udp.then(|| wanted(true)).flatten());
    let (&(name, port, ..), over_udp) = found.ok_or(WSANO_DATA)?;
    let aliases = SERVICE_ALIASES.iter().filter(|a| a.1 == name).map(|a| a.0.as_bytes().to_vec()).collect();
    Ok(Named { name: name.as_bytes().to_vec(), aliases, what: What::Service(if over_udp { b"udp" } else { b"tcp" }, port) })
}

fn service_by_name(name: Option<&[u8]>, protocol: Option<&[u8]>) -> Result<Named, i32> {
    let name = name.ok_or(wsa::WSAEINVAL)?;
    let same = |s: &str| s.as_bytes().eq_ignore_ascii_case(name);
    service(|n, _| same(n) || SERVICE_ALIASES.iter().any(|a| a.1 == n && same(a.0)), protocol)
}

/// `port` in the network's byte order.
fn service_by_port(port: i32, protocol: Option<&[u8]>) -> Result<Named, i32> {
    service(|_, p| p == (port as u16).swap_bytes(), protocol)
}

fn protocol(is: impl Fn(&(u8, &str, &str)) -> bool) -> Result<Named, i32> {
    let &(number, name, alias) = PROTOCOLS.iter().find(|p| is(p)).ok_or(WSANO_DATA)?;
    Ok(Named { name: name.as_bytes().to_vec(), aliases: alloc::vec![alias.as_bytes().to_vec()], what: What::Protocol(number) })
}

fn protocol_by_name(name: Option<&[u8]>) -> Result<Named, i32> {
    let name = name.ok_or(wsa::WSAEINVAL)?;
    protocol(|p| p.1.as_bytes().eq_ignore_ascii_case(name))
}

/// The entry as the calling thread's, until its next such call.
fn give(find: impl FnOnce() -> Result<Named, i32>) -> *mut u8 {
    done(started().and_then(|()| {
        let p = find()?.block();
        if p.is_null() {
            return Err(wsa::WSAENOBUFS);
        }
        if let Ok(d) = super::thread_data() {
            // SAFETY: the running thread's own block.
            resolver::free_block(core::mem::replace(unsafe { &mut (*d).entry }, p));
        }
        Ok(p)
    }))
}

/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn getservbyname(name: *const u8, proto: *const u8) -> *mut u8 {
    // SAFETY: the caller's strings.
    give(|| unsafe { service_by_name(cstr(name), cstr(proto)) })
}

/// # Safety
/// `proto` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn getservbyport(port: i32, proto: *const u8) -> *mut u8 {
    // SAFETY: the caller's string.
    give(|| service_by_port(port, unsafe { cstr(proto) }))
}

/// # Safety
/// `name` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn getprotobyname(name: *const u8) -> *mut u8 {
    // SAFETY: the caller's string.
    give(|| protocol_by_name(unsafe { cstr(name) }))
}

#[unsafe(no_mangle)]
pub extern "system" fn getprotobynumber(number: i32) -> *mut u8 {
    give(|| protocol(|p| i32::from(p.0) == number))
}

// ------------------------------------------------------- by a message ----

/// The tasks under way, a bit each: a cancelled one loses its bit and says
/// nothing. (More than these at once are refused with WSAEWOULDBLOCK.)
static TASKS: AtomicU64 = AtomicU64::new(0);

struct Task {
    /// Its bit; its handle is one more.
    bit: u32,
    window: usize,
    message: u32,
    buffer: usize,
    size: usize,
    find: Box<dyn FnOnce() -> Result<Named, i32>>,
}

/// Takes the task out of the table; false if it was cancelled.
fn take(bit: u32) -> bool {
    TASKS.fetch_and(!(1 << bit), Ordering::AcqRel) & 1 << bit != 0
}

extern "system" fn work(task: usize) -> u32 {
    // SAFETY: the box that `begin` gave this thread.
    let t = unsafe { Box::from_raw(task as *mut Task) };
    let found = (t.find)();
    if !take(t.bit) {
        return 0;
    }
    let (error, size) = match found {
        Err(e) => (e, 0),
        Ok(entry) => {
            let image = entry.image(t.buffer);
            if image.len() > t.size {
                (wsa::WSAENOBUFS, image.len())
            } else {
                // SAFETY: the program's buffer, its own until the message
                // comes, and large enough.
                unsafe { core::ptr::copy_nonoverlapping(image.as_ptr(), t.buffer as *mut u8, image.len()) };
                (0, image.len())
            }
        }
    };
    let what = (error as u32 as usize) << 16 | size.min(0xFFFF);
    super::asyncsel::post(t.window, t.message, t.bit as usize + 1, what as isize);
    0
}

/// Starts a task that finds `find` and tells the window; its handle, or 0.
fn begin(window: usize, message: u32, buffer: *mut u8, size: i32, find: impl FnOnce() -> Result<Named, i32> + 'static) -> usize {
    let started = started().and_then(|()| {
        if buffer.is_null() {
            return Err(wsa::WSAEINVAL);
        }
        let taken = TASKS.try_update(Ordering::AcqRel, Ordering::Acquire, |t| (t != u64::MAX).then(|| t | t + 1));
        let bit = taken.map_err(|_| wsa::WSAEWOULDBLOCK)?.trailing_ones();
        let task = Box::into_raw(Box::new(Task { bit, window, message, buffer: buffer as usize, size: size.max(0) as usize, find: Box::new(find) }));
        // SAFETY: the thread's entry point, which takes the box.
        let thread = unsafe { CreateThread(0, 0, work as *const () as usize, task as usize, 0, core::ptr::null_mut()) };
        if thread == 0 {
            take(bit);
            // SAFETY: the box, which no thread has.
            drop(unsafe { Box::from_raw(task) });
            return Err(wsa::WSAENOBUFS);
        }
        // SAFETY: our handle; the thread runs on.
        unsafe { CloseHandle(thread) };
        Ok(bit as usize + 1)
    });
    started.unwrap_or_else(|e| {
        super::set_error(e);
        0
    })
}

/// A copy of the caller's string, for the task.
///
/// # Safety
/// `s` is null or NUL-terminated.
unsafe fn own(s: *const u8) -> Option<Vec<u8>> {
    // SAFETY: the caller's string.
    unsafe { cstr(s) }.map(<[u8]>::to_vec)
}

/// # Safety
/// `name` is NUL-terminated; `buf` has `len` bytes until the message comes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAAsyncGetHostByName(hwnd: usize, msg: u32, name: *const u8, buf: *mut u8, len: i32) -> usize {
    // SAFETY: the caller's string.
    let name = unsafe { own(name) };
    begin(hwnd, msg, buf, len, move || resolver::host_by_name(name.as_deref()))
}

/// # Safety
/// `addr` has `alen` bytes; `buf` has `len` bytes until the message comes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAAsyncGetHostByAddr(hwnd: usize, msg: u32, addr: *const u8, alen: i32, kind: i32, buf: *mut u8, len: i32) -> usize {
    // SAFETY: the caller's address.
    let address = unsafe { resolver::address(addr, alen, kind) };
    begin(hwnd, msg, buf, len, move || resolver::host_by_address(address?))
}

/// # Safety
/// The strings are null or NUL-terminated; `buf` as above.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAAsyncGetServByName(hwnd: usize, msg: u32, name: *const u8, proto: *const u8, buf: *mut u8, len: i32) -> usize {
    // SAFETY: the caller's strings.
    let (name, proto) = unsafe { (own(name), own(proto)) };
    begin(hwnd, msg, buf, len, move || service_by_name(name.as_deref(), proto.as_deref()))
}

/// # Safety
/// `proto` is null or NUL-terminated; `buf` as above.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAAsyncGetServByPort(hwnd: usize, msg: u32, port: i32, proto: *const u8, buf: *mut u8, len: i32) -> usize {
    // SAFETY: the caller's string.
    let proto = unsafe { own(proto) };
    begin(hwnd, msg, buf, len, move || service_by_port(port, proto.as_deref()))
}

/// # Safety
/// `name` is null or NUL-terminated; `buf` as above.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAAsyncGetProtoByName(hwnd: usize, msg: u32, name: *const u8, buf: *mut u8, len: i32) -> usize {
    // SAFETY: the caller's string.
    let name = unsafe { own(name) };
    begin(hwnd, msg, buf, len, move || protocol_by_name(name.as_deref()))
}

/// # Safety
/// `buf` as above.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAAsyncGetProtoByNumber(hwnd: usize, msg: u32, number: i32, buf: *mut u8, len: i32) -> usize {
    begin(hwnd, msg, buf, len, move || protocol(|p| i32::from(p.0) == number))
}

#[unsafe(no_mangle)]
pub extern "system" fn WSACancelAsyncRequest(task: usize) -> i32 {
    if let Err(e) = started() {
        return fail(e);
    }
    if (1..=64).contains(&task) && take(task as u32 - 1) { 0 } else { fail(wsa::WSAEINVAL) }
}

// ----------------------------------------------- Winsock 1.1's hooks ----

/// Blocking calls block: Winsock 2 has no hooks that run meanwhile.
#[unsafe(no_mangle)]
pub extern "system" fn WSAIsBlocking() -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn WSASetBlockingHook(_hook: usize) -> usize {
    super::set_error(wsa::WSAEOPNOTSUPP);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn WSAUnhookBlockingHook() -> i32 {
    fail(wsa::WSAEOPNOTSUPP)
}

#[unsafe(no_mangle)]
pub extern "system" fn WSACancelBlockingCall() -> i32 {
    fail(wsa::WSAEOPNOTSUPP)
}
