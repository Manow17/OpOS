//! Hooks (SetWindowsHookEx) of this process's own threads: WH_CBT,
//! WH_CALLWNDPROC, WH_CALLWNDPROCRET, WH_GETMESSAGE, WH_KEYBOARD, WH_MOUSE
//! and WH_MSGFILTER.
//!
//! Measured on Windows 11 (win/tests/c/usrhook.c): the latest hook is asked
//! first; CallNextHookEx goes on from the hook that runs, whatever handle it
//! is given; of a sent message wParam says 0 if the thread sent it itself,
//! 1 if another did; WH_CBT hears of a new window before the window hears
//! anything, and its 1 stops it (last error unchanged), as it stops
//! DestroyWindow; SetWindowPos is no HCBT_MOVESIZE; a posted WM_KEYDOWN is no
//! key for WH_KEYBOARD.
//!
//! Not supported, and refused with ERROR_NOT_SUPPORTED: hooks for every
//! thread, which would have to run in other programs, the low-level ones,
//! the journal's and the shell's. A WH_CBT hook is not told of windows
//! minimized, maximized, moved or sized. A WH_KEYBOARD or WH_MOUSE hook cannot
//! refuse what PeekMessage only looks at.

use crate::message::Msg;
use crate::sys::*;
use crate::window::CreateStruct;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

pub const WH_MSGFILTER: i32 = -1;
pub const WH_KEYBOARD: i32 = 2;
pub const WH_GETMESSAGE: i32 = 3;
pub const WH_CALLWNDPROC: i32 = 4;
pub const WH_CBT: i32 = 5;
const WH_SYSMSGFILTER: i32 = 6;
pub const WH_MOUSE: i32 = 7;
pub const WH_CALLWNDPROCRET: i32 = 12;
const WH_KEYBOARD_LL: i32 = 13;
const WH_MAX: i32 = 14;
/// Those that are called.
const KINDS: [i32; 8] = [WH_MSGFILTER, WH_KEYBOARD, WH_GETMESSAGE, WH_CALLWNDPROC, WH_CBT, WH_MOUSE, WH_CALLWNDPROCRET, 11];

const HCBT_CREATEWND: i32 = 3;
pub const HCBT_DESTROYWND: i32 = 4;
const HCBT_ACTIVATE: i32 = 5;
pub const HCBT_SYSCOMMAND: i32 = 8;
pub const HCBT_SETFOCUS: i32 = 9;

const HC_ACTION: i32 = 0;
const HC_NOREMOVE: i32 = 3;

const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_HOOK_HANDLE: u32 = 1404;
const ERROR_INVALID_HOOK_FILTER: u32 = 1426;
const ERROR_INVALID_FILTER_PROC: u32 = 1427;
const ERROR_HOOK_NEEDS_HMOD: u32 = 1428;
const ERROR_GLOBAL_ONLY_HOOK: u32 = 1429;

type HookProc = unsafe extern "system" fn(i32, usize, isize) -> isize;

#[derive(Clone, Copy)]
struct Hook {
    handle: usize,
    kind: i32,
    proc_: usize,
    tid: u32,
    ansi: bool,
}

/// The hooks, the latest last, and those that run now, by thread.
struct Table {
    hooks: Vec<Hook>,
    running: Vec<(u32, Hook)>,
    next: usize,
}

static TABLE: Lock<Table> = Lock::new(Table { hooks: Vec::new(), running: Vec::new(), next: 1 });
/// How many hooks there are: without one nothing else is asked.
static COUNT: AtomicUsize = AtomicUsize::new(0);

/// Hooks' handles: this and a number.
const HANDLES: usize = 0x0E00_0000;

/// Whether anybody listens at all.
#[inline]
pub fn any() -> bool {
    COUNT.load(Ordering::Relaxed) != 0
}

/// The thread's latest hook of this kind, older than `than`.
fn older(t: &Table, kind: i32, tid: u32, than: usize) -> Option<Hook> {
    t.hooks.iter().rev().find(|h| h.kind == kind && h.tid == tid && h.handle < than).copied()
}

fn call(h: Hook, code: i32, wp: usize, lp: isize) -> isize {
    TABLE.with(|t| t.running.push((h.tid, h)));
    // SAFETY: the program's hook procedure, with what its kind of hook is
    // given.
    let r = unsafe { core::mem::transmute::<usize, HookProc>(h.proc_)(code, wp, lp) };
    TABLE.with(|t| {
        if let Some(i) = t.running.iter().rposition(|r| r.0 == h.tid) {
            t.running.remove(i);
        }
    });
    r
}

