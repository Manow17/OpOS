//! `GetTokenInformation`: structures of which some have pointers into the
//! same buffer. The user's groups and the rest are in
//! `opos_rtl::security::accounts`.
//!
//! Measured on Windows: too small a buffer is ERROR_INSUFFICIENT_BUFFER,
//! but for the elevation and the linked token any size but the right one is
//! ERROR_BAD_LENGTH.

use super::*;
use crate::fail;
use alloc::vec;
use alloc::vec::Vec;
use opos_rtl::security::{accounts, acl};

const ERROR_BAD_LENGTH: u32 = 24;
const ERROR_NO_SUCH_LOGON_SESSION: u32 = 1312;
const ERROR_PRIVILEGE_NOT_HELD: u32 = 1314;

/// TOKEN_INFORMATION_CLASS.
const USER: u32 = 1;
const GROUPS: u32 = 2;
const PRIVILEGES: u32 = 3;
const OWNER: u32 = 4;
const PRIMARY_GROUP: u32 = 5;
const DEFAULT_DACL: u32 = 6;
const SOURCE: u32 = 7;
const TYPE: u32 = 8;
const IMPERSONATION_LEVEL: u32 = 9;
const STATISTICS: u32 = 10;
const RESTRICTED_SIDS: u32 = 11;
const SESSION_ID: u32 = 12;
const SANDBOX_INERT: u32 = 15;
const ORIGIN: u32 = 17;
const ELEVATION_TYPE: u32 = 18;
const LINKED_TOKEN: u32 = 19;
const ELEVATION: u32 = 20;
const HAS_RESTRICTIONS: u32 = 21;
const VIRTUALIZATION_ALLOWED: u32 = 23;
const VIRTUALIZATION_ENABLED: u32 = 24;
const INTEGRITY_LEVEL: u32 = 25;
const UI_ACCESS: u32 = 26;
const MANDATORY_POLICY: u32 = 27;
const LOGON_SID: u32 = 28;
const IS_APP_CONTAINER: u32 = 29;
const CAPABILITIES: u32 = 30;
const APP_CONTAINER_SID: u32 = 31;
const APP_CONTAINER_NUMBER: u32 = 32;

/// The session a program runs in, as `ProcessIdToSessionId` has it.
const SESSION: u32 = 1;
/// SE_GROUP_LOGON_ID and what goes with it.
const LOGON_ATTRIBUTES: u32 = 0xC000_0007;
const INTEGRITY_ATTRIBUTES: u32 = 0x60;
/// Enabled, and enabled by default.
const ENABLED: u32 = 2;
const BY_DEFAULT: u32 = 1;

fn number(n: u32) -> Vec<u8> {
    n.to_le_bytes().to_vec()
}

/// SID_AND_ATTRIBUTES for SIDs that follow them, after a head of `head`
/// bytes in a buffer at `base`.
fn sids_and_attributes(base: usize, head: Vec<u8>, sids: &[(Vec<u8>, u32)]) -> Vec<u8> {
    let mut at = base + head.len() + 16 * sids.len();
    let mut out = head;
    for (sid, attributes) in sids {
        out.extend_from_slice(&at.to_le_bytes());
        out.extend_from_slice(&u64::from(*attributes).to_le_bytes());
        at += sid.len();
    }
    sids.iter().for_each(|s| out.extend_from_slice(&s.0));
    out
}

/// TOKEN_GROUPS.
fn groups(base: usize, sids: &[(Vec<u8>, u32)]) -> Vec<u8> {
    sids_and_attributes(base, (sids.len() as u64).to_le_bytes().to_vec(), sids)
}

/// One pointer to what follows it.
fn pointer_to(base: usize, what: &[u8]) -> Vec<u8> {
    [&(base + 8).to_le_bytes()[..], what].concat()
}

/// TOKEN_PRIVILEGES.
fn privileges(token: &State) -> Vec<u8> {
    let (held, enabled) = (token.held.load(Ordering::Acquire), token.enabled.load(Ordering::Acquire));
    let mut out = number(held.count_ones());
    for n in privilege::numbers(held) {
        let bit = |set: privilege::Set, attribute| if set & 1 << n != 0 { attribute } else { 0 };
        let attributes = bit(enabled, ENABLED) | bit(privilege::DEFAULT, BY_DEFAULT);
        [n, 0, attributes].iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
    }
    out
}

/// What new objects get: the user, administrators and the system may do
/// everything.
fn default_dacl() -> Vec<u8> {
    const GENERIC_ALL: u32 = 0x1000_0000;
    let system = opos_rtl::security::sid::new(5, &[18]);
    acl::build(&[accounts::user(), accounts::administrators(), system].map(|sid| acl::ace(acl::ALLOWED, 0, GENERIC_ALL, &sid))).unwrap_or_default()
}

/// TOKEN_STATISTICS.
fn statistics(token: &State) -> Vec<u8> {
    const NEVER: u64 = i64::MAX as u64;
    const DYNAMIC: u32 = 4096;
    let luid = |id: Luid| u64::from(id.high as u32) << 32 | u64::from(id.low);
    let modified = luid(token.id) + u64::from(token.changes.load(Ordering::Acquire));
    let counts = [token.kind, token.level, DYNAMIC, 0, accounts::groups().len() as u32, token.held.load(Ordering::Acquire).count_ones()];
    let mut out: Vec<u8> = [luid(token.id), accounts::LOGON.into(), NEVER].iter().flat_map(|v| v.to_le_bytes()).collect();
    out.extend(counts.iter().flat_map(|v| v.to_le_bytes()));
    out.extend_from_slice(&modified.to_le_bytes());
    out
}

