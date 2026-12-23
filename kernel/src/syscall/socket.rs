//! Sockets' system calls (Phase 6 piece 5): `NtCreateFile` on
//! `\Device\Afd\Endpoint`, the AFD control codes through
//! `NtDeviceIoControlFile`, and `NtReadFile`/`NtWriteFile` on a socket. Every
//! length and pointer is checked here; `net::afd` does the work on kernel
//! buffers and requests.

use super::file::{insert_handle_with, io_event, probe_iosb, probe_write};
use super::{SysResult, object};
use crate::io::{Completion, Irp};
use crate::mm::uaccess::{self, read};
use crate::net::afd::{self, Endpoint, Outcome};
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::afd as abi;

/// Largest extended-attribute buffer read for a socket's open packet.
const MAX_EA: usize = 4096;

fn result(status: NtStatus) -> SysResult {
    if status < 0 { Err(status) } else { Ok(status) }
}

/// The open packet in a FILE_FULL_EA_INFORMATION buffer (one entry, named
/// [`abi::EA_NAME`], whose value is an [`abi::OpenPacket`]).
pub fn open_packet(ea: &[u8]) -> Result<abi::OpenPacket, NtStatus> {
    if ea.len() < 8 {
        return Err(INVALID_PARAMETER);
    }
    let name_len = usize::from(ea[5]);
    let value_len = usize::from(u16::from_le_bytes([ea[6], ea[7]]));
    let name_end = 8 + name_len;
    if name_end + 1 + value_len > ea.len() || &ea[8..name_end] != abi::EA_NAME || ea[name_end] != 0 || value_len != 16 {
        return Err(INVALID_PARAMETER);
    }
    let v = &ea[name_end + 1..name_end + 1 + 16];
    let i = |k: usize| i32::from_le_bytes([v[k], v[k + 1], v[k + 2], v[k + 3]]);
    Ok(abi::OpenPacket { family: i(0), kind: i(4), protocol: i(8), flags: i(12) as u32 })
}

/// NtCreateFile on [`abi::ENDPOINT`]: a new socket.
pub fn create(p: &Arc<Process>, ea: u64, ea_len: usize, synchronous: bool) -> Result<Object, NtStatus> {
    if ea == 0 || ea_len == 0 || ea_len > MAX_EA {
        return Err(INVALID_PARAMETER);
    }
    let mut b = alloc::vec![0u8; ea_len];
    uaccess::copy_from_user(&mut b, ea)?;
    let packet = open_packet(&b)?;
    Ok(Object::Socket(afd::open(packet, synchronous, Some(p))?))
}

/// A new handle for an accepted connection's endpoint (inheritable, as a
/// new socket's handle is on Windows).
pub fn insert_socket(p: &Arc<Process>, ep: Arc<Endpoint>) -> Result<u64, NtStatus> {
    insert_handle_with(p, Object::Socket(ep), true)
}

/// Starts a request on `ep` whose data (if any) goes to `buf`.
#[allow(clippy::too_many_arguments)]
fn request(p: &Arc<Process>, ep: &Endpoint, event: u64, apc: u64, apc_context: u64, iosb: u64, buf: u64, len: usize) -> Result<Arc<Irp>, NtStatus> {
    let event = io_event(p, event)?;
    let c = Completion::start(&ep.io, event, apc, apc_context, iosb)?;
    Irp::new(p, &ep.io, c, buf, len)
}

/// Where a receive's results go besides the request's own buffer (0:
/// nowhere).
#[derive(Clone, Copy, Default)]
struct Places<'a> {
    /// The sender's address and its length.
    addr: u64,
    addr_len: u64,
    /// A WSAMSG (WSARecvMsg).
    message: u64,
    /// The buffers, when there are several.
    vector: Option<&'a [(u64, usize)]>,
}

/// Ends a socket call whose request came to `outcome`.
fn finish(p: &Arc<Process>, ep: &Endpoint, irp: &Arc<Irp>, outcome: Result<Outcome, NtStatus>) -> SysResult {
    finish_with(p, ep, irp, outcome, Places::default(), false)
}

