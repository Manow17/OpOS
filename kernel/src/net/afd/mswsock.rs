//! What mswsock's calls need of an endpoint (Phase 6 piece 6): AcceptEx
//! (ACCEPT_INTO), ConnectEx (CONNECT_EX), DisconnectEx (DISCONNECT) and
//! SIO_KEEPALIVE_VALS. Measured by `win/tests/c/sockmsx.c`:
//!
//! * AcceptEx always reports STATUS_PENDING, even when the connection
//!   (and its data) waited already; the accept socket must be new (not
//!   bound, not given to another AcceptEx) and the listener listening,
//!   else WSAEINVAL. With a first receive it completes with the data, or
//!   with 0 bytes when the peer ends first. The buffer holds the data, then
//!   the local SOCKADDR at the start of a slot of `local_len` bytes, then
//!   the peer's in one of `remote_len`. Closing the listener or the accept
//!   socket cancels it. Until SO_UPDATE_ACCEPT_CONTEXT the socket has no
//!   names (WSAEINVAL, WSAENOTCONN).
//! * ConnectEx needs a bound socket (WSAEINVAL), always waits, and
//!   completes once connected with its data handed over (the bytes
//!   reported); until SO_UPDATE_CONNECT_CONTEXT the socket has no peer.
//! * DisconnectEx ends sending at once; with TF_REUSE_SOCKET it waits until
//!   the peer has closed too, then the socket (still reporting its address
//!   and its old peer) can be given to AcceptEx or ConnectEx again; sends
//!   meanwhile are WSAENOTCONN. On a socket not connected it is WSAENOTCONN.

use super::{Endpoint, Inner, PendAccept, PendRecv, Phase, Proto, WireAddr, abi, events, register, st, unregister, with};
use crate::io::Irp;
use crate::ntstatus::NtStatus;
use crate::proc::Process;
use alloc::boxed::Box;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use opos_net::SockAddr;
use opos_net::stack::SocketId;
use opos_net::tcp::State as Tcp;

/// Where AcceptEx's data and addresses go.
pub(super) struct AcceptAddrs {
    buffer: u64,
    recv_len: usize,
    local_len: usize,
    remote_len: usize,
    /// The SOCKADDRs as the accept socket's family gives them (an IPv4
    /// peer of a dual-stack listener is IPv4-mapped).
    local: Option<WireAddr>,
    remote: Option<WireAddr>,
}

impl AcceptAddrs {
    /// Writes the data and the two addresses into `p`'s buffer.
    pub(super) fn write(&self, p: &Arc<Process>, data: &[u8]) {
        if !data.is_empty() {
            let _ = p.aspace.write_bytes(self.buffer, &data[..data.len().min(self.recv_len)]);
        }
        let at = self.buffer + self.recv_len as u64;
        fn slot(a: &Option<WireAddr>, len: usize) -> &[u8] {
            a.as_ref().map_or(&[], |a| &a.bytes()[..a.bytes().len().min(len)])
        }
        let _ = p.aspace.write_bytes(at, slot(&self.local, self.local_len));
        let _ = p.aspace.write_bytes(at + self.local_len as u64, slot(&self.remote, self.remote_len));
    }
}

/// An AcceptEx waiting on its listener.
pub(super) struct Into {
    pub irp: Arc<Irp>,
    target: Weak<Endpoint>,
    buffer: u64,
    recv_len: usize,
    local_len: usize,
    remote_len: usize,
}

impl Endpoint {
    /// ACCEPT_INTO on this listener: `target` gets the next connection.
    pub fn accept_into(&self, irp: &Arc<Irp>, target: &Arc<Endpoint>, buffer: u64, recv_len: usize, local_len: usize, remote_len: usize) -> Result<super::Outcome, NtStatus> {
        if self.proto != Proto::Tcp || target.proto != Proto::Tcp || core::ptr::eq(self, &**target) {
            return Err(st::INVALID_PARAMETER);
        }
        {
            let mut t = target.inner.lock();
            let busy = t.accept_into.as_ref().and_then(Weak::upgrade).is_some_and(|x| x.result().is_none());
            if busy || !(t.phase == Phase::Open || t.reused.is_some()) || t.sock.is_none() {
                return Err(st::INVALID_PARAMETER);
            }
            t.accept_into = Some(Arc::downgrade(irp));
        }
        let mut i = self.inner.lock();
        if i.phase != Phase::Listening {
            drop(i);
            target.inner.lock().accept_into = None;
            return Err(st::INVALID_PARAMETER);
        }
        irp.set_owner(self.owner_dyn());
        i.accepts.push_back(PendAccept::Into(Box::new(Into { irp: irp.clone(), target: Arc::downgrade(target), buffer, recv_len, local_len, remote_len })));
        drop(i);
        // A connection may be waiting; the request completes after the
        // call returns STATUS_PENDING either way (measured).
        self.progress();
        Ok(super::Outcome::Pending)
    }

