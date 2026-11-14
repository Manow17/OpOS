//! `signal` and `raise`.
//!
//! The runtimes know SIGINT, SIGILL, SIGFPE, SIGSEGV, SIGTERM, SIGBREAK and
//! SIGABRT (also as 6). A handler (except for SIGFPE) is reset to SIG_DFL
//! before it is called.
//! The default action ends the process with exit code 3. (Hardware
//! exceptions and Ctrl+C do not raise signals yet: OpOS has no exception
//! dispatch to deliver them.)

use crate::state::{EINVAL, set_errno};
use core::sync::atomic::{AtomicUsize, Ordering};

pub const SIGINT: i32 = 2;
pub const SIGILL: i32 = 4;
pub const SIGABRT_COMPAT: i32 = 6;
pub const SIGFPE: i32 = 8;
pub const SIGSEGV: i32 = 11;
pub const SIGTERM: i32 = 15;
pub const SIGBREAK: i32 = 21;
pub const SIGABRT: i32 = 22;

pub const SIG_DFL: usize = 0;
pub const SIG_IGN: usize = 1;
pub const SIG_ERR: usize = usize::MAX;

static HANDLERS: [AtomicUsize; 7] = [const { AtomicUsize::new(SIG_DFL) }; 7];

fn slot(sig: i32) -> Option<&'static AtomicUsize> {
    let i = match sig {
        SIGINT => 0,
        SIGILL => 1,
        SIGFPE => 2,
        SIGSEGV => 3,
        SIGTERM => 4,
        SIGBREAK => 5,
        SIGABRT | SIGABRT_COMPAT => 6,
        _ => return None,
    };
    Some(&HANDLERS[i])
}

/// The current action for `sig` (SIG_DFL for unknown signals).
pub fn handler(sig: i32) -> usize {
    slot(sig).map_or(SIG_DFL, |s| s.load(Ordering::Acquire))
}

#[unsafe(no_mangle)]
pub extern "C" fn signal(sig: i32, handler: usize) -> usize {
    // SIG_GET (2) asks without changing; other small values are errors.
    match slot(sig) {
        Some(s) if handler == 2 => s.load(Ordering::Acquire),
        Some(s) if handler != SIG_ERR && !(3..=4).contains(&handler) => s.swap(handler, Ordering::AcqRel),
        _ => {
            set_errno(EINVAL);
            SIG_ERR
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn raise(sig: i32) -> i32 {
    let Some(s) = slot(sig) else {
        set_errno(EINVAL);
        return -1;
    };
    match s.load(Ordering::Acquire) {
        SIG_IGN => 0,
        SIG_DFL => crate::exit::_exit(3),
        h => {
            // SIGFPE handlers get a second argument in the Microsoft runtimes
            // (the floating-point error code); the rest only the signal.
            if sig != SIGFPE {
                s.store(SIG_DFL, Ordering::Release);
            }
            // SAFETY: a handler the program installed.
            let f: unsafe extern "C" fn(i32, i32) = unsafe { core::mem::transmute(h) };
            // _FPE_EXPLICITGEN (0x8C) for a raised SIGFPE.
            unsafe { f(sig, 0x8C) };
            0
        }
    }
}