fn finish_with(p: &Arc<Process>, ep: &Endpoint, irp: &Arc<Irp>, outcome: Result<Outcome, NtStatus>, to: Places, no_wait: bool) -> SysResult {
    let r = match outcome {
        Err(e) => {
            irp.discard();
            Err(e)
        }
        Ok(Outcome::Done(status, info)) => result(irp.complete_here(status, info)),
        Ok(Outcome::Data { status, data, from }) => {
            if !data.is_empty() {
                let copied = match to.vector {
                    None => uaccess::copy_to_user(irp.buffer, &data),
                    Some(v) => {
                        let mut at = 0;
                        let mut r = Ok(());
                        for &(b, len) in v {
                            if at >= data.len() {
                                break;
                            }
                            let n = len.min(data.len() - at);
                            r = r.and(uaccess::copy_to_user(b, &data[at..at + n]));
                            at += n;
                        }
                        r
                    }
                };
                if let Err(e) = copied {
                    irp.discard();
                    return Err(e);
                }
            }
            if let Some(from) = from {
                if to.addr != 0 {
                    let _ = uaccess::copy_to_user(to.addr, from.bytes());
                }
                if to.addr_len != 0 {
                    let _ = uaccess::write::<i32>(to.addr_len, from.bytes().len() as i32);
                }
            }
            if let (true, Some(flags)) = (to.message != 0, abi::message_flags(status)) {
                let _ = uaccess::write::<u32>(to.message + abi::WSAMSG_CONTROL_LEN as u64, 0);
                let _ = uaccess::write::<u32>(to.message + abi::WSAMSG_FLAGS as u64, flags);
            }
            result(irp.complete_here(status, data.len() as u64))
        }
        Ok(Outcome::Accepted(child, peer)) => {
            let h = match insert_socket(p, child) {
                Ok(h) => h,
                Err(e) => {
                    irp.discard();
                    return Err(e);
                }
            };
            let reply = afd::accept_reply(h, &peer);
            if let Err(e) = uaccess::copy_to_user(irp.buffer, &reply) {
                drop(p.handles.lock().remove(h));
                irp.discard();
                return Err(e);
            }
            result(irp.complete_here(SUCCESS, reply.len() as u64))
        }
        Ok(Outcome::Polled(..)) => {
            irp.discard();
            Err(INVALID_PARAMETER)
        }
        Ok(Outcome::Pending) => {
            // A cancel may have come before the request was queued.
            irp.cancel_if_requested();
            // What came while the endpoint was locked, before waiting.
            afd::service();
            // A poll never waits here: ws2_32 waits for it (with select's
            // timeout), whatever the socket it was made on.
            if ep.io.is_synchronous() && !no_wait {
                let (status, _) = irp.wait()?;
                result(status)
            } else {
                Ok(PENDING)
            }
        }
    };
    afd::service();
    r
}

/// The [`abi::Transfer`] at `inp`.
fn transfer(inp: u64, in_len: usize) -> Result<abi::Transfer, NtStatus> {
    if in_len != core::mem::size_of::<abi::Transfer>() {
        return Err(INVALID_PARAMETER);
    }
    Ok(abi::Transfer {
        flags: read::<u32>(inp)?,
        addr_len: read::<u32>(inp + 4)?,
        buffer: read::<u64>(inp + 8)?,
        length: read::<u64>(inp + 16)?,
        addr: read::<u64>(inp + 24)?,
        addr_len_ptr: read::<u64>(inp + 32)?,
    })
}

/// The WSABUFs of a transfer with [`abi::XFER_VECTOR`]: `count` of them at
/// `at` (u32 length, padding, u64 pointer each).
fn buffers(at: u64, count: u64) -> Result<Vec<(u64, usize)>, NtStatus> {
    let count = usize::try_from(count).map_err(|_| INVALID_PARAMETER)?;
    if count > abi::MAX_BUFFERS {
        return Err(INVALID_PARAMETER);
    }
    let mut raw = alloc::vec![0u8; count * 16];
    uaccess::copy_from_user(&mut raw, at)?;
    let mut v = Vec::with_capacity(count);
    let mut total = 0usize;
    for k in 0..count {
        let len = u32::from_le_bytes(raw[16 * k..16 * k + 4].try_into().unwrap_or([0; 4])) as usize;
        let ptr = u64::from_le_bytes(raw[16 * k + 8..16 * k + 16].try_into().unwrap_or([0; 8]));
        total = total.checked_add(len).filter(|&t| t <= i32::MAX as usize).ok_or(INVALID_PARAMETER)?;
        v.push((ptr, len));
    }
    Ok(v)
}