    /// CONNECT_EX to the SOCKADDR in `addr`, then `data`.
    pub fn connect_ex(&self, irp: &Arc<Irp>, addr: &[u8], data: Vec<u8>) -> Result<super::Outcome, NtStatus> {
        if self.proto != Proto::Tcp {
            return Err(st::INVALID_PARAMETER);
        }
        let to = self.parse(addr)?.ok_or(st::INVALID_ADDRESS)?;
        let mut i = self.state();
        match i.phase {
            Phase::Connected => return Err(st::CONNECTION_ACTIVE),
            Phase::Connecting => return Err(st::CONNECTION_IN_USE),
            Phase::Open | Phase::Listening => return Err(st::INVALID_PARAMETER),
            _ => {}
        }
        if to.addr.is_unspecified() || to.port == 0 {
            return Err(st::INVALID_ADDRESS_COMPONENT);
        }
        // Measured: a failure to connect (a reused socket whose address is
        // still in use, say) is reported by the request, not the call.
        let started = (|| {
            let id = if i.phase == Phase::Failed || i.reused.is_some() {
                i.reused = None;
                self.renew(&mut i)?
            } else {
                Self::sock(&i)?
            };
            let o = i.opts;
            with(|s, d, now| {
                let _ = s.tcp_set_nodelay(id, o.nodelay);
                super::set_keepalive(s, now, id, &o);
                s.tcp_connect(now, d, id, to)
            })?
            .map_err(|e| super::status_of(e, false))
        })();
        if let Err(e) = started {
            i.phase = Phase::Failed;
            self.sync(&i);
            drop(i);
            irp.complete(e, &[], 0);
            return Ok(super::Outcome::Pending);
        }
        i.phase = Phase::Connecting;
        i.hide_peer = true;
        i.connect_data = (!data.is_empty()).then_some(data);
        irp.set_owner(self.owner_dyn());
        i.connect = Some(irp.clone());
        self.sync(&i);
        drop(i);
        self.progress();
        Ok(super::Outcome::Pending)
    }

    /// DISCONNECT with TF_REUSE_SOCKET or not; the request completes with
    /// `info`.
    pub fn disconnect(&self, irp: &Arc<Irp>, flags: u32, info: u64) -> Result<super::Outcome, NtStatus> {
        if self.proto != Proto::Tcp {
            return Err(st::NOT_SUPPORTED);
        }
        let mut i = self.state();
        if i.phase != Phase::Connected || i.disconnect.is_some() {
            return Err(st::INVALID_CONNECTION);
        }
        let id = Self::sock(&i)?;
        if !i.shut_send {
            i.shut_send = true;
            if i.sends.is_empty() {
                let _ = with(|s, d, now| s.tcp_shutdown(now, d, id));
            } else {
                i.fin_pending = true;
            }
        }
        if flags & abi::TF_REUSE_SOCKET == 0 {
            self.sync(&i);
            return Ok(super::Outcome::Done(st::SUCCESS, info));
        }
        irp.set_owner(self.owner_dyn());
        i.disconnect = Some((irp.clone(), info));
        self.sync(&i);
        drop(i);
        self.progress();
        Ok(super::Outcome::Pending)
    }

    /// SIO_KEEPALIVE_VALS.
    pub fn keepalive_vals(&self, k: abi::KeepAlive) -> Result<(), NtStatus> {
        if self.proto != Proto::Tcp {
            return Err(st::NOT_SUPPORTED);
        }
        let mut i = self.inner.lock();
        i.opts.keepalive = k.on != 0;
        i.opts.keepalive_times = Some((k.time, k.interval));
        let o = i.opts;
        if let Some(id) = i.sock {
            let _ = with(|s, _, now| super::set_keepalive(s, now, id, &o));
        }
        Ok(())
    }

