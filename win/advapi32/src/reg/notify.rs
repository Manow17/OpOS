//! `RegNotifyChangeKeyValue`: NtNotifyChangeKey with an event or a wait
//! (the rules of what is told are in the kernel's `registry::notify`).

use super::*;

const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;

/// Where the kernel notes how a request ended, which may be long after the
/// call: nobody reads it, so all requests share it. It lies on the heap and
/// stays there, since the program may unload this DLL before a request ends.
static ENDED: AtomicUsize = AtomicUsize::new(0);

fn ended() -> usize {
    let known = ENDED.load(Ordering::Acquire);
    if known != 0 {
        return known;
    }
    // SAFETY: a plain call.
    let new = unsafe { LocalAlloc(0, 16) } as usize;
    // (Two threads at once: one of the two blocks is never used.)
    match ENDED.compare_exchange(0, new, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => new,
        Err(first) => first,
    }
}

/// The filter's bits and the key's rights are the kernel's to judge; an
/// asynchronous request without an event is refused here (measured: the
/// native function takes one).
#[unsafe(no_mangle)]
pub extern "system" fn RegNotifyChangeKeyValue(h: Hkey, subtree: i32, filter: u32, event: usize, asynchronous: i32) -> u32 {
    let key = match real(h) {
        Ok(k) => k,
        Err(e) => return e,
    };
    if asynchronous != 0 && event == 0 {
        return ERROR_INVALID_PARAMETER;
    }
    let ended = ended();
    if ended == 0 {
        return ERROR_NOT_ENOUGH_MEMORY;
    }
    // SAFETY: the status block lives as long as the program.
    let s = unsafe { NtNotifyChangeKey(key, event, 0, 0, ended, filter, u8::from(subtree != 0), 0, 0, u8::from(asynchronous != 0)) };
    // "Pending" and "something changed" are successes too.
    if s >= 0 { 0 } else { err(s) }
}
