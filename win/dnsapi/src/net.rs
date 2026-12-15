//! The resolver's transport on the kernel's sockets: AFD endpoints opened
//! and driven with ntdll's calls directly (dnsapi does not import ws2_32,
//! which imports dnsapi), and the stack's view of the resolver's
//! configuration (the RESOLVER control code).

use crate::nt::*;
use alloc::vec::Vec;
use opos_dns::Addr;
use opos_dns::resolver::{NetError, Server, Transport};
use opos_winabi::afd::{self as abi, status as st};

const AF_INET: i32 = 2;
const AF_INET6: i32 = 23;

/// A socket of `family`, `kind` (SOCK_STREAM 1, SOCK_DGRAM 2).
fn open(family: i32, kind: i32) -> Result<usize, i32> {
    let protocol = if kind == abi::SOCK_STREAM { abi::IPPROTO_TCP } else { abi::IPPROTO_UDP };
    let name = abi::EA_NAME;
    let mut ea = [0u8; 64];
    ea[5] = name.len() as u8;
    ea[6..8].copy_from_slice(&16u16.to_le_bytes());
    ea[8..8 + name.len()].copy_from_slice(name);
    let v = 9 + name.len();
    ea[v..v + 4].copy_from_slice(&family.to_le_bytes());
    ea[v + 4..v + 8].copy_from_slice(&kind.to_le_bytes());
    ea[v + 8..v + 12].copy_from_slice(&protocol.to_le_bytes());
    let mut path = [0u16; 20];
    for (k, c) in abi::ENDPOINT.bytes().enumerate() {
        path[k] = u16::from(c);
    }
    let us = UnicodeString { length: 40, maximum: 40, buffer: path.as_ptr() };
    // OBJ_CASE_INSENSITIVE, not inherited: the resolver's own sockets.
    let oa = ObjectAttributes { length: 48, root: 0, name: &us, attributes: 0x40, security: 0, qos: 0 };
    let mut h = 0;
    let mut iosb = [0u64; 2];
    // SAFETY: our structures.
    let s = unsafe { NtCreateFile(&mut h, 0xC010_0000, &oa, &mut iosb, 0, 0, 3, 3, 0, ea.as_ptr(), (v + 16) as u32) };
    if s < 0 { Err(s) } else { Ok(h) }
}

fn close(h: usize) {
    // SAFETY: our socket; CLOSE first, as closesocket does.
    unsafe {
        let mut iosb = [0u64; 2];
        NtDeviceIoControlFile(h, 0, 0, 0, &mut iosb, abi::CLOSE, core::ptr::null(), 0, core::ptr::null_mut(), 0);
        NtClose(h);
    }
}

/// A SOCKADDR for a server.
fn sockaddr(s: &Server) -> ([u8; 28], usize) {
    let mut b = [0u8; 28];
    match s.addr {
        Addr::V4(a) => {
            b[0..2].copy_from_slice(&(AF_INET as u16).to_le_bytes());
            b[2..4].copy_from_slice(&s.port.to_be_bytes());
            b[4..8].copy_from_slice(&a);
            (b, 16)
        }
        Addr::V6(a) => {
            b[0..2].copy_from_slice(&(AF_INET6 as u16).to_le_bytes());
            b[2..4].copy_from_slice(&s.port.to_be_bytes());
            b[8..24].copy_from_slice(&a);
            (b, 28)
        }
    }
}

fn from_sockaddr(b: &[u8]) -> Option<Server> {
    let family = u16::from_le_bytes([b[0], b[1]]) as i32;
    let port = u16::from_be_bytes([b[2], b[3]]);
    match family {
        AF_INET => Some(Server { addr: Addr::V4([b[4], b[5], b[6], b[7]]), port, adapter: 0 }),
        AF_INET6 if b.len() >= 24 => Some(Server { addr: Addr::V6(b[8..24].try_into().ok()?), port, adapter: 0 }),
        _ => None,
    }
}

/// The resolver's transport: one event for its waits, its clock and the
/// kernel's random numbers.
pub struct Afd {
    event: usize,
}

impl Afd {
    pub fn new() -> Result<Afd, i32> {
        let mut h = 0;
        // SAFETY: a new notification event, not signaled.
        let s = unsafe { NtCreateEvent(&mut h, 0x1F_0003, 0, 0, 0) };
        if s < 0 { Err(s) } else { Ok(Afd { event: h }) }
    }