    /// Gives this (accept) socket the connection `sock` from `peer`, and
    /// AcceptEx's request: completed now, or with a first receive when
    /// one is asked for.
    fn adopt(&self, into: Into, sock: SocketId, peer: SockAddr) {
        let mut i = self.inner.lock();
        i.accept_into = None;
        if !(i.phase == Phase::Open || i.reused.is_some()) {
            drop(i);
            let _ = with(|s, d, now| {
                let _ = s.tcp_abort(now, d, sock);
                let _ = s.tcp_close(now, d, sock);
            });
            into.irp.complete(st::INVALID_PARAMETER, &[], 0);
            return;
        }
        if let Some(old) = i.sock.replace(sock) {
            unregister(old);
            let _ = with(|s, d, now| {
                let _ = s.tcp_close(now, d, old);
            });
        }
        register(sock, &self.me);
        let o = i.opts;
        let local = with(|s, _, now| {
            let _ = s.tcp_set_nodelay(sock, o.nodelay);
            super::set_keepalive(s, now, sock, &o);
            s.tcp_info(sock).ok().and_then(|t| t.local)
        })
        .ok()
        .flatten();
        i.phase = Phase::Connected;
        i.was_connected = true;
        i.connected_at = Some(crate::time::now_us());
        i.reused = None;
        i.bound = None;
        i.shut_recv = false;
        i.shut_send = false;
        i.hide_name = true;
        i.hide_peer = true;
        events::record(&mut i, abi::FD_WRITE, 0);
        let addrs = AcceptAddrs {
            buffer: into.buffer,
            recv_len: into.recv_len,
            local_len: into.local_len,
            remote_len: into.remote_len,
            local: local.and_then(|a| self.wire(a).ok()),
            remote: self.wire(peer).ok(),
        };
        if into.recv_len == 0 {
            if let Some(p) = into.irp.process() {
                addrs.write(&p, &[]);
            }
            self.sync(&i);
            drop(i);
            into.irp.complete(st::SUCCESS, &[], 0);
            return;
        }
        // The first receive: the request now waits on this socket.
        into.irp.set_owner(self.owner_dyn());
        i.recvs.push_back(PendRecv { irp: into.irp.clone(), flags: 0, got: Vec::new(), addr: 0, addr_len: 0, message: 0, vector: None, accept: Some(addrs) });
        self.sync(&i);
        drop(i);
        self.progress();
    }
}

/// A connection for an AcceptEx (the listener's lock held).
pub(super) fn accept_into_done(_listener: &Endpoint, _i: &mut Inner, into: Into, next: (SocketId, SockAddr)) {
    match into.target.upgrade() {
        Some(t) => t.adopt(into, next.0, next.1),
        None => {
            // The accept socket is gone (its close cancels the request).
            let _ = with(|s, d, now| {
                let _ = s.tcp_abort(now, d, next.0);
                let _ = s.tcp_close(now, d, next.0);
            });
            into.irp.complete(st::CANCELLED, &[], 0);
        }
    }
}

/// A DisconnectEx(TF_REUSE_SOCKET) that waits: done once both ends have
/// closed (the peer's FIN came and ours was acknowledged), or the
/// connection failed.
pub(super) fn progress_disconnect(ep: &Endpoint, i: &mut Inner) {
    if i.disconnect.is_none() {
        return;
    }
    let Some(id) = i.sock else { return };
    let Ok(r) = with(|s, _, _| s.tcp_info(id).ok().map(|t| (t.state, t.error.is_some(), t.local, t.remote))) else { return };
    let (local, remote) = match r {
        Some((Tcp::TimeWait | Tcp::Closed, _, l, r)) | Some((_, true, l, r)) => (l, r),
        Some(_) => return,
        None => (None, None),
    };
    let Some((irp, info)) = i.disconnect.take() else { return };
    i.phase = Phase::Bound;
    i.bound = local;
    i.reused = remote;
    i.shut_send = false;
    i.shut_recv = false;
    ep.sync(i);
    irp.complete(st::SUCCESS, &[], info);
}
