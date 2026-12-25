//! OpOS's ws2_32.dll (Phase 6 piece 5): Winsock 2's Berkeley calls on the
//! kernel's sockets. A SOCKET is an NT handle to a file object on
//! `\Device\Afd\Endpoint` (see `opos_winabi::afd` and the kernel's
//! `net::afd`); every call here is `NtDeviceIoControlFile` with one of
//! OpOS's own control codes, so the handle also works with CloseHandle,
//! DuplicateHandle, inheritance, waits, ReadFile/WriteFile and completion
//! ports.
//!
//! * [`conv`]: byte order and address text (no WSAStartup needed).
//! * [`opts`]: getsockopt and setsockopt: Winsock's levels, names and
//!   lengths onto the kernel's options.
//! * [`database`]: services and protocols, answers by window message, on
//!   the structures of [`entries`]; [`addrtext`]: socket addresses as text.
//! * [`select`]: `select` and `__WSAFDIsSet` on the kernel's POLL.
//! * Here: WSAStartup and WSACleanup, the error (the thread's last error,
//!   as on Windows), and the calls on sockets.
//!
//! Piece 6 (Winsock's asynchronous calls) is in files of its own:
//!
//! * [`overlapped`]: WSASocket, WSARecv, WSASend and the rest of the
//!   overlapped calls, WSAGetOverlappedResult, Winsock's events;
//! * [`events`]: WSAEventSelect and WSAEnumNetworkEvents (the kernel
//!   records the events);
//! * [`asyncsel`]: WSAAsyncSelect, whose messages a helper thread posts;
//! * [`poll`]: WSAPoll;
//! * [`ioctl`]: WSAIoctl, WSADuplicateSocket and WSAEnumProtocols
//!   (mswsock.dll holds the extension functions).
//!
//! Blocking: the kernel's sockets never block in a system call. A call
//! whose request is left pending waits here on the thread's event (one
//! for each thread, in the [`ThreadData`] the TEB's WinSockData points
//! at), for SO_RCVTIMEO or
//! SO_SNDTIMEO when they are set (then cancels the request and fails with
//! WSAETIMEDOUT, as Windows does). A blocking call whose socket is closed
//! by another thread ends with WSAECONNABORTED (a receive) or WSAEINTR (an
//! accept, a select), as measured.
//!
//! The exports and their ordinals (Windows's) are listed in build.rs,
//! which pieces 6, 7 and 8 extend. What Windows does is measured by
//! `win/tests/c/sock*.c`; where it decides something it is noted.

#![no_std]

extern crate alloc;

mod addrtext;
mod asyncsel;
mod conv;
mod database;
mod entries;
mod events;
mod ioctl;
mod opts;
mod overlapped;
mod poll;
mod resolver;
mod select;

use core::arch::asm;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_dllmem as _;
use opos_dllrt as _;
use opos_winabi::afd::{self as abi, status as st, wsa};
use opos_winabi::teb as T;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreateFile(out: *mut usize, access: u32, oa: *const ObjectAttributes, iosb: *mut [u64; 2], size: usize, attributes: u32, share: u32, disposition: u32, options: u32, ea: *const u8, ea_len: u32) -> i32;
    fn NtDeviceIoControlFile(h: usize, event: usize, apc: usize, ctx: usize, iosb: *mut [u64; 2], code: u32, inp: *const u8, in_len: u32, out: *mut u8, out_len: u32) -> i32;
    fn NtWaitForSingleObject(h: usize, alertable: u8, timeout: *const i64) -> i32;
    fn NtCancelIoFileEx(h: usize, request: *mut [u64; 2], iosb: *mut [u64; 2]) -> i32;
    fn NtCreateEvent(out: *mut usize, access: u32, oa: usize, kind: u32, initial: u8) -> i32;
    fn NtClose(h: usize) -> i32;
    fn NtQueueApcThread(thread: usize, routine: usize, a1: usize, a2: usize, a3: usize) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateEventW(sa: usize, manual: i32, initial: i32, name: usize) -> usize;
    fn SetEvent(h: usize) -> i32;
    fn ResetEvent(h: usize) -> i32;
    fn CloseHandle(h: usize) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn WaitForMultipleObjectsEx(n: u32, h: *const usize, all: i32, ms: u32, alertable: i32) -> u32;
    fn LoadLibraryW(name: *const u16) -> usize;
    fn GetProcAddress(m: usize, name: *const u8) -> usize;
    fn CreateThread(sa: usize, stack: usize, start: usize, arg: usize, flags: u32, id: *mut u32) -> usize;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> usize;
    fn GetCurrentProcess() -> usize;
    fn GetCurrentThread() -> usize;
    fn DuplicateHandle(from: usize, h: usize, to: usize, out: *mut usize, access: u32, inherit: i32, options: u32) -> i32;
    fn SwitchToThread() -> i32;
    fn Sleep(ms: u32);
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    max: u16,
    buffer: *const u16,
}