    /// A control code on `s`, waited for until `deadline` (then cancelled:
    /// STATUS_IO_TIMEOUT). Status and information.
    ///
    /// # Safety
    /// The buffers are valid for their lengths until the call returns.
    unsafe fn call(&mut self, s: usize, code: u32, inp: *const u8, in_len: usize, out: *mut u8, out_len: usize, deadline: Option<u64>) -> (i32, u64) {
        let mut iosb = [0u64; 2];
        // SAFETY: our event; the status block lives until the request has
        // completed (waited for below).
        let r = unsafe { NtDeviceIoControlFile(s, self.event, 0, 0, &mut iosb, code, inp, in_len as u32, out, out_len as u32) };
        if r != st::PENDING {
            // SAFETY: written when the call succeeded.
            return (r, if r >= 0 { unsafe { core::ptr::read_volatile(&iosb[1]) } } else { 0 });
        }
        let mut timed_out = false;
        match deadline {
            Some(d) => {
                let ms = d.saturating_sub(self.now()) as i64;
                let timeout = -ms.max(0) * 10_000;
                // SAFETY: our event.
                if unsafe { NtWaitForSingleObject(self.event, 0, &timeout) } == STATUS_TIMEOUT {
                    let mut i2 = [0u64; 2];
                    // SAFETY: the request is ours; it then completes.
                    unsafe {
                        NtCancelIoFileEx(s, &mut iosb, &mut i2);
                        NtWaitForSingleObject(self.event, 0, core::ptr::null());
                    }
                    timed_out = true;
                }
            }
            // SAFETY: our event.
            None => unsafe {
                NtWaitForSingleObject(self.event, 0, core::ptr::null());
            },
        }
        // SAFETY: written before the event was set.
        let (status, info) = unsafe { (core::ptr::read_volatile(&iosb[0]) as u32 as i32, core::ptr::read_volatile(&iosb[1])) };
        if timed_out && status == st::CANCELLED {
            return (st::IO_TIMEOUT, 0);
        }
        (status, info)
    }

    fn transfer(&mut self, s: usize, code: u32, buf: *mut u8, len: usize, addr: *mut u8, addr_len: u32, addr_len_ptr: *mut i32, deadline: Option<u64>) -> (i32, u64) {
        let t = abi::Transfer { flags: 0, addr_len, buffer: buf as u64, length: len as u64, addr: addr as u64, addr_len_ptr: addr_len_ptr as u64 };
        // SAFETY: the transfer names our own buffers.
        unsafe { self.call(s, code, (&t as *const abi::Transfer).cast(), core::mem::size_of::<abi::Transfer>(), core::ptr::null_mut(), 0, deadline) }
    }
}

impl Drop for Afd {
    fn drop(&mut self) {
        // SAFETY: our event.
        unsafe { NtClose(self.event) };
    }
}

fn net_error(s: i32) -> NetError {
    match s {
        st::ADDRESS_ALREADY_EXISTS => NetError::InUse,
        st::PORT_UNREACHABLE | st::CONNECTION_RESET | st::HOST_UNREACHABLE | st::NETWORK_UNREACHABLE => NetError::Unreachable,
        st::CONNECTION_REFUSED => NetError::Refused,
        st::IO_TIMEOUT => NetError::Timeout,
        _ => NetError::Failed,
    }
}

impl Transport for Afd {
    type Socket = usize;

    fn now(&mut self) -> u64 {
        // SAFETY: a plain call.
        unsafe { GetTickCount64() }
    }

    fn random(&mut self) -> u32 {
        let mut b = [0u8; 4];
        opos_dllrt::gen_random(&mut b);
        u32::from_le_bytes(b)
    }

    fn udp_open(&mut self, v4: bool, port: u16) -> Result<usize, NetError> {
        let h = open(if v4 { AF_INET } else { AF_INET6 }, abi::SOCK_DGRAM).map_err(|_| NetError::Failed)?;
        let any = Server { addr: if v4 { Addr::V4([0; 4]) } else { Addr::V6([0; 16]) }, port, adapter: 0 };
        let (a, n) = sockaddr(&any);
        let mut out = [0u8; 32];
        // SAFETY: our buffers.
        let (s, _) = unsafe { self.call(h, abi::BIND, a.as_ptr(), n, out.as_mut_ptr(), out.len(), None) };
        if s < 0 {
            close(h);
            return Err(net_error(s));
        }
        Ok(h)
    }

