//! Opening and copying tokens, threads that act for someone, and starting
//! programs for someone. That someone is always the user.

use super::*;
use crate::fail;
use crate::nt::{CreateProcessA, CreateProcessW, GetCurrentThreadId, GetNamedPipeInfo, GetProcessId, GetThreadId};
use crate::reg::inherit;

const ERROR_LOGON_FAILURE: u32 = 1326;

fn result(result: Result<(), u32>) -> i32 {
    result.map_or_else(fail, |()| 1)
}

/// The token of this process; of another one a token like its own (what
/// that process changed in its token is not seen).
///
/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenProcessToken(process: usize, _access: u32, out: *mut usize) -> i32 {
    if out.is_null() {
        return fail(ERROR_NOACCESS);
    }
    // SAFETY: plain calls.
    let (id, own) = unsafe { (GetProcessId(process), GetProcessId(CURRENT_PROCESS)) };
    if process == 0 || id == 0 {
        return fail(ERROR_INVALID_HANDLE);
    }
    let token = if id == own { of_process().and_then(another) } else { create(Kind::Primary, 0, privilege::HELD, privilege::DEFAULT, false) };
    // SAFETY: the caller's variable.
    result(token.map(|handle| unsafe { *out = handle }))
}

/// The token a thread has instead of the process's. Only the calling
/// thread's is known; of others it is said that they have none.
///
/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenThreadToken(thread: usize, _access: u32, _as_self: i32, out: *mut usize) -> i32 {
    if out.is_null() {
        return fail(ERROR_NOACCESS);
    }
    let known = |this| if this { of_thread() } else { None };
    let token = this_thread(thread).and_then(|this| known(this).ok_or(ERROR_NO_TOKEN)).and_then(another);
    // SAFETY: the caller's variable.
    result(token.map(|handle| unsafe { *out = handle }))
}

/// Whether a handle is one of the calling thread.
fn this_thread(thread: usize) -> Result<bool, u32> {
    // SAFETY: plain calls.
    let (id, own) = unsafe { (GetThreadId(thread), GetCurrentThreadId()) };
    if thread == 0 || id == 0 { Err(ERROR_INVALID_HANDLE) } else { Ok(id == own) }
}

// ---------------------------------------------------------------- copies ----

/// A new token with the privileges of another.
fn copy(token: usize, kind: Kind, level: u32, inherit: bool) -> Result<usize, u32> {
    let (from, from_level, held, enabled) = with(token, |t| (t.kind(), t.level, t.held.load(Ordering::Acquire), t.enabled.load(Ordering::Acquire)))?;
    // Who may act for someone only so far cannot get further by a copy.
    let raised = from == Kind::Impersonation && (level > from_level || (kind == Kind::Primary && from_level < SECURITY_IMPERSONATION));
    if level > HIGHEST_LEVEL || raised {
        return Err(ERROR_BAD_IMPERSONATION_LEVEL);
    }
    create(kind, if kind == Kind::Primary { 0 } else { level }, held, enabled, inherit)
}

/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DuplicateToken(token: usize, level: u32, out: *mut usize) -> i32 {
    if out.is_null() {
        return fail(ERROR_NOACCESS);
    }
    // SAFETY: the caller's variable.
    result(copy(token, Kind::Impersonation, level, false).map(|handle| unsafe { *out = handle }))
}

/// # Safety
/// `attributes` is null or a SECURITY_ATTRIBUTES, `out` is null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DuplicateTokenEx(token: usize, _access: u32, attributes: *const u8, level: u32, kind: u32, out: *mut usize) -> i32 {
    if out.is_null() {
        return fail(ERROR_NOACCESS);
    }
    let kind = match kind {
        1 => Kind::Primary,
        2 => Kind::Impersonation,
        _ => return fail(ERROR_INVALID_PARAMETER),
    };
    // SAFETY: the caller's variable.
    result(copy(token, kind, level, inherit(attributes)).map(|handle| unsafe { *out = handle }))
}

/// Refused: nothing would hold a program to the fewer rights of such a
/// token.
#[unsafe(no_mangle)]
pub extern "system" fn CreateRestrictedToken(
    token: usize,
    _flags: u32,
    _disabled: u32,
    _sids_to_disable: *const u8,
    _deleted: u32,
    _privileges_to_delete: *const u8,
    _restricted: u32,
    _sids_to_restrict: *const u8,
    _out: *mut usize,
) -> i32 {
    fail(with(token, |_| ERROR_NOT_SUPPORTED).unwrap_or_else(|error| error))
}

// --------------------------------------------------------- impersonation ----

/// Gives this thread a copy of a token to act with.
fn act_with(token: usize, level: u32) -> Result<(), u32> {
    copy(token, Kind::Impersonation, level, false).map(set_of_thread)
}

#[unsafe(no_mangle)]
pub extern "system" fn ImpersonateSelf(level: u32) -> i32 {
    result(act_with(PROCESS_TOKEN, level))
}

#[unsafe(no_mangle)]
pub extern "system" fn ImpersonateLoggedOnUser(token: usize) -> i32 {
    let level = with(token, |t| if t.kind() == Kind::Primary { SECURITY_IMPERSONATION } else { t.level });
    result(level.and_then(|level| act_with(token, level)))
}