#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root: usize,
    name: *const UnicodeString,
    attributes: u32,
    sd: usize,
    qos: usize,
}

pub const SOCKET_ERROR: i32 = -1;
pub const INVALID_SOCKET: usize = usize::MAX;
const STATUS_PENDING: i32 = 0x103;
const STATUS_TIMEOUT: i32 = 0x102;

/// The DLL entry point: a thread that ends frees its [`ThreadData`].
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, reason: u32, _reserved: usize) -> i32 {
    const DLL_THREAD_DETACH: u32 = 3;
    if reason == DLL_THREAD_DETACH {
        let p = teb_get(T::WINSOCK_DATA) as *mut ThreadData;
        if !p.is_null() {
            teb_set(T::WINSOCK_DATA, 0);
            // SAFETY: the thread's own block, which nothing else uses: its
            // events and the hostent it was last given go with it.
            unsafe {
                let d = p.read();
                for e in [d.event, d.quick] {
                    if e != 0 {
                        NtClose(e);
                    }
                }
                resolver::free_block(d.hostent);
                resolver::free_block(d.entry);
                resolver::free_block(p.cast());
            }
        }
    }
    1
}

/// What ws2_32 keeps for each thread (the TEB's WinSockData points at it;
/// made on first use, freed when the thread ends).
#[repr(C)]
pub(crate) struct ThreadData {
    /// The event blocking calls wait on.
    event: usize,
    /// The event of the calls done at once ([`quick`]): with no event the
    /// kernel would signal the socket's handle, and the blocking calls'
    /// event may be what a pending request of the thread signals.
    quick: usize,
    /// The hostent gethostbyname or gethostbyaddr last gave the thread
    /// (it lasts until the thread's next call, as on Windows).
    pub hostent: *mut u8,
    /// The same of getservbyname and its kin.
    pub entry: *mut u8,
}

/// The running thread's [`ThreadData`], made if it has none.
pub(crate) fn thread_data() -> Result<*mut ThreadData, i32> {
    let p = teb_get(T::WINSOCK_DATA) as *mut ThreadData;
    if !p.is_null() {
        return Ok(p);
    }
    let p = resolver::block(core::mem::size_of::<ThreadData>()) as *mut ThreadData;
    if p.is_null() {
        return Err(st::INSUFFICIENT_RESOURCES);
    }
    teb_set(T::WINSOCK_DATA, p as usize);
    Ok(p)
}

/// The thread's event in `slot` of its [`ThreadData`], made if need be.
fn thread_event(slot: fn(&mut ThreadData) -> &mut usize) -> Result<usize, i32> {
    // SAFETY: the running thread's own block.
    let e = slot(unsafe { &mut *thread_data()? });
    if *e == 0 {
        let mut h = 0;
        // SAFETY: a new notification event, not signaled.
        if unsafe { NtCreateEvent(&mut h, 0x1F_0003, 0, 0, 0) } < 0 {
            return Err(st::INSUFFICIENT_RESOURCES);
        }
        *e = h;
    }
    Ok(*e)
}

fn teb() -> *mut u8 {
    let teb: *mut u8;
    // SAFETY: GS points at the TEB in user mode.
    unsafe { asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly, preserves_flags)) };
    teb
}

fn teb_get(at: usize) -> usize {
    // SAFETY: a field of the running thread's TEB.
    unsafe { (teb().add(at) as *const usize).read() }
}

