//! WSAEventSelect's network events (Phase 6 piece 6), as Windows's AFD
//! records them. Measured by `win/tests/c/sockevent.c`:
//!
//! * events are recorded whether or not they are selected, from a socket's
//!   first selection on (what was true before it counts then: data
//!   waiting, room to send, a connection to accept); WSAEnumNetworkEvents
//!   reports those selected and forgets them, keeping the others;
//! * FD_READ is recorded by each arrival of data, and by each receive (a
//!   peek too) that leaves data; a receive that takes the last of it
//!   forgets it;
//! * FD_ACCEPT likewise, by each connection that comes and by each accept
//!   that leaves one waiting;
//! * FD_WRITE with the connection (accepted or connected) and a datagram
//!   socket's bind, and again once there is room after a send that would
//!   have blocked;
//! * FD_CONNECT when a connect ends (its error, if it failed); FD_CLOSE
//!   with the peer's FIN (no error) or a reset (WSAECONNABORTED);
//! * selecting again re-enables nothing; selecting signals the event at
//!   once if something selected is recorded; closing signals nothing.
//!
//! WSAAsyncSelect's messages are ws2_32's (its helper thread, on POLL):
//! here a socket selected that way is only kept non-blocking, and passes
//! its selection to the connections it accepts.

use super::{Endpoint, Inner, Phase, Proto, abi, queued, send_limit, st, with};
use crate::ntstatus::NtStatus;
use crate::proc::event::Event;
use alloc::sync::Arc;
use opos_net::stack::Error;

/// A socket's selection.
#[derive(Clone)]
pub(super) struct Select {
    /// WSAEventSelect's event (None for WSAAsyncSelect).
    pub event: Option<Arc<Event>>,
    /// FD_* bits.
    pub mask: u32,
}

/// The network events recorded, and what they were recorded against.
#[derive(Default)]
pub(super) struct Record {
    /// Recording (since the socket's first selection).
    tracking: bool,
    recorded: u32,
    errors: [i32; 10],
    seen_unread: usize,
    seen_accepts: usize,
    seen_eof: bool,
    seen_error: bool,
    /// A send would have blocked: FD_WRITE comes with room.
    write_blocked: bool,
}

/// What the socket's state is now, for the events.
#[derive(Default)]
struct Facts {
    unread: usize,
    eof: bool,
    error: Option<Error>,
    accepts: usize,
    room: bool,
    /// Everything sent was acknowledged: the endpoint holds no sends and
    /// the stack's send buffer is empty.
    drained: bool,
    connected: bool,
}

fn facts(ep: &Endpoint, i: &Inner) -> Facts {
    let Some(id) = i.sock else { return Facts::default() };
    let room = queued(&i.sends) < send_limit(&i.opts);
    let drained = i.sends.is_empty();
    let (held, phase, proto) = (i.held.len(), i.phase, ep.proto);
    with(|s, _, _| match proto {
        Proto::Udp => Facts { unread: s.udp_queued(id).unwrap_or(0), room: true, connected: phase != Phase::Open, ..Facts::default() },
        Proto::Tcp => match phase {
            Phase::Listening => Facts { accepts: held + s.tcp_info(id).map_or(0, |t| t.accept_queue), ..Facts::default() },
            Phase::Connected => match s.tcp_conn(id) {
                Some(c) => Facts { unread: c.unread(), eof: c.fin_received(), error: c.error, room, drained: drained && c.send_buffered() == 0, connected: true, accepts: 0 },
                None => Facts { error: Some(Error::Aborted), connected: true, ..Facts::default() },
            },
            _ => Facts::default(),
        },
    })
    .unwrap_or_default()
}

/// The error FD_CLOSE reports for the connection's error (measured: a
/// reset is WSAECONNABORTED).
fn close_error(e: Error) -> i32 {
    match e {
        Error::TimedOut => abi::wsa::WSAETIMEDOUT,
        _ => abi::wsa::WSAECONNABORTED,
    }
}

/// Records `bit` with `error`, signalling the selection's event if it
/// asks for it.
pub(super) fn record(i: &mut Inner, bit: u32, error: i32) {
    if !i.ev.tracking {
        return;
    }
    i.ev.recorded |= bit;
    i.ev.errors[bit.trailing_zeros() as usize % 10] = error;
    if let Some(Select { event: Some(e), mask }) = &i.select {
        if mask & bit != 0 {
            e.set();
        }
    }
}

fn forget(i: &mut Inner, bit: u32) {
    i.ev.recorded &= !bit;
}