/// Asks the calling thread's hooks of this kind; 0 if there are none.
fn run(kind: i32, code: i32, wp: usize, lp: isize) -> isize {
    if !any() {
        return 0;
    }
    let me = current_tid();
    TABLE.with(|t| older(t, kind, me, usize::MAX)).map_or(0, |h| call(h, code, wp, lp))
}

/// The thread's hooks go with it.
pub fn thread_detach() {
    if any() {
        let me = current_tid();
        TABLE.with(|t| {
            t.hooks.retain(|h| h.tid != me);
            t.running.retain(|r| r.0 != me);
            COUNT.store(t.hooks.len(), Ordering::Relaxed);
        });
    }
}

// ----------------------------------------------------- what they hear ----

/// WH_CBT about a window; true: a hook says no.
pub fn cbt(code: i32, wp: usize, lp: isize) -> bool {
    run(WH_CBT, code, wp, lp) != 0
}

/// HCBT_CREATEWND: `create` is the window's CREATESTRUCT, with strings of
/// the kind `ansi` says; the hook gets them as its own kind.
pub fn creates(hwnd: usize, create: &CreateStruct, ansi: bool) -> bool {
    let me = current_tid();
    let Some(hook) = any().then(|| TABLE.with(|t| older(t, WH_CBT, me, usize::MAX))).flatten() else { return false };
    let mut cs = *create;
    let mut kept: Vec<Vec<u16>> = Vec::new();
    if hook.ansi != ansi {
        for s in [&mut cs.name, &mut cs.class] {
            if *s >= 0x10000 {
                // SAFETY: the caller of CreateWindowEx gave these strings.
                let other = unsafe {
                    if ansi {
                        to_wide_z(bytes_z(*s as *const u8))
                    } else {
                        // (Bytes, kept in units.)
                        to_ansi_z(wide_z(*s as *const u16)).chunks(2).map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect()
                    }
                };
                *s = other.as_ptr() as usize;
                kept.push(other);
            }
        }
    }
    let about = [&cs as *const CreateStruct as usize, 0];
    call(hook, HCBT_CREATEWND, hwnd, about.as_ptr() as isize) != 0
}

/// HCBT_ACTIVATE.
pub fn activates(hwnd: usize, by_mouse: bool, active: usize) -> bool {
    let about = [usize::from(by_mouse), active];
    any() && cbt(HCBT_ACTIVATE, hwnd, about.as_ptr() as isize)
}

/// A message goes to one of the thread's window procedures (`proc_`), sent
/// by the thread itself or another: WH_CALLWNDPROC and WH_CALLWNDPROCRET.
pub fn around(hwnd: usize, msg: u32, wp: usize, lp: isize, by_other: bool, proc_: impl FnOnce() -> isize) -> isize {
    if !any() {
        return proc_();
    }
    let call = [lp as usize, wp, msg as usize, hwnd];
    run(WH_CALLWNDPROC, HC_ACTION, usize::from(by_other), call.as_ptr() as isize);
    let r = proc_();
    let ret = [r as usize, lp as usize, wp, msg as usize, hwnd];
    run(WH_CALLWNDPROCRET, HC_ACTION, usize::from(by_other), ret.as_ptr() as isize);
    r
}

/// The thread takes (or looks at) a message.
pub fn got(m: &mut Msg, removed: bool) {
    if any() {
        run(WH_GETMESSAGE, HC_ACTION, usize::from(removed), m as *mut Msg as isize);
    }
}

/// The thread takes a key or a mouse message; true: a hook keeps it.
pub fn input(m: &Msg, mouse: bool, removed: bool) -> bool {
    if !any() {
        return false;
    }
    let code = if removed { HC_ACTION } else { HC_NOREMOVE };
    let refused = if mouse {
        // MOUSEHOOKSTRUCTEX.
        let hit = if (crate::input::WM_NCMOUSEMOVE..crate::input::WM_NCMOUSEMOVE + 16).contains(&m.message) { m.wparam & 0xFFFF } else { 1 };
        let extra = crate::message::GetMessageExtraInfo() as usize;
        let about = [m.pt[0] as u32 as usize | (m.pt[1] as u32 as usize) << 32, m.hwnd, hit, extra, m.wparam >> 16 << 16];
        run(WH_MOUSE, code, m.message as usize, about.as_ptr() as isize)
    } else {
        run(WH_KEYBOARD, code, m.wparam, m.lparam)
    };
    refused != 0 && removed
}