fn teb_set(at: usize, v: usize) {
    // SAFETY: as above.
    unsafe { (teb().add(at) as *mut usize).write(v) }
}

/// Sets the thread's last error (WSAGetLastError is GetLastError).
pub fn set_error(e: i32) {
    // SAFETY: the TEB's LastErrorValue.
    unsafe { (teb().add(T::LAST_ERROR_VALUE) as *mut u32).write(e as u32) }
}

#[unsafe(no_mangle)]
pub extern "system" fn WSAGetLastError() -> i32 {
    // SAFETY: as above.
    unsafe { (teb().add(T::LAST_ERROR_VALUE) as *const u32).read() as i32 }
}

#[unsafe(no_mangle)]
pub extern "system" fn WSASetLastError(e: i32) {
    set_error(e);
}

/// What a call returns when it fails with `e`.
fn fail<T: Failure>(e: i32) -> T {
    set_error(e);
    T::FAILED
}

trait Failure {
    const FAILED: Self;
}

impl Failure for i32 {
    const FAILED: i32 = SOCKET_ERROR;
}

impl Failure for usize {
    const FAILED: usize = INVALID_SOCKET;
}

/// Ends an exported call: the value, or the error set and the failure
/// value.
fn done<T: Failure>(r: Result<T, i32>) -> T {
    r.unwrap_or_else(fail)
}

// ------------------------------------------------------------ startup ----

/// WSAStartup calls not yet matched by WSACleanup.
static STARTED: AtomicU32 = AtomicU32::new(0);

/// Fails with WSANOTINITIALISED before WSAStartup.
fn started() -> Result<(), i32> {
    if STARTED.load(Ordering::Acquire) == 0 { Err(wsa::WSANOTINITIALISED) } else { Ok(()) }
}

/// WSADATA on x64.
#[repr(C)]
pub struct WsaData {
    version: u16,
    high_version: u16,
    max_sockets: u16,
    max_udp_dg: u16,
    vendor_info: usize,
    description: [u8; 257],
    system_status: [u8; 129],
}

/// Measured: major version 0 is refused (but WSADATA is filled for 2.2);
/// 1.x gives 1.0 or 1.1 with Winsock 1's limits; 2.x and later give at
/// most 2.2, with no limits.
///
/// # Safety
/// `data` is NULL or writable for a WSADATA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAStartup(requested: u16, data: *mut WsaData) -> i32 {
    if data.is_null() {
        return wsa::WSAEFAULT;
    }
    let (major, minor) = (requested & 0xFF, requested >> 8);
    let version = match major {
        0 => 0x0202,
        1 => (minor.min(1) << 8) | 1,
        2 => (minor.min(2) << 8) | 2,
        _ => 0x0202,
    };
    let mut d = WsaData { version, high_version: 0x0202, max_sockets: 0, max_udp_dg: 0, vendor_info: 0, description: [0; 257], system_status: [0; 129] };
    if major == 1 {
        d.max_sockets = 32767;
        d.max_udp_dg = 65467;
    }
    d.description[..11].copy_from_slice(b"WinSock 2.0");
    d.system_status[..7].copy_from_slice(b"Running");
    // SAFETY: the caller's WSADATA.
    unsafe { data.write(d) };
    if major == 0 {
        return wsa::WSAVERNOTSUPPORTED;
    }
    STARTED.fetch_add(1, Ordering::AcqRel);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn WSACleanup() -> i32 {
    match STARTED.try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1)) {
        Ok(_) => 0,
        Err(_) => fail(wsa::WSANOTINITIALISED),
    }
}

// --------------------------------------------------------- the kernel ----

/// The running thread's event for blocking calls.
fn event() -> Result<usize, i32> {
    thread_event(|d| &mut d.event)
}

/// How a call waits for a request left pending.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wait {
    /// Until it completes.
    Forever,
    /// For SO_RCVTIMEO, if set.
    Recv,
    /// For SO_SNDTIMEO, if set.
    Send,
    /// For this many milliseconds (select).
    Ms(u64),
}

