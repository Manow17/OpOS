//! GUIDs, CLSIDs and ProgIDs as text, and new GUIDs.
//!
//! Measured on Windows 11 (win/tests/c/comnames.c):
//!
//! * text that is no GUID fails, but what came before the mistake is already
//!   in the program's GUID; IIDFromString looks at the length first;
//! * CLSIDFromString also takes a ProgID. It gives 0 if there is none, and
//!   leaves the GUID alone if there is no text at all. CLSIDFromProgID gives
//!   0 with every error, and follows the class's TreatAs keys;
//! * a ProgID without a CLSID key goes on to the one its CurVer key names,
//!   ten names at most;
//! * ProgIDFromCLSID asks the class that TreatAs leads to, then its own.
//!
//! Classes are the keys under `Software\Classes`, the user's before the
//! machine's.

use crate::registry::{self, ERROR_FILE_NOT_FOUND};
use crate::sys::*;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null_mut;
use opos_com::Guid;

/// CurVer keys followed, and TreatAs keys (Windows notices circles there,
/// and follows any line).
const MOST_VERSIONS: usize = 10;
const MOST_TREAT_AS: usize = 1000;

const NO_GUID: Guid = Guid { a: 0, b: 0, c: 0, d: [0; 8] };

// --------------------------------------------------------------- text ----

/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` and a NUL.
pub fn guid_text(g: &Guid) -> [u16; 39] {
    let mut bytes = [0; 16];
    bytes[..4].copy_from_slice(&g.a.to_be_bytes());
    bytes[4..6].copy_from_slice(&g.b.to_be_bytes());
    bytes[6..8].copy_from_slice(&g.c.to_be_bytes());
    bytes[8..].copy_from_slice(&g.d);
    let mut text = [0; 39];
    let mut at = 0;
    let mut put = |c: u8| {
        text[at] = u16::from(c);
        at += 1;
    };
    put(b'{');
    for (i, b) in bytes.into_iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            put(b'-');
        }
        for digit in [b >> 4, b & 15] {
            put(b"0123456789ABCDEF"[usize::from(digit)]);
        }
    }
    put(b'}');
    text
}

/// Reads such a text into `out`, piece by piece as Windows does; false if
/// there is a mistake in it, with the pieces before that written.
pub fn parse(text: &[u16], out: &mut Guid) -> bool {
    let is = |at: usize, c: u8| text.get(at) == Some(&u16::from(c));
    // The number of `n` digits at `at` (Err: as far as it goes), with a `-`
    // after it if `dash`.
    let number = |at: usize, n: usize, dash: bool| {
        let mut v = 0;
        for &c in text[at.min(text.len())..].iter().chain([&0; 8]).take(n) {
            let Some(digit) = char::from_u32(c.into()).and_then(|c| c.to_digit(16)) else { return Err(v) };
            v = v << 4 | digit;
        }
        if dash && !is(at + n, b'-') { Err(v) } else { Ok(v) }
    };
    let mut rest = || {
        out.a = number(1, 8, true).map_err(|v| out.a = v)?;
        out.b = number(10, 4, true).map_err(drop)? as u16;
        out.c = number(15, 4, true).map_err(drop)? as u16;
        out.d[0] = number(20, 2, false).map_err(drop)? as u8;
        out.d[1] = number(22, 2, true).map_err(drop)? as u8;
        for i in 0..6 {
            out.d[2 + i] = number(25 + 2 * i, 2, false).map_err(drop)? as u8;
        }
        Ok::<_, ()>(())
    };
    is(0, b'{') && rest().is_ok() && is(37, b'}') && text.len() == 38
}

/// StringFromGUID2: the units written with the NUL, or 0 if `room` units are
/// not enough.
///
/// # Safety
/// `g` is null or points to a GUID, `out` is null or takes `room` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StringFromGUID2(g: *const Guid, out: *mut u16, room: i32) -> i32 {
    if g.is_null() || out.is_null() || room < 39 {
        return 0;
    }
    // SAFETY: the caller's contract.
    unsafe { out.cast::<[u16; 39]>().write(guid_text(&*g)) };
    39
}

/// StringFromCLSID: the text in task memory.
///
/// # Safety
/// `g` is null or points to a GUID, `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StringFromCLSID(g: *const Guid, out: *mut *mut u16) -> i32 {
    if g.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe { give(&guid_text(&*g), out) }
}

/// StringFromIID: the same.
///
/// # Safety
/// As StringFromCLSID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StringFromIID(g: *const Guid, out: *mut *mut u16) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { StringFromCLSID(g, out) }
}

/// Gives a copy of `text` (with its NUL) in task memory.
unsafe fn give(text: &[u16], out: *mut *mut u16) -> i32 {
    let p = opos_com::alloc(size_of_val(text)).cast::<u16>();
    // SAFETY: the caller's `out`; the block is as long as the text.
    unsafe {
        out.write(p);
        if p.is_null() {
            return E_OUTOFMEMORY;
        }
        p.copy_from_nonoverlapping(text.as_ptr(), text.len());
    }
    S_OK
}

/// IIDFromString: no text is the GUID of zeros.
///
/// # Safety
/// `text` is null or NUL-terminated, `out` is null or takes a GUID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IIDFromString(text: *const u16, out: *mut Guid) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe {
        if text.is_null() {
            out.write(NO_GUID);
            return S_OK;
        }
        let text = wide(text);
        if text.len() != 38 {
            return E_INVALIDARG;
        }
        if parse(text, &mut *out) { S_OK } else { CO_E_IIDSTRING }
    }
}