/// The structure of a class for a buffer at `base`.
fn structure(token: &State, class: u32, base: usize) -> Result<Vec<u8>, u32> {
    const TOKEN_ELEVATION_TYPE_DEFAULT: u32 = 1;
    const NO_WRITE_UP_AND_NEW_PROCESS_MIN: u32 = 3;
    /// The system's logon, which starts the user's.
    const SYSTEM_LOGON: u64 = 0x3E7;
    Ok(match class {
        USER => sids_and_attributes(base, Vec::new(), &[(accounts::user(), 0)]),
        GROUPS => groups(base, &accounts::groups()),
        PRIVILEGES => privileges(token),
        OWNER => pointer_to(base, &accounts::administrators()),
        PRIMARY_GROUP => pointer_to(base, &accounts::primary_group()),
        DEFAULT_DACL => pointer_to(base, &default_dacl()),
        SOURCE => [&b"User32 \0"[..], &u64::from(accounts::LOGON).to_le_bytes()].concat(),
        TYPE => number(token.kind),
        IMPERSONATION_LEVEL if token.kind() == Kind::Impersonation => number(token.level),
        STATISTICS => statistics(token),
        RESTRICTED_SIDS | CAPABILITIES => groups(base, &[]),
        SESSION_ID => number(SESSION),
        SANDBOX_INERT | VIRTUALIZATION_ALLOWED | VIRTUALIZATION_ENABLED | UI_ACCESS | IS_APP_CONTAINER | APP_CONTAINER_NUMBER => number(0),
        ORIGIN => SYSTEM_LOGON.to_le_bytes().to_vec(),
        ELEVATION_TYPE => number(TOKEN_ELEVATION_TYPE_DEFAULT),
        LINKED_TOKEN => return Err(ERROR_NO_SUCH_LOGON_SESSION),
        ELEVATION => number(1),
        HAS_RESTRICTIONS => vec![0],
        INTEGRITY_LEVEL => sids_and_attributes(base, Vec::new(), &[(accounts::integrity(), INTEGRITY_ATTRIBUTES)]),
        MANDATORY_POLICY => number(NO_WRITE_UP_AND_NEW_PROCESS_MIN),
        LOGON_SID => groups(base, &[(accounts::logon(), LOGON_ATTRIBUTES)]),
        APP_CONTAINER_SID => vec![0; 8],
        _ => return Err(ERROR_INVALID_PARAMETER),
    })
}

/// # Safety
/// `out` is null or has `size` bytes, `needed` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTokenInformation(token: usize, class: u32, out: *mut u8, size: u32, needed: *mut u32) -> i32 {
    if needed.is_null() {
        return fail(ERROR_NOACCESS);
    }
    let exact = match class {
        LINKED_TOKEN => Some(8),
        ELEVATION => Some(4),
        _ => None,
    };
    let bytes = with(token, |t| match exact {
        Some(length) if length != size => {
            // SAFETY: the caller's variable.
            unsafe { *needed = length };
            Err(ERROR_BAD_LENGTH)
        }
        _ => structure(t, class, out as usize),
    });
    let bytes = match bytes.and_then(|b| b) {
        Ok(bytes) => bytes,
        Err(error) => return fail(error),
    };
    // SAFETY: the caller's contract.
    unsafe {
        *needed = bytes.len() as u32;
        if out.is_null() || (size as usize) < bytes.len() {
            return fail(ERROR_INSUFFICIENT_BUFFER);
        }
        out.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
    }
    1
}

/// What a token has cannot be changed but for its privileges: a lower
/// integrity level, say, would protect from nothing.
#[unsafe(no_mangle)]
pub extern "system" fn SetTokenInformation(token: usize, class: u32, _info: *const u8, _size: u32) -> i32 {
    /// The classes Windows can set.
    const CAN_BE_SET: [u32; 9] = [OWNER, PRIMARY_GROUP, DEFAULT_DACL, SESSION_ID, ORIGIN, VIRTUALIZATION_ALLOWED, VIRTUALIZATION_ENABLED, INTEGRITY_LEVEL, MANDATORY_POLICY];
    match with(token, |_| ()) {
        Err(error) => fail(error),
        Ok(()) if class == SESSION_ID => fail(ERROR_PRIVILEGE_NOT_HELD),
        Ok(()) if CAN_BE_SET.contains(&class) => fail(ERROR_NOT_SUPPORTED),
        Ok(()) => fail(ERROR_INVALID_PARAMETER),
    }
}

/// # Safety
/// `sid` points at a SID or is null, `member` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CheckTokenMembership(token: usize, sid: *const u8, member: *mut i32) -> i32 {
    const ERROR_NO_IMPERSONATION_TOKEN: u32 = 1309;
    const ERROR_INVALID_SID: u32 = 1337;
    if sid.is_null() || member.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's contract.
    unsafe {
        *member = 0;
        if token != 0 {
            match with(token, |t| t.kind()) {
                Ok(Kind::Impersonation) => {}
                Ok(Kind::Primary) => return fail(ERROR_NO_IMPERSONATION_TOKEN),
                Err(error) => return fail(error),
            }
        }
        let Some(sid) = opos_rtl::security::raw::sid_at(sid) else { return fail(ERROR_INVALID_SID) };
        *member = accounts::is_member(sid).into();
    }
    1
}

/// No token is restricted: none can be made.
#[unsafe(no_mangle)]
pub extern "system" fn IsTokenRestricted(token: usize) -> i32 {
    with(token, |_| 0).unwrap_or_else(fail)
}