/// A modal loop (`code`: MSGF_*) or CallMsgFilter has a message; true: a
/// hook has dealt with it.
pub fn filtered(m: &Msg, code: i32) -> bool {
    any() && run(WH_MSGFILTER, code, 0, m as *const Msg as isize) != 0
}

// -------------------------------------------------------------- calls ----

/// Whether `tid` is a thread of this process.
fn is_own(tid: u32) -> bool {
    let mut own = 0u64;
    // SAFETY: a valid out value.
    let s = unsafe { NtUserQueueInfo(opos_winabi::user::QUEUE_OWN_THREAD as usize, tid as usize, &mut own as *mut u64 as usize) };
    s >= 0 && own != 0
}

fn set(kind: i32, proc_: usize, module: usize, tid: u32, ansi: bool) -> usize {
    let wrong = if !(WH_MSGFILTER..=WH_MAX).contains(&kind) {
        ERROR_INVALID_HOOK_FILTER
    } else if proc_ == 0 {
        ERROR_INVALID_FILTER_PROC
    } else if tid != 0 && matches!(kind, 0 | 1 | WH_SYSMSGFILTER | WH_KEYBOARD_LL | WH_MAX) {
        ERROR_GLOBAL_ONLY_HOOK
    } else if tid == 0 && module == 0 && kind < WH_KEYBOARD_LL {
        ERROR_HOOK_NEEDS_HMOD
    } else if tid == 0 || !KINDS.contains(&kind) {
        ERROR_NOT_SUPPORTED
    } else if !is_own(tid) {
        // (Another program's thread, too: Windows would load the module
        // there.)
        ERROR_INVALID_PARAMETER
    } else {
        0
    };
    if wrong != 0 {
        set_error(wrong);
        return 0;
    }
    TABLE.with(|t| {
        let handle = HANDLES + t.next;
        t.next += 1;
        t.hooks.push(Hook { handle, kind, proc_, tid, ansi });
        COUNT.store(t.hooks.len(), Ordering::Relaxed);
        handle
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowsHookExW(kind: i32, proc_: usize, module: usize, tid: u32) -> usize {
    set(kind, proc_, module, tid, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowsHookExA(kind: i32, proc_: usize, module: usize, tid: u32) -> usize {
    set(kind, proc_, module, tid, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn UnhookWindowsHookEx(hook: usize) -> i32 {
    let found = TABLE.with(|t| {
        let i = t.hooks.iter().position(|h| h.handle == hook);
        if let Some(i) = i {
            t.hooks.remove(i);
            COUNT.store(t.hooks.len(), Ordering::Relaxed);
        }
        i.is_some()
    });
    if !found {
        set_error(ERROR_INVALID_HOOK_HANDLE);
    }
    i32::from(found)
}

#[unsafe(no_mangle)]
pub extern "system" fn CallNextHookEx(_hook: usize, code: i32, wp: usize, lp: isize) -> isize {
    let me = current_tid();
    let next = TABLE.with(|t| {
        let now = t.running.iter().rfind(|r| r.0 == me)?.1;
        older(t, now.kind, me, now.handle)
    });
    next.map_or(0, |h| call(h, code, wp, lp))
}

/// # Safety
/// `m` is null or points at a MSG.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CallMsgFilterW(m: *const Msg, code: i32) -> i32 {
    // SAFETY: the caller's MSG.
    i32::from(unsafe { m.as_ref() }.is_some_and(|m| filtered(m, code)))
}

/// # Safety
/// `m` is null or points at a MSG.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CallMsgFilterA(m: *const Msg, code: i32) -> i32 {
    // SAFETY: forwarded.
    unsafe { CallMsgFilterW(m, code) }
}

/// Hooks for events of accessibility (SetWinEventHook) are not supported:
/// nobody would hear of any.
#[unsafe(no_mangle)]
pub extern "system" fn SetWinEventHook(_min: u32, _max: u32, _module: usize, _proc: usize, _pid: u32, _tid: u32, _flags: u32) -> usize {
    set_error(ERROR_NOT_SUPPORTED);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn UnhookWinEvent(_hook: usize) -> i32 {
    set_error(6); // ERROR_INVALID_HANDLE
    0
}

/// Tells the event's listeners, of which there are none.
#[unsafe(no_mangle)]
pub extern "system" fn NotifyWinEvent(_event: u32, _hwnd: usize, _object: i32, _child: i32) {}