/// A control code on `s` that completes in the call (an option, a name),
/// on the thread's event for such calls: with none the kernel would signal
/// the socket's handle when it completes, which a request pending without
/// an event of its own waits for (measured: Windows leaves it unsignaled);
/// and a request the thread has pending keeps the signal of its event.
fn quick(s: usize, code: u32, inp: &[u8], out: &mut [u8]) -> Result<u64, i32> {
    let ev = thread_event(|d| &mut d.quick)?;
    let mut iosb = [0u64; 2];
    // SAFETY: our buffers, of the lengths given.
    let mut r = unsafe { NtDeviceIoControlFile(s, ev, 0, 0, &mut iosb, code, inp.as_ptr(), inp.len() as u32, out.as_mut_ptr(), out.len() as u32) };
    if r == STATUS_PENDING {
        // Not expected of these codes; the status block lives until then.
        // SAFETY: our event, set once the status block is written.
        unsafe {
            NtWaitForSingleObject(ev, 0, core::ptr::null());
            r = core::ptr::read_volatile(&iosb[0]) as u32 as i32;
        }
    }
    // SAFETY: written by the kernel.
    if r < 0 { Err(r) } else { Ok(unsafe { core::ptr::read_volatile(&iosb[1]) }) }
}

/// A kernel option of `s`.
fn get(s: usize, option: u32) -> Result<i32, i32> {
    let mut v = [0u8; 4];
    quick(s, abi::GET_OPTION, &option.to_le_bytes(), &mut v)?;
    Ok(i32::from_le_bytes(v))
}

fn put(s: usize, option: u32, value: i32) -> Result<(), i32> {
    let mut r = [0u8; 8];
    r[..4].copy_from_slice(&option.to_le_bytes());
    r[4..].copy_from_slice(&value.to_le_bytes());
    quick(s, abi::SET_OPTION, &r, &mut []).map(|_| ())
}

/// A control code on `s` that may be left pending: the status and
/// information it ends with.
///
/// # Safety
/// `inp` and `out` are readable and writable for their lengths (or the
/// kernel's check of them is what the caller wants).
unsafe fn call(s: usize, code: u32, inp: *const u8, in_len: usize, out: *mut u8, out_len: usize, wait: Wait) -> (i32, u64) {
    let ev = match event() {
        Ok(e) => e,
        Err(e) => return (e, 0),
    };
    let mut iosb = [0u64; 2];
    // SAFETY: the caller's buffers; the status block lives until the
    // request has completed (we wait for it below).
    let r = unsafe { NtDeviceIoControlFile(s, ev, 0, 0, &mut iosb, code, inp, in_len as u32, out, out_len as u32) };
    if r != STATUS_PENDING {
        // SAFETY: written by the call unless it failed (a warning, such as
        // a datagram cut short, has its count too).
        return (r, if (r as u32) >> 30 != 3 { unsafe { core::ptr::read_volatile(&iosb[1]) } } else { 0 });
    }
    let ms: i64 = match wait {
        Wait::Forever => 0,
        Wait::Recv => i64::from(get(s, abi::OPT_RCVTIMEO).unwrap_or(0)),
        Wait::Send => i64::from(get(s, abi::OPT_SNDTIMEO).unwrap_or(0)),
        Wait::Ms(ms) => ms as i64,
    };
    let mut timed_out = false;
    if ms > 0 {
        let timeout = -ms * 10_000;
        // SAFETY: our event.
        if unsafe { NtWaitForSingleObject(ev, 0, &timeout) } == STATUS_TIMEOUT {
            let mut i2 = [0u64; 2];
            // SAFETY: the request is ours; then it completes (cancelled,
            // or done meanwhile).
            unsafe {
                NtCancelIoFileEx(s, &mut iosb, &mut i2);
                NtWaitForSingleObject(ev, 0, core::ptr::null());
            }
            timed_out = true;
        }
    } else {
        // SAFETY: our event.
        unsafe { NtWaitForSingleObject(ev, 0, core::ptr::null()) };
    }
    // SAFETY: written before the event was set.
    let (status, info) = unsafe { (core::ptr::read_volatile(&iosb[0]) as u32 as i32, core::ptr::read_volatile(&iosb[1])) };
    if timed_out && status == st::CANCELLED && matches!(wait, Wait::Recv | Wait::Send) {
        return (st::IO_TIMEOUT, 0);
    }
    (status, info)
}

