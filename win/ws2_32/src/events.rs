//! WSAEventSelect and WSAEnumNetworkEvents (Phase 6 piece 6): the kernel
//! records a socket's network events and sets the event (`net::afd`'s
//! `events`, where what Windows does is described); here are the calls'
//! own checks. Measured by `win/tests/c/sockevent.c`: an event of NULL with
//! events chosen, or events beyond FD_ALL_EVENTS, is WSAEINVAL; a record of
//! NULL is WSAEINVAL; a handle that is not a socket WSAENOTSOCK. Either
//! call ends the socket's WSAAsyncSelect.

use super::{abi, asyncsel, done, info, quick, started, wsa, wsa_of};

/// The kernel's EVENT_SELECT.
pub(crate) fn select(s: usize, event: usize, mask: u32, flags: u32) -> Result<(), i32> {
    let mut r = [0u8; 16];
    r[0..8].copy_from_slice(&(event as u64).to_le_bytes());
    r[8..12].copy_from_slice(&mask.to_le_bytes());
    r[12..16].copy_from_slice(&flags.to_le_bytes());
    quick(s, abi::EVENT_SELECT, &r, &mut []).map(|_| ()).map_err(wsa_of)
}

#[unsafe(no_mangle)]
pub extern "system" fn WSAEventSelect(s: usize, event: usize, mask: i32) -> i32 {
    done((|| {
        started()?;
        info(s)?;
        let mask = mask as u32;
        if mask & !abi::FD_ALL != 0 || (event == 0 && mask != 0) {
            return Err(wsa::WSAEINVAL);
        }
        asyncsel::forget(s);
        select(s, event, mask, 0)?;
        Ok(0)
    })())
}

/// # Safety
/// `record` is NULL or a writable WSANETWORKEVENTS.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAEnumNetworkEvents(s: usize, event: usize, record: *mut abi::NetworkEvents) -> i32 {
    done((|| {
        started()?;
        info(s)?;
        if record.is_null() {
            return Err(wsa::WSAEINVAL);
        }
        let mut out = [0u8; 44];
        quick(s, abi::ENUM_EVENTS, &(event as u64).to_le_bytes(), &mut out).map_err(wsa_of)?;
        let mut n = abi::NetworkEvents { events: u32::from_le_bytes([out[0], out[1], out[2], out[3]]), errors: [0; 10] };
        for (k, e) in n.errors.iter_mut().enumerate() {
            *e = i32::from_le_bytes([out[4 + 4 * k], out[5 + 4 * k], out[6 + 4 * k], out[7 + 4 * k]]);
        }
        // SAFETY: the caller's record.
        unsafe { record.write(n) };
        Ok(0)
    })())
}