/// A SOCKADDR of the caller's.
fn user_address(at: u64, len: usize) -> Result<Vec<u8>, NtStatus> {
    if !(abi::SOCKADDR_IN..=abi::MAX_ADDRESS).contains(&len) {
        return Err(INVALID_PARAMETER);
    }
    let mut b = alloc::vec![0u8; len];
    uaccess::copy_from_user(&mut b, at)?;
    Ok(b)
}

/// The data of a send.
fn user_data(buf: u64, len: u64) -> Result<Vec<u8>, NtStatus> {
    let len = usize::try_from(len).map_err(|_| INVALID_PARAMETER)?;
    if len > abi::MAX_SEND {
        return Err(INSUFFICIENT_RESOURCES);
    }
    if !uaccess::range_ok(buf, len as u64) {
        return Err(ACCESS_VIOLATION);
    }
    let mut data = Vec::new();
    if data.try_reserve_exact(len).is_err() || !crate::mm::pmm::user_headroom(len.div_ceil(4096) + 1) {
        return Err(INSUFFICIENT_RESOURCES);
    }
    data.resize(len, 0);
    uaccess::copy_from_user(&mut data, buf)?;
    Ok(data)
}

/// A receive into the caller's `buf` (or buffers); `message` is its WSAMSG
/// or 0.
#[allow(clippy::too_many_arguments)]
fn recv(p: &Arc<Process>, ep: &Arc<Endpoint>, event: u64, apc: u64, apc_context: u64, iosb: u64, t: abi::Transfer, message: u64) -> SysResult {
    let vector = if t.flags & abi::XFER_VECTOR != 0 { Some(buffers(t.buffer, t.length)?) } else { None };
    let len = match &vector {
        Some(v) => v.iter().map(|b| b.1).sum(),
        None => usize::try_from(t.length.min(i32::MAX as u64)).unwrap_or(0),
    };
    if t.addr != 0 {
        let need = ep.address_len();
        if t.addr_len_ptr == 0 {
            return Err(INVALID_PARAMETER);
        }
        if read::<i32>(t.addr_len_ptr)? < need as i32 {
            return Err(abi::status::BUFFER_TOO_SMALL);
        }
        probe_write(t.addr, need)?;
    }
    if message != 0 {
        if ep.proto != afd::Proto::Udp {
            return Err(INVALID_PARAMETER);
        }
        probe_write(message, abi::WSAMSG)?;
    }
    let writable = match &vector {
        Some(v) => v.iter().all(|&(b, l)| probe_write(b, l).is_ok()),
        None => probe_write(t.buffer, len).is_ok(),
    };
    if !writable {
        // Measured: Windows takes the data and fails to copy it: the
        // connection is aborted; with nothing to take the call fails.
        if ep.proto == afd::Proto::Tcp && ep.get_option(abi::OPT_READABLE).unwrap_or(0) > 0 {
            ep.abort();
            return Err(abi::status::CONNECTION_ABORTED);
        }
        return Err(ACCESS_VIOLATION);
    }
    let buffer = if vector.is_some() { 0 } else { t.buffer };
    let irp = request(p, ep, event, apc, apc_context, iosb, buffer, len)?;
    let flags = t.flags & !(abi::XFER_VECTOR | abi::XFER_OVERLAPPED);
    let args = afd::RecvArgs { flags, len, addr: t.addr, addr_len: t.addr_len_ptr, message, vector: vector.clone(), overlapped: t.flags & abi::XFER_OVERLAPPED != 0 };
    let o = ep.recv(&irp, args);
    finish_with(p, ep, &irp, o, Places { addr: t.addr, addr_len: t.addr_len_ptr, message, vector: vector.as_deref() }, false)
}