/// The Winsock error for a status.
fn wsa_of(status: i32) -> i32 {
    abi::wsa_error(status)
}

/// A call's result: its information, or its error.
fn check((status, info): (i32, u64)) -> Result<u64, i32> {
    if status < 0 { Err(wsa_of(status)) } else { Ok(info) }
}

// ----------------------------------------------------------- sockets ----

const AF_UNSPEC: i32 = 0;
const AF_INET: i32 = 2;
const AF_INET6: i32 = 23;
const SOCK_STREAM: i32 = 1;
const SOCK_DGRAM: i32 = 2;
const IPPROTO_TCP: i32 = 6;
const IPPROTO_UDP: i32 = 17;

/// The kind of socket `socket()` makes (measured: type 0 takes the
/// protocol's; a protocol of another type, or unknown, is
/// WSAEPROTONOSUPPORT; an unknown type WSAESOCKTNOSUPPORT; AF_UNSPEC with
/// no protocol WSAEINVAL; any other family but AF_INET and AF_INET6
/// WSAEAFNOSUPPORT).
fn kind_of(af: i32, kind: i32, protocol: i32) -> Result<(i32, i32), i32> {
    match af {
        AF_INET | AF_INET6 => {}
        AF_UNSPEC if protocol == 0 => return Err(wsa::WSAEINVAL),
        AF_UNSPEC => {}
        _ => return Err(wsa::WSAEAFNOSUPPORT),
    }
    match (kind, protocol) {
        (SOCK_STREAM | 0, 0 | IPPROTO_TCP) => Ok((SOCK_STREAM, IPPROTO_TCP)),
        (SOCK_DGRAM | 0, 0 | IPPROTO_UDP) => Ok((SOCK_DGRAM, IPPROTO_UDP)),
        (SOCK_STREAM | SOCK_DGRAM | 0, _) => Err(wsa::WSAEPROTONOSUPPORT),
        _ => Err(wsa::WSAESOCKTNOSUPPORT),
    }
}

fn open(af: i32, kind: i32, protocol: i32) -> Result<usize, i32> {
    open_with(af, kind, protocol, true, true)
}

/// A new socket: `overlapped` (Winsock's sockets are, unless WSASocket
/// is asked otherwise: then its I/O is synchronous), `inherit`able.
fn open_with(af: i32, kind: i32, protocol: i32, overlapped: bool, inherit: bool) -> Result<usize, i32> {
    started()?;
    let (kind, protocol) = kind_of(af, kind, protocol)?;
    // FILE_FULL_EA_INFORMATION: one entry, the open packet.
    let name = abi::EA_NAME;
    let mut ea = [0u8; 64];
    ea[5] = name.len() as u8;
    ea[6..8].copy_from_slice(&16u16.to_le_bytes());
    ea[8..8 + name.len()].copy_from_slice(name);
    let v = 9 + name.len();
    // AF_UNSPEC with a protocol makes an IPv4 socket.
    let family = if af == AF_INET6 { AF_INET6 } else { AF_INET };
    ea[v..v + 4].copy_from_slice(&family.to_le_bytes());
    ea[v + 4..v + 8].copy_from_slice(&kind.to_le_bytes());
    ea[v + 8..v + 12].copy_from_slice(&protocol.to_le_bytes());
    let path: [u16; 20] = {
        let mut p = [0u16; 20];
        for (k, c) in abi::ENDPOINT.bytes().enumerate() {
            p[k] = u16::from(c);
        }
        p
    };
    let us = UnicodeString { length: 40, max: 40, buffer: path.as_ptr() };
    // OBJ_INHERIT | OBJ_CASE_INSENSITIVE: a socket's handle is inheritable
    // (measured).
    let oa = ObjectAttributes { length: 48, root: 0, name: &us, attributes: if inherit { 0x42 } else { 0x40 }, sd: 0, qos: 0 };
    let mut h = 0;
    let mut iosb = [0u64; 2];
    // SAFETY: our structures; GENERIC_READ | GENERIC_WRITE | SYNCHRONIZE,
    // shared, FILE_OPEN_IF, asynchronous (overlapped) I/O or
    // FILE_SYNCHRONOUS_IO_NONALERT.
    let options = if overlapped { 0 } else { 0x20 };
    let s = unsafe { NtCreateFile(&mut h, 0xC010_0000, &oa, &mut iosb, 0, 0, 3, 3, options, ea.as_ptr(), (v + 16) as u32) };
    if s < 0 {
        return Err(if s == st::INSUFFICIENT_RESOURCES { wsa::WSAENOBUFS } else { wsa_of(s) });
    }
    Ok(h)
}