    fn udp_send(&mut self, s: usize, to: &Server, data: &[u8]) -> Result<(), NetError> {
        let (mut a, n) = sockaddr(to);
        let (r, _) = self.transfer(s, abi::SEND, data.as_ptr() as *mut u8, data.len(), a.as_mut_ptr(), n as u32, core::ptr::null_mut(), None);
        if r < 0 { Err(net_error(r)) } else { Ok(()) }
    }

    fn udp_recv(&mut self, s: usize, buf: &mut [u8], deadline: u64) -> Result<Option<(Server, usize)>, NetError> {
        let mut from = [0u8; 28];
        let mut from_len: i32 = 28;
        let (r, n) = self.transfer(s, abi::RECV, buf.as_mut_ptr(), buf.len(), from.as_mut_ptr(), 0, &mut from_len, Some(deadline));
        match r {
            st::IO_TIMEOUT => Ok(None),
            // A datagram longer than the buffer: what fits (the parser
            // refuses it).
            r if r >= 0 || r == st::BUFFER_OVERFLOW => {
                let src = from_sockaddr(&from[..(from_len.clamp(0, 28) as usize)]).ok_or(NetError::Failed)?;
                Ok(Some((src, (n as usize).min(buf.len()))))
            }
            r => Err(net_error(r)),
        }
    }

    fn udp_close(&mut self, s: usize) {
        close(s);
    }

    fn tcp_exchange(&mut self, to: &Server, query: &[u8], deadline: u64) -> Result<Vec<u8>, NetError> {
        let h = open(if to.addr.is_v4() { AF_INET } else { AF_INET6 }, abi::SOCK_STREAM).map_err(|_| NetError::Failed)?;
        let r = (|| {
            let (a, n) = sockaddr(to);
            // SAFETY: our buffers.
            let (s, _) = unsafe { self.call(h, abi::CONNECT, a.as_ptr(), n, core::ptr::null_mut(), 0, Some(deadline)) };
            if s < 0 {
                return Err(net_error(s));
            }
            let mut msg = Vec::with_capacity(query.len() + 2);
            msg.extend_from_slice(&(query.len() as u16).to_be_bytes());
            msg.extend_from_slice(query);
            let mut sent = 0;
            while sent < msg.len() {
                let (s, n) = self.transfer(h, abi::SEND, msg[sent..].as_ptr() as *mut u8, msg.len() - sent, core::ptr::null_mut(), 0, core::ptr::null_mut(), Some(deadline));
                if s < 0 || n == 0 {
                    return Err(net_error(s));
                }
                sent += n as usize;
            }
            let mut got: Vec<u8> = alloc::vec![0u8; 2];
            let mut have = 0;
            let mut want = 2;
            while have < want {
                let (s, n) = self.transfer(h, abi::RECV, got[have..].as_mut_ptr(), want - have, core::ptr::null_mut(), 0, core::ptr::null_mut(), Some(deadline));
                if s < 0 {
                    return Err(net_error(s));
                }
                if n == 0 {
                    return Err(NetError::Refused);
                }
                have += n as usize;
                if want == 2 && have == 2 {
                    want = 2 + usize::from(u16::from_be_bytes([got[0], got[1]]));
                    got.resize(want, 0);
                }
            }
            got.drain(..2);
            Ok(got)
        })();
        close(h);
        r
    }
}

/// The stack's view of the resolver's configuration.
pub fn config() -> Option<abi::ResolverInfo> {
    let h = open(AF_INET, abi::SOCK_DGRAM).ok()?;
    let mut b = [0u8; core::mem::size_of::<abi::ResolverInfo>()];
    let mut iosb = [0u64; 2];
    // SAFETY: our buffer; the code completes in the call.
    let r = unsafe { NtDeviceIoControlFile(h, 0, 0, 0, &mut iosb, abi::RESOLVER, core::ptr::null(), 0, b.as_mut_ptr(), b.len() as u32) };
    close(h);
    (r >= 0).then(|| abi::ResolverInfo::from_bytes(&b))
}