/// A send of the caller's `buf`.
#[allow(clippy::too_many_arguments)]
fn send(p: &Arc<Process>, ep: &Arc<Endpoint>, event: u64, apc: u64, apc_context: u64, iosb: u64, t: abi::Transfer) -> SysResult {
    let to = if t.addr != 0 { Some(user_address(t.addr, t.addr_len as usize)?) } else { None };
    let data = if t.flags & abi::XFER_VECTOR != 0 {
        let v = buffers(t.buffer, t.length)?;
        let total: usize = v.iter().map(|b| b.1).sum();
        if total > abi::MAX_SEND {
            return Err(INSUFFICIENT_RESOURCES);
        }
        let mut data = user_data(0, 0)?;
        if data.try_reserve_exact(total).is_err() || !crate::mm::pmm::user_headroom(total.div_ceil(4096) + 1) {
            return Err(INSUFFICIENT_RESOURCES);
        }
        for (b, l) in v {
            data.extend_from_slice(&user_data(b, l as u64)?);
        }
        data
    } else {
        user_data(t.buffer, t.length)?
    };
    let irp = request(p, ep, event, apc, apc_context, iosb, 0, 0)?;
    let flags = t.flags & !(abi::XFER_VECTOR | abi::XFER_OVERLAPPED);
    let o = ep.send(&irp, flags, data, to.as_deref(), t.flags & abi::XFER_OVERLAPPED != 0);
    finish(p, ep, &irp, o)
}

/// NtReadFile on a socket: a receive without flags (only overlapped: a
/// call with no offset fails, as Windows fails ReadFile without an
/// OVERLAPPED on a socket, measured by sockproc.c).
#[allow(clippy::too_many_arguments)]
pub fn read_file(p: &Arc<Process>, ep: &Arc<Endpoint>, event: u64, apc: u64, apc_context: u64, iosb: u64, buf: u64, len: usize, offset: u64) -> SysResult {
    probe_iosb(iosb)?;
    if offset == 0 && !ep.io.is_synchronous() {
        return Err(INVALID_PARAMETER);
    }
    recv(p, ep, event, apc, apc_context, iosb, abi::Transfer { buffer: buf, length: len as u64, ..Default::default() }, 0)
}

/// NtWriteFile on a socket: a send without flags.
#[allow(clippy::too_many_arguments)]
pub fn write_file(p: &Arc<Process>, ep: &Arc<Endpoint>, event: u64, apc: u64, apc_context: u64, iosb: u64, buf: u64, len: usize, offset: u64) -> SysResult {
    probe_iosb(iosb)?;
    if offset == 0 && !ep.io.is_synchronous() {
        return Err(INVALID_PARAMETER);
    }
    send(p, ep, event, apc, apc_context, iosb, abi::Transfer { buffer: buf, length: len as u64, ..Default::default() })
}

/// A request that completes in the call with `reply` (written to `out`).
fn reply(p: &Arc<Process>, ep: &Endpoint, iosb: u64, event: u64, apc: u64, apc_context: u64, out: u64, data: &[u8]) -> SysResult {
    let irp = request(p, ep, event, apc, apc_context, iosb, out, data.len())?;
    finish(p, ep, &irp, Ok(Outcome::Data { status: SUCCESS, data: data.to_vec(), from: None }))
}

/// NtDeviceIoControlFile on a socket.
#[allow(clippy::too_many_arguments)]
pub fn control(p: &Arc<Process>, ep: &Arc<Endpoint>, event: u64, apc: u64, apc_context: u64, iosb: u64, code: u32, inp: u64, in_len: usize, out: u64, out_len: usize) -> SysResult {
    probe_iosb(iosb)?;
    let r = control_inner(p, ep, event, apc, apc_context, iosb, code, inp, in_len, out, out_len);
    afd::service();
    r
}

fn need(len: usize, want: usize) -> Result<(), NtStatus> {
    if len < want { Err(INVALID_PARAMETER) } else { Ok(()) }
}

fn done(p: &Arc<Process>, ep: &Endpoint, iosb: u64, event: u64, apc: u64, apc_context: u64, r: Result<(), NtStatus>) -> SysResult {
    r?;
    let irp = request(p, ep, event, apc, apc_context, iosb, 0, 0)?;
    finish(p, ep, &irp, Ok(Outcome::Done(SUCCESS, 0)))
}

