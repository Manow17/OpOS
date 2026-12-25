//! A TCP connection over Winsock. Every wait ends when its time is up, or
//! when another thread cancels it.

use crate::errors::*;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::net::{Ipv4Addr, Ipv6Addr};

/// AF_*, SOCK_STREAM, IPPROTO_TCP, TCP_NODELAY.
const AF_INET: i32 = 2;
const AF_INET6: i32 = 23;
const SOCK_STREAM: i32 = 1;
const IPPROTO_TCP: i32 = 6;
const TCP_NODELAY: i32 = 1;
/// FD_*, and the place of FD_CONNECT's error.
const FD_READ: i32 = 1;
const FD_WRITE: i32 = 2;
const FD_CONNECT: i32 = 0x10;
const FD_CLOSE: i32 = 0x20;
const FD_CONNECT_BIT: usize = 4;
const WSAEWOULDBLOCK: i32 = 10035;
const INVALID_SOCKET: usize = usize::MAX;
const WAIT_TIMEOUT: u32 = 258;
const FOREVER: u32 = u32::MAX;

#[repr(C)]
struct Found {
    flags: i32,
    family: i32,
    kind: i32,
    protocol: i32,
    len: usize,
    name: usize,
    address: *const u8,
    next: *const Found,
}

#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WSAStartup(version: u16, data: *mut u8) -> i32;
    fn WSAGetLastError() -> i32;
    fn GetAddrInfoW(node: *const u16, service: *const u16, hints: *const Found, out: *mut *const Found) -> i32;
    fn FreeAddrInfoW(list: *const Found);
    fn socket(family: i32, kind: i32, protocol: i32) -> usize;
    fn connect(s: usize, name: *const u8, len: i32) -> i32;
    fn send(s: usize, data: *const u8, len: i32, flags: i32) -> i32;
    fn recv(s: usize, data: *mut u8, len: i32, flags: i32) -> i32;
    fn setsockopt(s: usize, level: i32, name: i32, value: *const i32, len: i32) -> i32;
    fn closesocket(s: usize) -> i32;
    fn WSAEventSelect(s: usize, event: usize, mask: i32) -> i32;
    fn WSAEnumNetworkEvents(s: usize, event: usize, record: *mut [i32; 11]) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateEventW(security: usize, manual: i32, set: i32, name: usize) -> usize;
    fn SetEvent(event: usize) -> i32;
    fn ResetEvent(event: usize) -> i32;
    fn CloseHandle(handle: usize) -> i32;
    fn WaitForMultipleObjects(count: u32, handles: *const usize, all: i32, ms: u32) -> u32;
    fn GetTickCount64() -> u64;
}

/// Milliseconds since the start.
pub fn ticks() -> u64 {
    // SAFETY: no arguments.
    unsafe { GetTickCount64() }
}

/// An event object that is reset by hand.
struct Event(usize);

impl Event {
    fn new() -> Result<Event, u32> {
        // SAFETY: an unnamed event.
        match unsafe { CreateEventW(0, 1, 0, 0) } {
            0 => Err(CANNOT_CONNECT),
            h => Ok(Event(h)),
        }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: our event.
        unsafe { CloseHandle(self.0) };
    }
}

/// What ends every wait of a request at once.
pub struct Cancel(Event);

impl Cancel {
    pub fn new() -> Result<Cancel, u32> {
        Event::new().map(Cancel)
    }

    pub fn cancel(&self) {
        // SAFETY: our event.
        unsafe { SetEvent(self.0.0) };
    }

    pub fn cancelled(&self) -> bool {
        // SAFETY: our event.
        unsafe { WaitForMultipleObjects(1, &self.0.0, 1, 0) != WAIT_TIMEOUT }
    }
}

/// A time by which something must have happened.
#[derive(Clone, Copy)]
pub struct By(Option<u64>);

impl By {
    /// `ms` from now; 0 and -1 are no limit.
    pub fn after(ms: u32) -> By {
        By((ms != 0 && ms != FOREVER).then(|| ticks() + u64::from(ms)))
    }

    /// Whichever is sooner.
    pub fn or(self, other: By) -> By {
        By(match (self.0, other.0) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        })
    }

    fn left(self) -> u32 {
        self.0.map_or(FOREVER, |at| at.saturating_sub(ticks()).min(u64::from(FOREVER - 1)) as u32)
    }
}

/// An address found for a name: a sockaddr.
pub struct Address(Vec<u8>);

impl Address {
    /// The address without the port.
    pub fn text(&self) -> String {
        let part = |at: usize, len: usize| self.0.get(at..at + len);
        if let Some(b) = (self.0.len() < 28).then(|| part(4, 4)).flatten() {
            return format!("{}", Ipv4Addr::new(b[0], b[1], b[2], b[3]));
        }
        let b: [u8; 16] = part(8, 16).and_then(|b| b.try_into().ok()).unwrap_or_default();
        format!("{}", Ipv6Addr::from(b))
    }
}

