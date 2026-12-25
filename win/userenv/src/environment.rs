//! The environment a user's programs start with.
//!
//! OpOS keeps no variables for the system or its user: a process has those
//! of the one that started it, the first the kernel's
//! (kernel/src/proc/params.rs). So this environment is what this process has
//! under the names Windows always sets, and the folders that are missing.
//! With `inherit` everything else this process has is there too. Without a
//! token it is the system's: nothing that is the user's own.

use crate::folders::{is_token, on_drive, profile};
use crate::sys::*;
use alloc::vec::Vec;
use opos_rtl::nls::upper;
use opos_shelltext::{from_ansi, narrow, put, put_ansi, to_ansi, utf16, wide};

const EQUALS: u16 = b'=' as u16;
const PERCENT: u16 = b'%' as u16;

/// The names of everybody's variables that programs start with.
const EVERYBODYS: [&str; 26] = [
    "ALLUSERSPROFILE", "CommonProgramFiles", "CommonProgramFiles(x86)", "CommonProgramW6432", "COMPUTERNAME", "ComSpec", "DriverData", "NUMBER_OF_PROCESSORS", "OS", "Path", "PATHEXT",
    "PROCESSOR_ARCHITECTURE", "PROCESSOR_IDENTIFIER", "PROCESSOR_LEVEL", "PROCESSOR_REVISION", "ProgramData", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "PUBLIC", "SystemDrive", "SystemRoot",
    "TEMP", "TMP", "USERNAME", "windir",
];
/// Those of the user's own.
const USERS: [&str; 6] = ["APPDATA", "HOMEDRIVE", "HOMEPATH", "LOCALAPPDATA", "USERDOMAIN", "USERPROFILE"];

/// `NAME=value` strings.
type Variables = Vec<Vec<u16>>;

/// The name of `NAME=value`, in capitals. (`=C:=C:\folder` is named `=C:`.)
fn name_of(variable: &[u16]) -> Vec<u16> {
    let end = variable.iter().skip(1).position(|&c| c == EQUALS).map_or(variable.len(), |i| i + 1);
    variable[..end].iter().map(|&c| upper(c)).collect()
}

/// The folders that are the same whether a variable names them or not.
fn folder(name: &str) -> Option<Vec<u16>> {
    let below = |path: &str| {
        let mut out = profile();
        out.extend(utf16(path));
        out
    };
    Some(match name {
        "ALLUSERSPROFILE" | "ProgramData" => on_drive(r"\ProgramData"),
        "PUBLIC" => on_drive(r"\Users\Public"),
        "USERPROFILE" => profile(),
        "APPDATA" => below(r"\AppData\Roaming"),
        "LOCALAPPDATA" => below(r"\AppData\Local"),
        _ => return None,
    })
}

/// All variables of this process.
fn own() -> Variables {
    let mut out = Variables::new();
    // SAFETY: a block of NUL-terminated strings that ends with an empty
    // one; it is freed once.
    unsafe {
        let block = GetEnvironmentStringsW();
        if block.is_null() {
            return out;
        }
        let mut at = block;
        while at.read() != 0 {
            let one = wide(at);
            at = at.add(one.len() + 1);
            out.push(one.to_vec());
        }
        FreeEnvironmentStringsW(block);
    }
    out
}

/// The environment of the user, or of the system.
fn environment(users: bool, inherit: bool) -> Variables {
    let mut out = if inherit { own() } else { Variables::new() };
    for name in EVERYBODYS.iter().chain(if users { &USERS[..] } else { &[] }) {
        let key: Vec<u16> = name.encode_utf16().map(upper).collect();
        if out.iter().any(|v| name_of(v) == key) {
            continue;
        }
        if let Some(value) = variable(name).or_else(|| folder(name)) {
            let mut one = utf16(name);
            one.push(EQUALS);
            one.extend(value);
            out.push(one);
        }
    }
    out.sort_by_cached_key(|v| name_of(v));
    out
}

/// CreateEnvironmentBlock.
///
/// # Safety
/// `block` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateEnvironmentBlock(block: *mut *mut u16, token: usize, inherit: i32) -> i32 {
    if block.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's pointer.
    unsafe { block.write(core::ptr::null_mut()) };
    if token != 0 && !is_token(token) {
        return 0;
    }
    let mut text = Vec::new();
    for one in environment(token != 0, inherit != 0) {
        text.extend(one);
        text.push(0);
    }
    // SAFETY: the new block takes the strings and the empty one at the end.
    unsafe {
        let to = LocalAlloc(0, (text.len() + 1) * size_of::<u16>());
        if to.is_null() {
            return 0;
        }
        core::ptr::copy_nonoverlapping(text.as_ptr(), to, text.len());
        to.add(text.len()).write(0);
        block.write(to);
    }
    1
}

/// DestroyEnvironmentBlock.
///
/// # Safety
/// `block` is null or CreateEnvironmentBlock's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DestroyEnvironmentBlock(block: *mut u16) -> i32 {
    if block.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's word.
    unsafe { LocalFree(block) };
    1
}

/// `text` with the user's (or the system's) variables for their `%NAME%`.
fn expanded(text: &[u16], users: bool) -> Vec<u16> {
    let variables = environment(users, false);
    let value = |name: &[u16]| {
        let name: Vec<u16> = name.iter().map(|&c| upper(c)).collect();
        variables.iter().find(|v| name_of(v) == name).map(|v| &v[name.len() + 1..])
    };
    let (mut out, mut rest) = (Vec::new(), text);
    while let Some(start) = rest.iter().position(|&c| c == PERCENT) {
        out.extend(&rest[..start]);
        rest = &rest[start..];
        let end = rest.iter().skip(1).position(|&c| c == PERCENT).map(|i| i + 1);
        match end.and_then(|end| Some((end, value(&rest[1..end])?))) {
            Some((end, value)) => {
                out.extend(value);
                rest = &rest[end + 1..];
            }
            None => {
                // Not a variable: the next `%` may begin one.
                let next = end.unwrap_or(rest.len());
                out.extend(&rest[..next]);
                rest = &rest[next..];
            }
        }
    }
    out.extend(rest);
    out
}

/// ExpandEnvironmentStringsForUserW.
///
/// # Safety
/// `text` is null or NUL-terminated; `to` takes `size` characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExpandEnvironmentStringsForUserW(token: usize, text: *const u16, to: *mut u16, size: u32) -> i32 {
    if text.is_null() || to.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    if token != 0 && !is_token(token) {
        return 0;
    }
    // SAFETY: the caller's string and buffer; the answer fits.
    unsafe {
        let out = expanded(wide(text), token != 0);
        if out.len() >= size as usize {
            return fail(ERROR_INSUFFICIENT_BUFFER);
        }
        put(to, &out);
    }
    1
}

/// ExpandEnvironmentStringsForUserA.
///
/// # Safety
/// `text` is null or NUL-terminated; `to` takes `size` characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExpandEnvironmentStringsForUserA(token: usize, text: *const u8, to: *mut u8, size: u32) -> i32 {
    if text.is_null() || to.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    if token != 0 && !is_token(token) {
        return 0;
    }
    // SAFETY: the caller's string and buffer; the answer fits.
    unsafe {
        let out = to_ansi(&expanded(&from_ansi(narrow(text)), token != 0));
        if out.len() >= size as usize {
            return fail(ERROR_INSUFFICIENT_BUFFER);
        }
        put_ansi(to, &out);
    }
    1
}