#[allow(clippy::too_many_arguments)]
fn control_inner(p: &Arc<Process>, ep: &Arc<Endpoint>, event: u64, apc: u64, apc_context: u64, iosb: u64, code: u32, inp: u64, in_len: usize, out: u64, out_len: usize) -> SysResult {
    match code {
        abi::BIND => {
            need(out_len, ep.address_len())?;
            probe_write(out, ep.address_len())?;
            let a = user_address(inp, in_len)?;
            let bound = ep.bind(&a)?;
            reply(p, ep, iosb, event, apc, apc_context, out, bound.bytes())
        }
        abi::CONNECT => {
            let a = user_address(inp, in_len)?;
            let irp = request(p, ep, event, apc, apc_context, iosb, 0, 0)?;
            let o = ep.connect(&irp, &a);
            finish(p, ep, &irp, o)
        }
        abi::LISTEN => {
            need(in_len, 4)?;
            let backlog = read::<u32>(inp)?;
            done(p, ep, iosb, event, apc, apc_context, ep.listen(backlog))
        }
        abi::ACCEPT => {
            need(out_len, core::mem::size_of::<abi::AcceptReply>())?;
            probe_write(out, core::mem::size_of::<abi::AcceptReply>())?;
            let irp = request(p, ep, event, apc, apc_context, iosb, out, core::mem::size_of::<abi::AcceptReply>())?;
            let o = ep.accept(&irp, Some(p));
            finish(p, ep, &irp, o)
        }
        abi::RECV => {
            if out != 0 {
                need(out_len, abi::WSAMSG)?;
            }
            recv(p, ep, event, apc, apc_context, iosb, transfer(inp, in_len)?, out)
        }
        abi::SEND => send(p, ep, event, apc, apc_context, iosb, transfer(inp, in_len)?),
        abi::SHUTDOWN => {
            need(in_len, 4)?;
            let how = read::<u32>(inp)?;
            done(p, ep, iosb, event, apc, apc_context, ep.shutdown(how))
        }
        abi::GET_NAME | abi::GET_PEER => {
            need(out_len, ep.address_len())?;
            probe_write(out, ep.address_len())?;
            let a = if code == abi::GET_NAME { ep.name()? } else { ep.peer()? };
            reply(p, ep, iosb, event, apc, apc_context, out, a.bytes())
        }
        abi::GET_OPTION => {
            need(in_len, 4)?;
            need(out_len, 4)?;
            probe_write(out, 4)?;
            let v = ep.get_option(read::<u32>(inp)?)?;
            reply(p, ep, iosb, event, apc, apc_context, out, &v.to_le_bytes())
        }
        abi::SET_OPTION => {
            need(in_len, 8)?;
            let (option, value) = (read::<u32>(inp)?, read::<i32>(inp + 4)?);
            done(p, ep, iosb, event, apc, apc_context, ep.set_option(option, value))
        }
        abi::POLL => poll(p, ep, event, apc, apc_context, iosb, inp, in_len, out, out_len),
        abi::CLOSE => done(p, ep, iosb, event, apc, apc_context, ep.linger_close()),
        abi::INFO => {
            need(out_len, 16)?;
            probe_write(out, 16)?;
            let i = ep.info();
            let mut b = [0u8; 16];
            b[0..4].copy_from_slice(&i.family.to_le_bytes());
            b[4..8].copy_from_slice(&i.kind.to_le_bytes());
            b[8..12].copy_from_slice(&i.protocol.to_le_bytes());
            b[12..16].copy_from_slice(&i.state.to_le_bytes());
            reply(p, ep, iosb, event, apc, apc_context, out, &b)
        }
        abi::RESOLVER => {
            const LEN: usize = core::mem::size_of::<abi::ResolverInfo>();
            need(out_len, LEN)?;
            probe_write(out, LEN)?;
            let info = crate::net::resolver_info();
            reply(p, ep, iosb, event, apc, apc_context, out, &info.to_bytes())
        }
        abi::NET_STATE | abi::NET_SOCKETS => {
            need(out_len, abi::NetHeader::SIZE)?;
            let room = out_len.min(16 << 20);
            probe_write(out, room)?;
            let b = if code == abi::NET_STATE { crate::net::view::state(room) } else { crate::net::view::sockets(room) };
            reply(p, ep, iosb, event, apc, apc_context, out, &b)
        }
        abi::NET_ECHO => {
            need(in_len, abi::EchoRequest::SIZE)?;
            need(out_len, abi::EchoReply::SIZE)?;
            let mut rb = [0u8; abi::EchoRequest::SIZE];
            uaccess::copy_from_user(&mut rb, inp)?;
            let req = abi::EchoRequest::decode(&rb);
            let len = req.data_len as usize;
            if len > abi::MAX_ECHO {
                return Err(INVALID_PARAMETER);
            }
            let mut data = alloc::vec![0u8; len];
            if len > 0 {
                uaccess::copy_from_user(&mut data, req.data)?;
            }
            let room = out_len.min(abi::EchoReply::SIZE + abi::MAX_ECHO);
            probe_write(out, room)?;
            let (r, got) = crate::net::view::echo(&req, &data)?;
            let mut b = alloc::vec![0u8; abi::EchoReply::SIZE];
            r.encode(&mut b);
            b.extend_from_slice(&got[..got.len().min(room - abi::EchoReply::SIZE)]);
            reply(p, ep, iosb, event, apc, apc_context, out, &b)
        }
        abi::NET_WAIT_CHANGE => {
            need(in_len, 12)?;
            need(out_len, 8)?;
            probe_write(out, 8)?;
            let (seen, ms) = (read::<u64>(inp)?, read::<u32>(inp + 8)?);
            let now = crate::net::view::wait_change(seen, ms);
            reply(p, ep, iosb, event, apc, apc_context, out, &now.to_le_bytes())
        }
        abi::NET_CONFIGURE => {
            need(in_len, 4)?;
            let index = read::<u32>(inp)?;
            done(p, ep, iosb, event, apc, apc_context, crate::net::view::configure(index))
        }
        abi::EVENT_SELECT => {
            need(in_len, 16)?;
            let (h, mask, flags) = (read::<u64>(inp)?, read::<u32>(inp + 8)?, read::<u32>(inp + 12)?);
            // WSAAsyncSelect's part has no event; WSAEventSelect's needs one.
            let chosen = if flags & abi::SELECT_ASYNC != 0 || mask == 0 { None } else { Some(event_object(p, h)?) };
            done(p, ep, iosb, event, apc, apc_context, ep.event_select(chosen, mask))
        }
        abi::ENUM_EVENTS => {
            need(out_len, core::mem::size_of::<abi::NetworkEvents>())?;
            probe_write(out, core::mem::size_of::<abi::NetworkEvents>())?;
            let h = if in_len >= 8 { read::<u64>(inp)? } else { 0 };
            let reset = if h != 0 { Some(event_object(p, h)?) } else { None };
            let n = ep.enum_events(reset);
            let mut b = [0u8; 44];
            b[..4].copy_from_slice(&n.events.to_le_bytes());
            for (k, e) in n.errors.iter().enumerate() {
                b[4 + 4 * k..8 + 4 * k].copy_from_slice(&e.to_le_bytes());
            }
            reply(p, ep, iosb, event, apc, apc_context, out, &b)
        }
        abi::ACCEPT_INTO => {
            need(in_len, 32)?;
            let (h, buf) = (read::<u64>(inp)?, read::<u64>(inp + 8)?);
            let (recv_len, local_len, remote_len) = (read::<u32>(inp + 16)? as usize, read::<u32>(inp + 20)? as usize, read::<u32>(inp + 24)? as usize);
            let total = recv_len.checked_add(local_len).and_then(|t| t.checked_add(remote_len)).filter(|&t| t <= i32::MAX as usize).ok_or(INVALID_PARAMETER)?;
            probe_write(buf, total)?;
            let target = match object(p, h)? {
                Object::Socket(t) => t,
                _ => return Err(OBJECT_TYPE_MISMATCH),
            };
            let irp = request(p, ep, event, apc, apc_context, iosb, buf, recv_len)?;
            let o = ep.accept_into(&irp, &target, buf, recv_len, local_len, remote_len);
            finish(p, ep, &irp, o)
        }
        abi::CONNECT_EX => {
            need(in_len, 16 + abi::SOCKADDR_IN)?;
            let (data_at, data_len) = (read::<u64>(inp)?, read::<u64>(inp + 8)?);
            let a = user_address(inp + 16, in_len - 16)?;
            let data = user_data(data_at, data_len)?;
            let irp = request(p, ep, event, apc, apc_context, iosb, 0, 0)?;
            let o = ep.connect_ex(&irp, &a, data);
            finish(p, ep, &irp, o)
        }
        abi::DISCONNECT => {
            need(in_len, 16)?;
            let (flags, info) = (read::<u32>(inp)?, read::<u64>(inp + 8)?);
            let irp = request(p, ep, event, apc, apc_context, iosb, 0, 0)?;
            let o = ep.disconnect(&irp, flags, info);
            finish(p, ep, &irp, o)
        }
        abi::KEEPALIVE_VALS => {
            need(in_len, 12)?;
            let k = abi::KeepAlive { on: read::<u32>(inp)?, time: read::<u32>(inp + 4)?, interval: read::<u32>(inp + 8)? };
            done(p, ep, iosb, event, apc, apc_context, ep.keepalive_vals(k))
        }
        _ => Err(INVALID_DEVICE_REQUEST),
    }
}