#[unsafe(no_mangle)]
pub extern "system" fn socket(af: i32, kind: i32, protocol: i32) -> usize {
    done(open(af, kind, protocol))
}

#[unsafe(no_mangle)]
pub extern "system" fn closesocket(s: usize) -> i32 {
    done((|| {
        started()?;
        // A handle that is not a socket is refused and left open
        // (measured).
        check(unsafe { call(s, abi::CLOSE, core::ptr::null(), 0, core::ptr::null_mut(), 0, Wait::Forever) })?;
        asyncsel::forget(s);
        // SAFETY: the caller's socket.
        unsafe { NtClose(s) };
        Ok(0)
    })())
}

/// The address at `name` for bind, connect and sendto: at least
/// SOCKADDR_IN's 16 bytes (measured: WSAEFAULT); its family, and
/// SOCKADDR_IN6's 28 bytes on an AF_INET6 socket, are checked by the
/// kernel (STATUS_BUFFER_TOO_SMALL: WSAEFAULT).
fn address_len(name: *const u8, len: i32) -> Result<usize, i32> {
    if name.is_null() || len < abi::SOCKADDR_IN as i32 {
        return Err(wsa::WSAEFAULT);
    }
    Ok((len as usize).min(abi::MAX_ADDRESS))
}

/// # Safety
/// `name` is NULL or readable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn bind(s: usize, name: *const u8, len: i32) -> i32 {
    done((|| {
        started()?;
        let n = address_len(name, len)?;
        let mut out = [0u8; abi::SOCKADDR_IN6];
        // SAFETY: the caller's address.
        check(unsafe { call(s, abi::BIND, name, n, out.as_mut_ptr(), out.len(), Wait::Forever) })?;
        Ok(0)
    })())
}

/// # Safety
/// `name` is NULL or readable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn connect(s: usize, name: *const u8, len: i32) -> i32 {
    done((|| {
        started()?;
        let n = address_len(name, len)?;
        // SAFETY: the caller's address.
        check(unsafe { call(s, abi::CONNECT, name, n, core::ptr::null_mut(), 0, Wait::Forever) })?;
        Ok(0)
    })())
}

#[unsafe(no_mangle)]
pub extern "system" fn listen(s: usize, backlog: i32) -> i32 {
    done((|| {
        started()?;
        let b = (backlog.max(0) as u32).to_le_bytes();
        check(unsafe { call(s, abi::LISTEN, b.as_ptr(), 4, core::ptr::null_mut(), 0, Wait::Forever) })?;
        Ok(0)
    })())
}

/// # Safety
/// `addr` and `len` are NULL or writable (`addr` for `*len` bytes).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn accept(s: usize, addr: *mut u8, len: *mut i32) -> usize {
    done((|| {
        started()?;
        // SAFETY: the caller's length.
        let have = if len.is_null() { None } else { Some(unsafe { *len }) };
        // The socket's address length, when the buffer may be short of it.
        let need = match have {
            Some(n) if n < abi::SOCKADDR_IN6 as i32 => abi::address_len(info(s)?.family) as i32,
            _ => abi::SOCKADDR_IN as i32,
        };
        if have.is_some_and(|n| n < need) {
            return Err(wsa::WSAEFAULT);
        }
        let mut reply = [0u8; core::mem::size_of::<abi::AcceptReply>()];
        let r = check(unsafe { call(s, abi::ACCEPT, core::ptr::null(), 0, reply.as_mut_ptr(), reply.len(), Wait::Forever) });
        // An accept re-enables FD_ACCEPT (WSAAsyncSelect).
        asyncsel::reenable(s, abi::FD_ACCEPT);
        r?;
        let h = u64::from_le_bytes(reply[..8].try_into().unwrap_or([0; 8])) as usize;
        asyncsel::inherit(s, h);
        if !addr.is_null() && !len.is_null() {
            let n = abi::address_len(i32::from(u16::from_le_bytes([reply[8], reply[9]])));
            // SAFETY: the caller's buffer of `*len` bytes, at least the
            // socket's address length.
            unsafe {
                core::ptr::copy_nonoverlapping(reply[8..].as_ptr(), addr, n);
                *len = n as i32;
            }
        }
        Ok(h)
    })())
}