/// The one at the other end of a pipe is the user as well. That it has
/// written something first, which Windows wants, is not checked.
#[unsafe(no_mangle)]
pub extern "system" fn ImpersonateNamedPipeClient(pipe: usize) -> i32 {
    const PIPE_SERVER_END: u32 = 1;
    const ERROR_INVALID_FUNCTION: u32 = 1;
    let (mut flags, none) = (0, core::ptr::null_mut());
    // SAFETY: valid out pointers; the kernel checks the handle.
    if unsafe { GetNamedPipeInfo(pipe, &mut flags, none, none, none) } == 0 {
        return fail(ERROR_INVALID_HANDLE);
    }
    if flags & PIPE_SERVER_END == 0 {
        return fail(ERROR_INVALID_FUNCTION);
    }
    ImpersonateSelf(SECURITY_IMPERSONATION)
}

/// Refused: a thread would keep all its rights and think it had none.
#[unsafe(no_mangle)]
pub extern "system" fn ImpersonateAnonymousToken(thread: usize) -> i32 {
    fail(this_thread(thread).map_or_else(|error| error, |_| ERROR_ACCESS_DENIED))
}

#[unsafe(no_mangle)]
pub extern "system" fn RevertToSelf() -> i32 {
    set_of_thread(0);
    1
}

/// Only for the calling thread: another one's token cannot be reached.
///
/// # Safety
/// `thread` is null or points at a thread's handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadToken(thread: *const usize, token: usize) -> i32 {
    // SAFETY: the caller's contract.
    let this = if thread.is_null() { Ok(true) } else { this_thread(unsafe { *thread }) };
    result(this.and_then(|this| {
        if !this {
            return Err(ERROR_NOT_SUPPORTED);
        }
        if token == 0 {
            set_of_thread(0);
            return Ok(());
        }
        if with(token, |t| t.kind())? == Kind::Primary {
            return Err(ERROR_BAD_TOKEN_TYPE);
        }
        another(token).map(set_of_thread)
    }))
}

// ------------------------------------------------ logons and programs ----

/// Nobody can log on: the user has no password that could be checked, and
/// there are no other accounts.
#[unsafe(no_mangle)]
pub extern "system" fn LogonUserW(_user: *const u16, _domain: *const u16, _password: *const u16, _kind: u32, _provider: u32, _token: *mut usize) -> i32 {
    fail(ERROR_LOGON_FAILURE)
}

#[unsafe(no_mangle)]
pub extern "system" fn LogonUserA(_user: *const u8, _domain: *const u8, _password: *const u8, _kind: u32, _provider: u32, _token: *mut usize) -> i32 {
    fail(ERROR_LOGON_FAILURE)
}

/// As for [`LogonUserW`].
#[unsafe(no_mangle)]
pub extern "system" fn CreateProcessWithLogonW(
    _user: *const u16,
    _domain: *const u16,
    _password: *const u16,
    _logon_flags: u32,
    _app: *const u16,
    _line: *mut u16,
    _flags: u32,
    _environment: *const u8,
    _directory: *const u16,
    _startup: *const u8,
    _information: *mut u8,
) -> i32 {
    fail(ERROR_LOGON_FAILURE)
}

/// Whether a program can be started with `token`, or 0 for the caller's: the
/// user's every token is the same, but a new process has every privilege
/// again, so one that lost some cannot be given to it.
fn may_start(token: usize) -> Result<(), u32> {
    if token == 0 {
        return Ok(());
    }
    match with(token, |t| (t.kind(), t.held.load(Ordering::Acquire)))? {
        (Kind::Primary, privilege::HELD) => Ok(()),
        (Kind::Primary, _) => Err(ERROR_NOT_SUPPORTED),
        (Kind::Impersonation, _) => Err(ERROR_ACCESS_DENIED),
    }
}

/// Starts a program as the user.
///
/// # Safety
/// As for `CreateProcessW`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateProcessAsUserW(
    token: usize,
    app: *const u16,
    line: *mut u16,
    process: *const u8,
    thread: *const u8,
    inherit: i32,
    flags: u32,
    environment: *const u8,
    directory: *const u16,
    startup: *const u8,
    information: *mut u8,
) -> i32 {
    match may_start(token) {
        // SAFETY: the caller's contract.
        Ok(()) => unsafe { CreateProcessW(app, line, process, thread, inherit, flags, environment, directory, startup, information) },
        Err(error) => fail(error),
    }
}

/// Starts a program as the user.
///
/// # Safety
/// As for `CreateProcessA`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateProcessAsUserA(
    token: usize,
    app: *const u8,
    line: *mut u8,
    process: *const u8,
    thread: *const u8,
    inherit: i32,
    flags: u32,
    environment: *const u8,
    directory: *const u8,
    startup: *const u8,
    information: *mut u8,
) -> i32 {
    match may_start(token) {
        // SAFETY: the caller's contract.
        Ok(()) => unsafe { CreateProcessA(app, line, process, thread, inherit, flags, environment, directory, startup, information) },
        Err(error) => fail(error),
    }
}