/// The event a handle names (not reset).
fn event_object(p: &Arc<Process>, h: u64) -> Result<Arc<crate::proc::event::Event>, NtStatus> {
    match object(p, h)? {
        Object::Event(e) => Ok(e),
        _ => Err(OBJECT_TYPE_MISMATCH),
    }
}

/// POLL: the entries name sockets of the caller's.
#[allow(clippy::too_many_arguments)]
fn poll(p: &Arc<Process>, ep: &Endpoint, event: u64, apc: u64, apc_context: u64, iosb: u64, inp: u64, in_len: usize, out: u64, out_len: usize) -> SysResult {
    need(in_len, 8)?;
    let (wait, count) = (read::<u32>(inp)?, read::<u32>(inp + 4)? as usize);
    if count == 0 || count > abi::MAX_POLL || in_len != 8 + 16 * count || out_len < in_len {
        return Err(INVALID_PARAMETER);
    }
    probe_write(out, in_len)?;
    let mut request_bytes = alloc::vec![0u8; in_len];
    uaccess::copy_from_user(&mut request_bytes, inp)?;
    // With POLL_INVALID an entry that names no socket is reported as such
    // (WSAPoll's POLLNVAL), unless no entry names one.
    let lenient = wait & abi::POLL_INVALID != 0;
    let mut eps = Vec::with_capacity(count);
    for k in 0..count {
        let at = 8 + k * 16;
        let h = u64::from_le_bytes(request_bytes[at..at + 8].try_into().unwrap_or([0; 8]));
        let events = u32::from_le_bytes(request_bytes[at + 8..at + 12].try_into().unwrap_or([0; 4]));
        if events & !abi::EV_ALL != 0 {
            return Err(INVALID_PARAMETER);
        }
        match object(p, h) {
            Ok(Object::Socket(s)) => eps.push((Some(s), events)),
            Ok(_) if lenient => eps.push((None, events)),
            Err(_) if lenient => eps.push((None, events)),
            Ok(_) => return Err(OBJECT_TYPE_MISMATCH),
            Err(e) => return Err(e),
        }
    }
    if eps.iter().all(|(e, _)| e.is_none()) {
        return Err(INVALID_HANDLE);
    }
    let irp = request(p, ep, event, apc, apc_context, iosb, out, in_len)?;
    let o = afd::poll(&irp, eps, request_bytes.clone(), wait & abi::POLL_WAIT != 0);
    match o {
        Ok(Outcome::Polled(revents, n)) => {
            let answer = afd::poll_answer(&request_bytes, &revents);
            if let Err(e) = uaccess::copy_to_user(out, &answer) {
                irp.discard();
                return Err(e);
            }
            result(irp.complete_here(SUCCESS, u64::from(n)))
        }
        o => finish_with(p, ep, &irp, o, Places::default(), true),
    }
}