/// Starts recording: what is true now is recorded.
pub(super) fn start(ep: &Endpoint, i: &mut Inner) {
    if i.ev.tracking {
        return;
    }
    i.ev.tracking = true;
    let f = facts(ep, i);
    i.ev.seen_unread = f.unread;
    i.ev.seen_accepts = f.accepts;
    i.ev.seen_eof = f.eof;
    i.ev.seen_error = f.error.is_some();
    if f.unread > 0 {
        record(i, abi::FD_READ, 0);
    }
    if f.accepts > 0 {
        record(i, abi::FD_ACCEPT, 0);
    }
    if f.connected && f.room && f.error.is_none() {
        record(i, abi::FD_WRITE, 0);
    }
    if let Some(e) = f.error {
        record(i, abi::FD_CLOSE, close_error(e));
    } else if f.eof {
        record(i, abi::FD_CLOSE, 0);
    }
    if i.phase == Phase::Failed && ep.proto == Proto::Tcp {
        let e = i.opts.error;
        record(i, abi::FD_CONNECT, e);
    }
}

/// Looks for new events (the stack moved, or a call changed something).
pub(super) fn observe(ep: &Endpoint, i: &mut Inner) {
    if !i.ev.tracking {
        return;
    }
    let f = facts(ep, i);
    if f.unread > i.ev.seen_unread {
        record(i, abi::FD_READ, 0);
    }
    i.ev.seen_unread = f.unread;
    if f.accepts > i.ev.seen_accepts {
        record(i, abi::FD_ACCEPT, 0);
    }
    i.ev.seen_accepts = f.accepts;
    if let Some(e) = f.error {
        if !i.ev.seen_error {
            i.ev.seen_error = true;
            record(i, abi::FD_CLOSE, close_error(e));
        }
    } else if f.eof && !i.ev.seen_eof {
        i.ev.seen_eof = true;
        record(i, abi::FD_CLOSE, 0);
    }
    // Measured: after a send that would block, FD_WRITE comes once the
    // peer has taken what was sent (on loopback, when it reads), not as
    // soon as an acknowledgment frees some room.
    if i.ev.write_blocked && f.room && f.drained {
        i.ev.write_blocked = false;
        record(i, abi::FD_WRITE, 0);
    }
}

/// After a receive: FD_READ again only while data is left.
pub(super) fn after_read(ep: &Endpoint, i: &mut Inner) {
    if !i.ev.tracking {
        return;
    }
    forget(i, abi::FD_READ);
    let f = facts(ep, i);
    i.ev.seen_unread = f.unread;
    if f.unread > 0 {
        record(i, abi::FD_READ, 0);
    }
}

/// After an accept: FD_ACCEPT again only while a connection waits.
pub(super) fn after_accept(ep: &Endpoint, i: &mut Inner) {
    if !i.ev.tracking {
        return;
    }
    forget(i, abi::FD_ACCEPT);
    let f = facts(ep, i);
    i.ev.seen_accepts = f.accepts;
    if f.accepts > 0 {
        record(i, abi::FD_ACCEPT, 0);
    }
}

/// A send would have blocked.
pub(super) fn send_blocked(i: &mut Inner) {
    if i.ev.tracking {
        i.ev.write_blocked = true;
        forget(i, abi::FD_WRITE);
    }
}

impl Endpoint {
    /// EVENT_SELECT: `event` and the events in `mask` (WSAAsyncSelect's
    /// part when `event` is None). A mask of 0 ends the selection.
    pub fn event_select(&self, event: Option<Arc<Event>>, mask: u32) -> Result<(), NtStatus> {
        if mask & !abi::FD_ALL != 0 {
            return Err(st::INVALID_PARAMETER);
        }
        let mut i = self.inner.lock();
        if mask == 0 {
            i.select = None;
            return Ok(());
        }
        i.opts.nonblocking = true;
        i.select = Some(Select { event: event.clone(), mask });
        start(self, &mut i);
        observe(self, &mut i);
        if let Some(e) = &event {
            if i.ev.recorded & mask != 0 {
                e.set();
            }
        }
        self.sync(&i);
        Ok(())
    }

    /// ENUM_EVENTS: the events recorded of those selected (forgotten now);
    /// `reset` is reset.
    pub fn enum_events(&self, reset: Option<Arc<Event>>) -> abi::NetworkEvents {
        let mut i = self.inner.lock();
        observe(self, &mut i);
        let mask = i.select.as_ref().map_or(0, |s| s.mask);
        let events = i.ev.recorded & mask;
        let mut out = abi::NetworkEvents { events, errors: [0; 10] };
        for b in 0..10 {
            if events & (1 << b) != 0 {
                out.errors[b] = i.ev.errors[b];
                i.ev.errors[b] = 0;
            }
        }
        i.ev.recorded &= !events;
        // Reset under the lock, as Windows does it in one step with the
        // copy: an event recorded just after (which sets it under the same
        // lock) is not lost.
        if let Some(e) = reset {
            e.reset();
        }
        drop(i);
        out
    }
}
