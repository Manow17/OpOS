//! `select` on the kernel's POLL, and `__WSAFDIsSet`. Measured by
//! `win/tests/c/sockselect.c` and `socknb.c`:
//!
//! * no socket in any set (or no set) is WSAEINVAL; a handle that is not
//!   a socket, or is closed, WSAENOTSOCK;
//! * readable: data, the peer's FIN, a reset, a connection to accept, the
//!   socket closed while waiting; writable: connected with room to send
//!   (a UDP socket always); except: a connect that failed;
//! * a socket twice in a set is reported once; the sets keep their order;
//!   the count is the sum over the sets;
//! * a negative timeout is a zero one.

use super::{Wait, abi, call, done, started, wsa, wsa_of};

/// fd_set: fd_count, then the sockets (at offset 8 on x64).
const ARRAY: usize = 8;

const READ: u32 = abi::EV_RECEIVE | abi::EV_ACCEPT | abi::EV_DISCONNECT | abi::EV_ABORT | abi::EV_CLOSE;
/// Room to send (a connection reports it once connected; EV_CONNECT
/// stays set while connected, so it is not a sign of room).
const WRITE: u32 = abi::EV_SEND;
const EXCEPT: u32 = abi::EV_CONNECT_FAIL | abi::EV_OOB;

#[repr(C)]
pub struct TimeVal {
    sec: i32,
    usec: i32,
}

/// The sockets of a set.
///
/// # Safety
/// `set` is NULL or a readable fd_set.
unsafe fn members<'a>(set: *mut u8) -> &'a mut [u64] {
    if set.is_null() {
        return &mut [];
    }
    // SAFETY: the caller's fd_set holds fd_count sockets.
    unsafe {
        let n = (set as *const u32).read() as usize;
        core::slice::from_raw_parts_mut(set.add(ARRAY) as *mut u64, n)
    }
}

/// # Safety
/// The sets are NULL or readable and writable fd_sets; `timeout` is NULL
/// or readable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn select(_nfds: i32, read: *mut u8, write: *mut u8, except: *mut u8, timeout: *const TimeVal) -> i32 {
    done((|| {
        started()?;
        let sets = [(read, READ), (write, WRITE), (except, EXCEPT)];
        // The request: header, then one entry per socket.
        let mut req = [0u8; 8 + 16 * abi::MAX_POLL];
        let mut n = 0usize;
        for &(set, mask) in &sets {
            // SAFETY: the caller's sets.
            for &h in unsafe { members(set) }.iter() {
                let found = (0..n).find(|&k| u64::from_le_bytes(req[8 + 16 * k..16 + 16 * k].try_into().unwrap_or([0; 8])) == h);
                let k = match found {
                    Some(k) => k,
                    None => {
                        if n == abi::MAX_POLL {
                            return Err(wsa::WSAEINVAL);
                        }
                        req[8 + 16 * n..16 + 16 * n].copy_from_slice(&h.to_le_bytes());
                        n += 1;
                        n - 1
                    }
                };
                let at = 16 + 16 * k;
                let ev = u32::from_le_bytes(req[at..at + 4].try_into().unwrap_or([0; 4])) | mask;
                req[at..at + 4].copy_from_slice(&ev.to_le_bytes());
            }
        }
        if n == 0 {
            return Err(wsa::WSAEINVAL);
        }
        let ms = if timeout.is_null() {
            None
        } else {
            // SAFETY: the caller's timeval.
            let t = unsafe { timeout.read() };
            // Whole milliseconds, rounded up: a timeout under one is a wait
            // too, not a poll.
            let us = i64::from(t.sec) * 1_000_000 + i64::from(t.usec);
            Some((us.max(0) as u64).div_ceil(1000))
        };
        let wait = ms != Some(0);
        req[0..4].copy_from_slice(&u32::from(wait).to_le_bytes());
        req[4..8].copy_from_slice(&(n as u32).to_le_bytes());
        let len = 8 + 16 * n;
        let first = u64::from_le_bytes(req[8..16].try_into().unwrap_or([0; 8])) as usize;
        let mut ans = [0u8; 8 + 16 * abi::MAX_POLL];
        let how = match ms {
            None | Some(0) => Wait::Forever,
            Some(ms) => Wait::Ms(ms),
        };
        // SAFETY: our buffers.
        let (status, _) = unsafe { call(first, abi::POLL, req.as_ptr(), len, ans.as_mut_ptr(), len, how) };
        let timed_out = status == abi::status::CANCELLED && matches!(how, Wait::Ms(_));
        if status < 0 && !timed_out {
            return Err(wsa_of(status));
        }
        let revents = |k: usize| if timed_out { 0 } else { u32::from_le_bytes(ans[20 + 16 * k..24 + 16 * k].try_into().unwrap_or([0; 4])) };
        let mut total = 0;
        for &(set, mask) in &sets {
            if set.is_null() {
                continue;
            }
            // SAFETY: the caller's set.
            let m = unsafe { members(set) };
            let mut kept = 0;
            for j in 0..m.len() {
                let h = m[j];
                let k = (0..n).find(|&k| u64::from_le_bytes(req[8 + 16 * k..16 + 16 * k].try_into().unwrap_or([0; 8])) == h).unwrap_or(0);
                if revents(k) & mask != 0 && !m[..kept].contains(&h) {
                    m[kept] = h;
                    kept += 1;
                }
            }
            // SAFETY: the caller's fd_set.
            unsafe { (set as *mut u32).write(kept as u32) };
            total += kept as i32;
        }
        Ok(total)
    })())
}

/// # Safety
/// `set` is a readable fd_set.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn __WSAFDIsSet(s: usize, set: *mut u8) -> i32 {
    // SAFETY: the caller's set.
    i32::from(unsafe { members(set) }.contains(&(s as u64)))
}
