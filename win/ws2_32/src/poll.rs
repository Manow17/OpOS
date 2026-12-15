//! WSAPoll on the kernel's POLL. Measured by `win/tests/c/sockpoll.c`:
//!
//! * the events asked for may be only POLLRDNORM, POLLRDBAND and
//!   POLLWRNORM (POLLIN and POLLOUT); anything else, POLLPRI and
//!   POLLWRBAND included, is WSAEINVAL;
//! * POLLRDNORM: data, a connection to accept (POLLRDBAND alone reports
//!   nothing); POLLWRNORM: room to send (a datagram socket always; a new
//!   or connecting TCP socket not);
//! * the peer's FIN is POLLHUP (not POLLRDNORM); a reset or a refused
//!   connection POLLWRNORM (if asked) POLLERR POLLHUP; POLLERR and POLLHUP
//!   are reported whether asked for or not;
//! * an entry that is not a socket (closed, negative, another kind of
//!   handle) is POLLNVAL, not counted; when no entry is a socket the call
//!   fails with WSAENOTSOCK;
//! * no entries is WSAEINVAL, a NULL array WSAEFAULT; a negative timeout
//!   waits for ever, 0 not at all.

use super::{Wait, abi, call, done, info, started, wsa, wsa_of};

const POLLRDNORM: i16 = 0x100;
const POLLRDBAND: i16 = 0x200;
const POLLWRNORM: i16 = 0x10;
const POLLERR: i16 = 0x1;
const POLLHUP: i16 = 0x2;
const POLLNVAL: i16 = 0x4;

/// WSAPOLLFD on x64.
#[repr(C)]
pub struct PollFd {
    fd: usize,
    events: i16,
    revents: i16,
}

/// What the kernel is asked for an entry: everything that may be
/// reported (the errors and the ends always).
fn wanted(events: i16) -> u32 {
    let mut e = abi::EV_DISCONNECT | abi::EV_ABORT | abi::EV_CLOSE | abi::EV_CONNECT_FAIL;
    if events & POLLRDNORM != 0 {
        e |= abi::EV_RECEIVE | abi::EV_ACCEPT;
    }
    if events & POLLWRNORM != 0 {
        e |= abi::EV_SEND;
    }
    e
}

/// What the kernel's events are as revents.
fn revents(events: i16, ev: u32) -> i16 {
    if ev & (abi::EV_INVALID | abi::EV_CLOSE) != 0 {
        return POLLNVAL;
    }
    let failed = ev & (abi::EV_ABORT | abi::EV_CONNECT_FAIL) != 0;
    let mut r = 0;
    if events & POLLRDNORM != 0 && ev & (abi::EV_RECEIVE | abi::EV_ACCEPT) != 0 && !failed {
        r |= POLLRDNORM;
    }
    if events & POLLWRNORM != 0 && (ev & abi::EV_SEND != 0 || failed) {
        r |= POLLWRNORM;
    }
    if failed {
        r |= POLLERR;
    }
    if failed || ev & abi::EV_DISCONNECT != 0 {
        r |= POLLHUP;
    }
    r
}

/// # Safety
/// `fds` is NULL or readable and writable for `n` entries.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAPoll(fds: *mut PollFd, n: u32, timeout: i32) -> i32 {
    done((|| {
        started()?;
        if n == 0 {
            return Err(wsa::WSAEINVAL);
        }
        if fds.is_null() {
            return Err(wsa::WSAEFAULT);
        }
        let n = n as usize;
        if n > abi::MAX_POLL {
            return Err(wsa::WSAENOBUFS);
        }
        // SAFETY: the caller's array of `n` entries.
        let f = unsafe { core::slice::from_raw_parts_mut(fds, n) };
        if f.iter().any(|e| e.events & !(POLLRDNORM | POLLRDBAND | POLLWRNORM) != 0) {
            return Err(wsa::WSAEINVAL);
        }
        // The request goes to the first entry that is a socket.
        let carrier = f.iter().find(|e| info(e.fd).is_ok()).map(|e| e.fd).ok_or(wsa::WSAENOTSOCK)?;
        let mut req = [0u8; 8 + 16 * abi::MAX_POLL];
        for (k, e) in f.iter().enumerate() {
            req[8 + 16 * k..16 + 16 * k].copy_from_slice(&(e.fd as u64).to_le_bytes());
            req[16 + 16 * k..20 + 16 * k].copy_from_slice(&wanted(e.events).to_le_bytes());
        }
        let wait = timeout != 0;
        let flags = abi::POLL_INVALID | if wait { abi::POLL_WAIT } else { 0 };
        req[0..4].copy_from_slice(&flags.to_le_bytes());
        req[4..8].copy_from_slice(&(n as u32).to_le_bytes());
        let len = 8 + 16 * n;
        let mut ans = [0u8; 8 + 16 * abi::MAX_POLL];
        let how = if timeout > 0 { Wait::Ms(timeout as u64) } else { Wait::Forever };
        // SAFETY: our buffers.
        let (status, _) = unsafe { call(carrier, abi::POLL, req.as_ptr(), len, ans.as_mut_ptr(), len, how) };
        let timed_out = status == abi::status::CANCELLED && matches!(how, Wait::Ms(_));
        if status < 0 && !timed_out {
            return Err(wsa_of(status));
        }
        let mut count = 0;
        for (k, e) in f.iter_mut().enumerate() {
            let ev = if timed_out { 0 } else { u32::from_le_bytes(ans[20 + 16 * k..24 + 16 * k].try_into().unwrap_or([0; 4])) };
            e.revents = revents(e.events, ev);
            // Measured: an entry that is not a socket is not counted.
            if e.revents != 0 && e.revents != POLLNVAL {
                count += 1;
            }
        }
        Ok(count)
    })())
}