// ----------------------------------------------------------- registry ----

/// What the registry says about a key of `Software\Classes`.
enum Found {
    /// Its default value without the NUL; empty if it has none.
    Text(Vec<u16>),
    /// The default value is no text.
    Other,
    Nothing,
}

/// The default value of the key `top` + `below` of `Software\Classes`, the
/// user's or else the machine's. REG_EXPAND_SZ counts only with `expand`.
fn value(top: &[u16], below: &str, expand: bool) -> Found {
    let key: Vec<u16> = top.iter().copied().chain(below.encode_utf16()).collect();
    found(registry::default(&key, expand))
}

/// The same of the key `below` of a class.
fn class_value(class: &Guid, below: &str) -> Found {
    found(registry::default(&registry::key("CLSID", class, below), true))
}

fn found(value: Option<Result<Vec<u16>, u32>>) -> Found {
    match value {
        None => Found::Nothing,
        Some(Ok(text)) => Found::Text(text),
        Some(Err(ERROR_FILE_NOT_FOUND)) => Found::Text(Vec::new()),
        Some(Err(_)) => Found::Other,
    }
}

/// What the CLSID key of a ProgID says, or of the versions CurVer leads to.
fn class_of(progid: &[u16]) -> Option<Vec<u16>> {
    if progid.is_empty() {
        return Some(Vec::new());
    }
    let mut name = progid.to_vec();
    for _ in 0..MOST_VERSIONS {
        if let Found::Text(class) = value(&name, "\\CLSID", false) {
            return Some(class);
        }
        let Found::Text(next) = value(&name, "\\CurVer", false) else { return None };
        name = next;
    }
    None
}

/// The class that stands in for `class`: where its TreatAs keys lead, as far
/// as there are such classes. None if a key is no GUID, or in a circle.
pub fn treat_as(class: &Guid) -> Option<Guid> {
    let mut class = *class;
    for _ in 0..MOST_TREAT_AS {
        let Found::Text(text) = class_value(&class, "\\TreatAs") else { return Some(class) };
        let mut next = NO_GUID;
        if !parse(&text, &mut next) || next == class {
            return None;
        }
        if matches!(class_value(&next, ""), Found::Nothing) {
            return Some(class);
        }
        class = next;
    }
    None
}

/// CLSIDFromString: a CLSID as text or a ProgID; no text is the GUID of
/// zeros.
///
/// # Safety
/// `text` is null or NUL-terminated, `out` is null or takes a GUID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CLSIDFromString(text: *const u16, out: *mut Guid) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe {
        if text.is_null() {
            out.write(NO_GUID);
            return S_OK;
        }
        let text = wide(text);
        let good = if text.first() == Some(&u16::from(b'{')) {
            parse(text, &mut *out)
        } else if let Some(class) = class_of(text) {
            parse(&class, &mut *out)
        } else {
            out.write(NO_GUID);
            false
        };
        if good { S_OK } else { CO_E_CLASSSTRING }
    }
}

/// CLSIDFromProgID.
///
/// # Safety
/// `progid` is null or NUL-terminated, `out` is null or takes a GUID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CLSIDFromProgID(progid: *const u16, out: *mut Guid) -> i32 {
    if progid.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe {
        let mut class = NO_GUID;
        let good = class_of(wide(progid)).is_some_and(|text| parse(&text, &mut class));
        let class = if good { treat_as(&class) } else { None };
        out.write(class.unwrap_or(NO_GUID));
        if class.is_some() { S_OK } else { CO_E_CLASSSTRING }
    }
}

/// CLSIDFromProgIDEx: the same (Windows could install the class here).
///
/// # Safety
/// As CLSIDFromProgID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CLSIDFromProgIDEx(progid: *const u16, out: *mut Guid) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { CLSIDFromProgID(progid, out) }
}

/// ProgIDFromCLSID: the name in task memory.
///
/// # Safety
/// `class` is null or points to a GUID, `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ProgIDFromCLSID(class: *const Guid, out: *mut *mut u16) -> i32 {
    if class.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    let class = unsafe {
        out.write(null_mut());
        *class
    };
    let own = |class: &Guid| class_value(class, "\\ProgID");
    let other = treat_as(&class).filter(|c| *c != class).map(|c| own(&c));
    let found = match other {
        Some(Found::Text(name)) if !name.is_empty() => Found::Text(name),
        _ => own(&class),
    };
    match found {
        Found::Text(mut name) => {
            name.push(0);
            // SAFETY: the caller's `out`.
            unsafe { give(&name, out) }
        }
        Found::Other => REGDB_E_READREGDB,
        Found::Nothing => REGDB_E_CLASSNOTREG,
    }
}

// ------------------------------------------------------- new and now ----

/// CoCreateGuid: a random GUID (version 4).
///
/// # Safety
/// `out` is null or takes a GUID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoCreateGuid(out: *mut Guid) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let mut g = NO_GUID;
    // SAFETY: a buffer of 16 bytes, all of them plain numbers.
    if unsafe { SystemFunction036((&raw mut g).cast::<c_void>(), size_of::<Guid>() as u32) } == 0 {
        return E_FAIL;
    }
    g.c = g.c & 0x0FFF | 0x4000;
    g.d[0] = g.d[0] & 0x3F | 0x80;
    // SAFETY: the caller's contract.
    unsafe { out.write(g) };
    S_OK
}

/// CoFileTimeNow.
///
/// # Safety
/// `out` is null or takes a FILETIME.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoFileTimeNow(out: *mut [u32; 2]) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe { GetSystemTimeAsFileTime(out) };
    S_OK
}
