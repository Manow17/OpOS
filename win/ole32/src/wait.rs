//! CoWaitForMultipleHandles and CoWaitForMultipleObjects: waiting without
//! making an apartment deaf.
//!
//! In the MTA and outside COM this is WaitForMultipleObjectsEx. A thread in
//! an STA answers messages sent to its windows meanwhile, and dispatches
//! posted ones too if the flags ask for it (a WM_QUIT it finds is posted
//! again). ole32 does not load user32 for that: a thread of a program
//! without user32 has no windows. Measured on Windows 11
//! (win/tests/c/comwait.c):
//!
//! * handles that are signalled already, or a time of 0, end the wait before
//!   any message is looked at;
//! * in an STA a time that runs out leaves the index alone, elsewhere it is
//!   WAIT_TIMEOUT; an APC gives WAIT_IO_COMPLETION, with S_OK in an STA and
//!   the last error elsewhere; and a wait that is impossible (a bad handle,
//!   more than 63 of them) is RPC_S_CALLPENDING at once in an STA;
//! * while a window keeps posting to itself or painting, neither the handles
//!   nor the time are looked at: 3,000,000 messages made a wait of 100 ms last
//!   6 seconds.
//!
//! A posted message that an earlier wait left alone is dispatched by the next
//! one that may; on Windows that is a matter of luck.
//!
//! COWAIT_WAITALL in an STA: Windows waits until all handles are signalled
//! *and* a message comes, so it can sleep for ever; here the handles are
//! enough.

use crate::apartment::{self, Apartment};
use crate::sys::*;
use core::mem::transmute;
use core::ptr::null;

const WAITALL: u32 = 1;
const ALERTABLE: u32 = 2;
const DISPATCH_CALLS: u32 = 8;
const DISPATCH_WINDOW_MESSAGES: u32 = 0x10;
const FLAGS: u32 = 0x1F;
/// CWMO_MAX_HANDLES.
const MOST_OBJECTS: u32 = 56;
/// MsgWaitForMultipleObjectsEx's most.
const MOST_WITH_MESSAGES: u32 = 63;

const INFINITE: u32 = u32::MAX;
const WAIT_IO_COMPLETION: u32 = 0xC0;
const WAIT_TIMEOUT: u32 = 258;
const WAIT_FAILED: u32 = u32::MAX;

const QS_SENDMESSAGE: u32 = 0x40;
const QS_ALLINPUT: u32 = 0x4FF;
const MWMO_ALERTABLE: u32 = 2;
const MWMO_INPUTAVAILABLE: u32 = 4;
const PM_NOREMOVE: u32 = 0;
const PM_REMOVE: u32 = 1;
const WM_QUIT: u32 = 0x12;
/// How often all handles are looked at while messages are awaited too.
const ALL_MS: u32 = 10;

#[repr(C)]
#[derive(Default)]
struct Msg {
    hwnd: usize,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: [i32; 2],
}

/// What a waiting STA uses of user32.
struct User32 {
    /// The exit code of a WM_QUIT that was found: posted again at the end,
    /// or the wait would find it for ever.
    found_quit: Option<i32>,
    wait: unsafe extern "system" fn(u32, *const usize, u32, u32, u32) -> u32,
    peek: unsafe extern "system" fn(*mut Msg, usize, u32, u32, u32) -> i32,
    translate: unsafe extern "system" fn(*const Msg) -> i32,
    dispatch: unsafe extern "system" fn(*const Msg) -> isize,
    quit: unsafe extern "system" fn(i32),
}

impl User32 {
    /// user32's functions, if the process has it.
    fn loaded() -> Option<User32> {
        const NAME: [u16; 11] = [b'u' as u16, b's' as u16, b'e' as u16, b'r' as u16, b'3' as u16, b'2' as u16, b'.' as u16, b'd' as u16, b'l' as u16, b'l' as u16, 0];
        // SAFETY: NUL-terminated names, and the functions' own types.
        unsafe {
            let module = GetModuleHandleW(NAME.as_ptr());
            if module == 0 {
                return None;
            }
            let [wait, peek, translate, dispatch, quit] =
                [c"MsgWaitForMultipleObjectsEx", c"PeekMessageW", c"TranslateMessage", c"DispatchMessageW", c"PostQuitMessage"].map(|name| GetProcAddress(module, name.as_ptr().cast()));
            if [wait, peek, translate, dispatch, quit].contains(&0) {
                return None;
            }
            Some(User32 {
                found_quit: None,
                wait: transmute::<usize, unsafe extern "system" fn(u32, *const usize, u32, u32, u32) -> u32>(wait),
                peek: transmute::<usize, unsafe extern "system" fn(*mut Msg, usize, u32, u32, u32) -> i32>(peek),
                translate: transmute::<usize, unsafe extern "system" fn(*const Msg) -> i32>(translate),
                dispatch: transmute::<usize, unsafe extern "system" fn(*const Msg) -> isize>(dispatch),
                quit: transmute::<usize, unsafe extern "system" fn(i32)>(quit),
            })
        }
    }