/// Refuses flags of the caller's that are the kernel's own bits of a
/// transfer (measured: Windows refuses every flag it does not know with
/// WSAEOPNOTSUPP; the kernel does so for the rest).
pub(crate) fn caller_flags(flags: u32) -> Result<u32, i32> {
    if flags & (abi::XFER_VECTOR | abi::XFER_OVERLAPPED) != 0 { Err(wsa::WSAEOPNOTSUPP) } else { Ok(flags) }
}

/// A RECV or SEND.
fn transfer(s: usize, code: u32, flags: i32, buf: usize, len: i32, addr: usize, addr_len: u32, addr_len_ptr: usize) -> Result<i32, i32> {
    started()?;
    let flags = caller_flags(flags as u32)?;
    if len < 0 {
        return Err(wsa::WSAEFAULT);
    }
    let mut t = [0u8; 40];
    t[0..4].copy_from_slice(&flags.to_le_bytes());
    t[4..8].copy_from_slice(&addr_len.to_le_bytes());
    t[8..16].copy_from_slice(&(buf as u64).to_le_bytes());
    t[16..24].copy_from_slice(&(len as u64).to_le_bytes());
    t[24..32].copy_from_slice(&(addr as u64).to_le_bytes());
    t[32..40].copy_from_slice(&(addr_len_ptr as u64).to_le_bytes());
    let wait = if code == abi::RECV { Wait::Recv } else { Wait::Send };
    let r = check(unsafe { call(s, code, t.as_ptr(), 40, core::ptr::null_mut(), 0, wait) });
    reenable_after(s, code, &r);
    Ok(r? as i32)
}

/// WSAAsyncSelect's re-enabling calls: a receive re-enables FD_READ (and
/// FD_OOB), a send that would block FD_WRITE.
fn reenable_after(s: usize, code: u32, r: &Result<u64, i32>) {
    if code == abi::RECV {
        asyncsel::reenable(s, abi::FD_READ | abi::FD_OOB);
    } else if *r == Err(wsa::WSAEWOULDBLOCK) {
        asyncsel::reenable(s, abi::FD_WRITE);
    }
}

/// # Safety
/// `buf` is readable for `len` bytes (or the kernel's check of it is what
/// the caller wants).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn send(s: usize, buf: *const u8, len: i32, flags: i32) -> i32 {
    done(transfer(s, abi::SEND, flags, buf as usize, len, 0, 0, 0))
}

/// # Safety
/// As for [`send`]; `to` is NULL or readable for `to_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn sendto(s: usize, buf: *const u8, len: i32, flags: i32, to: *const u8, to_len: i32) -> i32 {
    done((|| {
        let n = if to.is_null() { 0 } else { address_len(to, to_len)? };
        transfer(s, abi::SEND, flags, buf as usize, len, to as usize, n as u32, 0)
    })())
}

/// # Safety
/// `buf` is writable for `len` bytes (or the kernel's check of it is what
/// the caller wants).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn recv(s: usize, buf: *mut u8, len: i32, flags: i32) -> i32 {
    done(transfer(s, abi::RECV, flags, buf as usize, len, 0, 0, 0))
}

/// Measured: an address without its length, a length without the
/// address or a length under 16 is WSAEFAULT, and nothing is taken (under
/// 28 on an AF_INET6 socket: the kernel's STATUS_BUFFER_TOO_SMALL).
///
/// # Safety
/// As for [`recv`]; `from` and `from_len` are NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn recvfrom(s: usize, buf: *mut u8, len: i32, flags: i32, from: *mut u8, from_len: *mut i32) -> i32 {
    done((|| {
        started()?;
        if from.is_null() != from_len.is_null() || (!from_len.is_null() && unsafe { *from_len } < abi::SOCKADDR_IN as i32) {
            return Err(wsa::WSAEFAULT);
        }
        transfer(s, abi::RECV, flags, buf as usize, len, from as usize, 0, from_len as usize)
    })())
}