/// The addresses of `host`, a name or an address (an IPv6 one in brackets
/// or not).
pub fn resolve(host: &str, port: u16) -> Result<Vec<Address>, u32> {
    let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (name, service) = (wide(bare), wide(&format!("{port}")));
    let hints = Found { flags: 0, family: 0, kind: SOCK_STREAM, protocol: IPPROTO_TCP, len: 0, name: 0, address: core::ptr::null(), next: core::ptr::null() };
    let mut list = core::ptr::null();
    let mut out = Vec::new();
    // SAFETY: our buffers; WSADATA takes 408 bytes; the list is read while
    // it lives and given back once.
    unsafe {
        let mut data = [0u8; 512];
        WSAStartup(0x0202, data.as_mut_ptr());
        if GetAddrInfoW(name.as_ptr(), service.as_ptr(), &hints, &mut list) != 0 {
            return Err(NAME_NOT_RESOLVED);
        }
        let mut at = list;
        while let Some(found) = at.as_ref() {
            if matches!(found.family, AF_INET | AF_INET6) && !found.address.is_null() {
                out.push(Address(core::slice::from_raw_parts(found.address, found.len).to_vec()));
            }
            at = found.next;
        }
        FreeAddrInfoW(list);
    }
    if out.is_empty() { Err(NAME_NOT_RESOLVED) } else { Ok(out) }
}

/// A connection.
pub struct Wire {
    socket: usize,
    /// Set by whatever happens to the socket.
    news: Event,
}

impl Drop for Wire {
    fn drop(&mut self) {
        // SAFETY: our socket, closed once.
        unsafe { closesocket(self.socket) };
    }
}

impl Wire {
    pub fn connect(to: &Address, by: By, cancel: &Cancel) -> Result<Wire, u32> {
        let family = i32::from(u16::from_le_bytes([to.0[0], to.0[1]]));
        let news = Event::new()?;
        // SAFETY: plain numbers.
        let s = unsafe { socket(family, SOCK_STREAM, IPPROTO_TCP) };
        if s == INVALID_SOCKET {
            return Err(CANNOT_CONNECT);
        }
        let wire = Wire { socket: s, news };
        // SAFETY: our socket, event and buffers. Selecting events makes the
        // socket one that does not block.
        unsafe {
            setsockopt(s, IPPROTO_TCP, TCP_NODELAY, &1, 4);
            if WSAEventSelect(s, wire.news.0, FD_READ | FD_WRITE | FD_CONNECT | FD_CLOSE) != 0 {
                return Err(CANNOT_CONNECT);
            }
            if connect(s, to.0.as_ptr(), to.0.len() as i32) != 0 && WSAGetLastError() != WSAEWOULDBLOCK {
                return Err(CANNOT_CONNECT);
            }
        }
        loop {
            wire.wait(by, cancel)?;
            let mut record = [0i32; 11];
            // SAFETY: a WSANETWORKEVENTS: the events, then an error each.
            if unsafe { WSAEnumNetworkEvents(s, wire.news.0, &mut record) } != 0 {
                return Err(CANNOT_CONNECT);
            }
            if record[0] & FD_CONNECT != 0 {
                return if record[1 + FD_CONNECT_BIT] == 0 { Ok(wire) } else { Err(CANNOT_CONNECT) };
            }
        }
    }

    /// Waits for news of the socket.
    fn wait(&self, by: By, cancel: &Cancel) -> Result<(), u32> {
        // SAFETY: two events of ours.
        match unsafe { WaitForMultipleObjects(2, [cancel.0.0, self.news.0].as_ptr(), 0, by.left()) } {
            0 => Err(OPERATION_CANCELLED),
            1 => Ok(()),
            _ => Err(TIMEOUT),
        }
    }

    /// Runs `step` until it does not have to wait.
    fn until(&self, by: By, cancel: &Cancel, mut step: impl FnMut() -> i32) -> Result<usize, u32> {
        loop {
            if cancel.cancelled() {
                return Err(OPERATION_CANCELLED);
            }
            // What happens from here on sets it again.
            // SAFETY: our event.
            unsafe { ResetEvent(self.news.0) };
            if let Ok(n) = usize::try_from(step()) {
                return Ok(n);
            }
            // SAFETY: no arguments.
            if unsafe { WSAGetLastError() } != WSAEWOULDBLOCK {
                return Err(CONNECTION_ERROR);
            }
            self.wait(by, cancel)?;
        }
    }

    /// Sends all of `data`; each part of it may take `ms`.
    pub fn send(&self, mut data: &[u8], ms: u32, cancel: &Cancel) -> Result<(), u32> {
        while !data.is_empty() {
            let len = data.len().min(1 << 20) as i32;
            // SAFETY: `len` bytes of `data`.
            let n = self.until(By::after(ms), cancel, || unsafe { send(self.socket, data.as_ptr(), len, 0) })?;
            data = &data[n..];
        }
        Ok(())
    }

    /// What has come, at most as much as fits; 0 bytes at the end.
    pub fn receive(&self, into: &mut [u8], by: By, cancel: &Cancel) -> Result<usize, u32> {
        // SAFETY: the buffer and its size.
        self.until(by, cancel, || unsafe { recv(self.socket, into.as_mut_ptr(), into.len() as i32, 0) })
    }

    /// Whether a connection nobody used for a while still stands: nothing
    /// has come, not even its end.
    pub fn quiet(&self) -> bool {
        let mut byte = 0;
        // SAFETY: one byte.
        unsafe { recv(self.socket, &mut byte, 1, 0) < 0 && WSAGetLastError() == WSAEWOULDBLOCK }
    }
}