    /// Answers sent messages and, if `posted`, dispatches the posted ones.
    fn pump(&mut self, posted: bool) {
        let mut m = Msg::default();
        // SAFETY: user32's functions with a MSG of this function's.
        unsafe {
            if !posted {
                (self.peek)(&mut m, 0, 0, 0, PM_NOREMOVE);
                return;
            }
            while (self.peek)(&mut m, 0, 0, 0, PM_REMOVE) != 0 {
                if m.message == WM_QUIT {
                    self.found_quit = Some(m.wparam as i32);
                } else {
                    (self.translate)(&m);
                    (self.dispatch)(&m);
                }
            }
        }
    }
}

impl Drop for User32 {
    fn drop(&mut self) {
        if let Some(code) = self.found_quit {
            // SAFETY: user32's PostQuitMessage.
            unsafe { (self.quit)(code) };
        }
    }
}

/// CoWaitForMultipleHandles.
///
/// # Safety
/// `handles` is null or `count` handles; `index` is null or takes a number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoWaitForMultipleHandles(flags: u32, ms: u32, count: u32, handles: *const usize, index: *mut u32) -> i32 {
    if index.is_null() {
        return E_INVALIDARG;
    }
    let refused = if handles.is_null() || flags & !FLAGS != 0 {
        E_INVALIDARG
    } else if count == 0 {
        RPC_E_NO_SYNC
    } else if flags & (DISPATCH_CALLS | DISPATCH_WINDOW_MESSAGES) == DISPATCH_WINDOW_MESSAGES {
        return CO_E_NOT_SUPPORTED;
    } else {
        // SAFETY: the caller's contract.
        return unsafe { wait(flags, ms, count, handles, &mut *index) };
    };
    // SAFETY: as above.
    unsafe { index.write(0) };
    refused
}

/// CoWaitForMultipleObjects.
///
/// # Safety
/// As CoWaitForMultipleHandles.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoWaitForMultipleObjects(flags: u32, ms: u32, count: u32, handles: *const usize, index: *mut u32) -> i32 {
    if index.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe { index.write(0) };
    if flags & !3 != 0 || count > MOST_OBJECTS {
        return E_INVALIDARG;
    }
    // CWMO_DISPATCH_CALLS and _WINDOW_MESSAGES are COWAIT's, 3 bits lower.
    // SAFETY: as above.
    unsafe { CoWaitForMultipleHandles(flags * DISPATCH_CALLS, ms, count, handles, index) }
}

/// Waits as the calling thread's apartment does.
///
/// # Safety
/// `handles` are `count` handles.
pub unsafe fn wait(flags: u32, ms: u32, count: u32, handles: *const usize, index: &mut u32) -> i32 {
    let all = flags & WAITALL;
    if !matches!(apartment::current(), Some(Apartment::Sta(_))) {
        // SAFETY: the caller's contract.
        let got = unsafe { WaitForMultipleObjectsEx(count, handles, all as i32, ms, (flags & ALERTABLE) as i32) };
        *index = got;
        return match got {
            WAIT_TIMEOUT => RPC_S_CALLPENDING,
            // SAFETY: a plain call.
            WAIT_FAILED | WAIT_IO_COMPLETION => from_win32(unsafe { GetLastError() }),
            _ => S_OK,
        };
    }
    // SAFETY: the caller's contract.
    let got = unsafe { wait_in_sta(flags, ms, count, handles) };
    crate::marshal::sweep();
    match got {
        WAIT_TIMEOUT | WAIT_FAILED => RPC_S_CALLPENDING,
        got => {
            *index = got;
            S_OK
        }
    }
}

/// # Safety
/// `handles` are `count` handles.
unsafe fn wait_in_sta(flags: u32, ms: u32, count: u32, handles: *const usize) -> u32 {
    let (all, alertable, posted) = (flags & WAITALL != 0, flags & ALERTABLE != 0, flags & DISPATCH_WINDOW_MESSAGES != 0);
    let mut user32 = User32::loaded();
    // SAFETY: a plain call.
    let start = unsafe { GetTickCount64() };
    loop {
        // SAFETY: the caller's contract.
        let got = unsafe { WaitForMultipleObjectsEx(count, handles, i32::from(all), 0, i32::from(alertable)) };
        if got != WAIT_TIMEOUT {
            return got;
        }
        // SAFETY: a plain call.
        let passed = unsafe { GetTickCount64() } - start;
        let left = match ms {
            INFINITE => INFINITE,
            _ if passed >= u64::from(ms) => return WAIT_TIMEOUT,
            _ => ms - passed as u32,
        };
        if count > MOST_WITH_MESSAGES {
            return WAIT_FAILED;
        }
        let Some(user32) = &mut user32 else {
            // SAFETY: the caller's contract.
            return unsafe { WaitForMultipleObjectsEx(count, handles, i32::from(all), left, i32::from(alertable)) };
        };
        user32.pump(posted);
        let (count, handles, left) = if all { (0, null(), left.min(ALL_MS)) } else { (count, handles, left) };
        let mask = if posted { QS_ALLINPUT } else { QS_SENDMESSAGE };
        // SAFETY: the caller's contract.
        let got = unsafe { (user32.wait)(count, handles, left, mask, MWMO_INPUTAVAILABLE | if alertable { MWMO_ALERTABLE } else { 0 }) };
        // Signalled, an APC or a failure; else a message or the time.
        if got != WAIT_TIMEOUT && got != count {
            return got;
        }
    }
}