#[unsafe(no_mangle)]
pub extern "system" fn shutdown(s: usize, how: i32) -> i32 {
    done((|| {
        started()?;
        let b = (how as u32).to_le_bytes();
        check(unsafe { call(s, abi::SHUTDOWN, b.as_ptr(), 4, core::ptr::null_mut(), 0, Wait::Forever) })?;
        Ok(0)
    })())
}

/// Ends the sending side; data to go with it is not supported (nor by
/// TCP).
#[unsafe(no_mangle)]
pub extern "system" fn WSASendDisconnect(s: usize, _data: usize) -> i32 {
    const SD_SEND: i32 = 1;
    shutdown(s, SD_SEND)
}

#[unsafe(no_mangle)]
pub extern "system" fn WSARecvDisconnect(s: usize, _data: usize) -> i32 {
    const SD_RECEIVE: i32 = 0;
    shutdown(s, SD_RECEIVE)
}

/// GET_NAME or GET_PEER into the caller's buffer.
fn name_of(s: usize, code: u32, name: *mut u8, len: *mut i32) -> Result<i32, i32> {
    started()?;
    // SAFETY: the caller's length.
    if name.is_null() || len.is_null() || unsafe { *len } < abi::SOCKADDR_IN as i32 {
        return Err(wsa::WSAEFAULT);
    }
    let mut a = [0u8; abi::SOCKADDR_IN6];
    let n = quick(s, code, &[], &mut a).map_err(wsa_of)? as usize;
    // SAFETY: the caller's length.
    if n > a.len() || unsafe { *len } < n as i32 {
        return Err(wsa::WSAEFAULT);
    }
    // SAFETY: the caller's buffer of at least `n` bytes.
    unsafe {
        core::ptr::copy_nonoverlapping(a.as_ptr(), name, n);
        *len = n as i32;
    }
    Ok(0)
}

/// # Safety
/// `name` and `len` are NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn getsockname(s: usize, name: *mut u8, len: *mut i32) -> i32 {
    done(name_of(s, abi::GET_NAME, name, len))
}

/// # Safety
/// `name` and `len` are NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn getpeername(s: usize, name: *mut u8, len: *mut i32) -> i32 {
    done(name_of(s, abi::GET_PEER, name, len))
}

const FIONBIO: i32 = 0x8004_667Eu32 as i32;
const FIONREAD: i32 = 0x4004_667F;
const SIOCATMARK: i32 = 0x4004_7307;

/// # Safety
/// `arg` is NULL or a writable u_long.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ioctlsocket(s: usize, cmd: i32, arg: *mut u32) -> i32 {
    done((|| {
        started()?;
        // A handle that is not a socket first (measured: WSAENOTSOCK).
        info(s)?;
        if arg.is_null() {
            return Err(wsa::WSAEFAULT);
        }
        match cmd {
            // SAFETY: the caller's u_long.
            FIONBIO => put(s, abi::OPT_NONBLOCKING, i32::from(unsafe { *arg } != 0)).map_err(wsa_of)?,
            FIONREAD | SIOCATMARK => {
                let v = get(s, if cmd == FIONREAD { abi::OPT_READABLE } else { abi::OPT_ATMARK }).map_err(wsa_of)?;
                // SAFETY: as above.
                unsafe { *arg = v as u32 };
            }
            _ => return Err(wsa::WSAEOPNOTSUPP),
        }
        Ok(0)
    })())
}

/// What a socket is (and whether `s` is one: WSAENOTSOCK if not).
fn info(s: usize) -> Result<abi::Info, i32> {
    let mut b = [0u8; 16];
    quick(s, abi::INFO, &[], &mut b).map_err(wsa_of)?;
    let i = |k: usize| i32::from_le_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]);
    Ok(abi::Info { family: i(0), kind: i(4), protocol: i(8), state: i(12) as u32 })
}
