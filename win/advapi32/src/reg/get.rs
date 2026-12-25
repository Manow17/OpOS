//! `RegGetValue`: a value of a type the caller names, strings terminated and
//! expanded.

use super::*;

const ERROR_DATATYPE_MISMATCH: u32 = 1629;
const ERROR_UNSUPPORTED_TYPE: u32 = 1630;

const RRF_RT_REG_NONE: u32 = 0x0001;
const RRF_RT_REG_SZ: u32 = 0x0002;
const RRF_RT_REG_EXPAND_SZ: u32 = 0x0004;
const RRF_RT_REG_BINARY: u32 = 0x0008;
const RRF_RT_REG_DWORD: u32 = 0x0010;
const RRF_RT_REG_MULTI_SZ: u32 = 0x0020;
const RRF_RT_REG_QWORD: u32 = 0x0040;
const RRF_RT_DWORD: u32 = RRF_RT_REG_BINARY | RRF_RT_REG_DWORD;
const RRF_RT_QWORD: u32 = RRF_RT_REG_BINARY | RRF_RT_REG_QWORD;
const RRF_RT_ANY: u32 = 0xFFFF;
const RRF_SUBKEY_WOW6464KEY: u32 = 0x0001_0000;
const RRF_SUBKEY_WOW6432KEY: u32 = 0x0002_0000;
const RRF_NOEXPAND: u32 = 0x1000_0000;
const RRF_ZEROONFAILURE: u32 = 0x2000_0000;

/// Whether RegGetValue's flags accept a value of type `t` and size `len`.
/// The size counts only for binary data that is asked for as a number.
fn restrict(flags: u32, t: u32, len: usize) -> Result<(), u32> {
    let wanted = flags & RRF_RT_ANY;
    let bit = match t {
        REG_NONE => RRF_RT_REG_NONE,
        REG_SZ => RRF_RT_REG_SZ,
        REG_EXPAND_SZ => RRF_RT_REG_EXPAND_SZ,
        REG_BINARY => RRF_RT_REG_BINARY,
        REG_DWORD => RRF_RT_REG_DWORD,
        REG_MULTI_SZ => RRF_RT_REG_MULTI_SZ,
        REG_QWORD => RRF_RT_REG_QWORD,
        _ => 0,
    };
    if wanted != RRF_RT_ANY && wanted & bit == 0 {
        return Err(ERROR_UNSUPPORTED_TYPE);
    }
    let longest = match wanted {
        RRF_RT_DWORD => 4,
        RRF_RT_QWORD => 8,
        _ => usize::MAX,
    };
    if t == REG_BINARY && len > longest { Err(ERROR_DATATYPE_MISMATCH) } else { Ok(()) }
}

/// RegGetValue, as Windows does it (measured): the value is read as
/// RegQueryValueEx reads it, into the caller's buffer. Then:
///
/// * strings get the terminator they lack (whole characters, and two NULs
///   for REG_MULTI_SZ); a size query, or a buffer too small for the
///   string, reports one character more than the string has;
/// * REG_EXPAND_SZ (unless RRF_NOEXPAND) is reported as REG_SZ and expanded
///   over the raw string in the buffer; the size is the larger of the raw
///   and the expanded string (ANSI: the expansion counts one byte extra, as
///   ExpandEnvironmentStringsA's result does), and when the expansion does
///   not fit only its first character (a NUL) is written;
/// * a value of another type than asked for is delivered all the same, but
///   the error says so;
/// * a missing value has the type REG_NONE, and its size is 0 if only that
///   is asked for. A missing key leaves both alone.
#[allow(clippy::too_many_arguments)]
unsafe fn get_value(h: Hkey, sub: &[u16], name: &[u16], flags: u32, kind: *mut u32, data: *mut u8, size: *mut u32, ansi: bool) -> u32 {
    if flags & RRF_RT_ANY == 0
        || (!data.is_null() && size.is_null())
        || flags & (RRF_SUBKEY_WOW6464KEY | RRF_SUBKEY_WOW6432KEY) == (RRF_SUBKEY_WOW6464KEY | RRF_SUBKEY_WOW6432KEY)
    {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's contract.
    let room = if size.is_null() { 0 } else { unsafe { *size } } as usize;
    let unit = if ansi { 1 } else { 2 };
    let mut accepted = Ok(());
    // SAFETY (for the closure): `data` holds `room` bytes; `kind` and `size`
    // are writable or null.
    let result = (|| -> Result<u32, u32> {
        let k = Sub::open(h, sub, KEY_QUERY_VALUE)?;
        let (t, d) = query(k.handle, name).inspect_err(|_| {
            // SAFETY: see above.
            unsafe {
                if !kind.is_null() {
                    *kind = REG_NONE;
                }
                if data.is_null() && !size.is_null() {
                    *size = 0;
                }
            }
        })?;
        let expanding = t == REG_EXPAND_SZ && flags & RRF_NOEXPAND == 0;
        let shown = if expanding { REG_SZ } else { t };
        let d = Data::new(t, d, ansi);
        accepted = restrict(flags, shown, d.out.len());
        let put_size = |n: usize| {
            if !size.is_null() {
                // SAFETY: see above.
                unsafe { *size = n as u32 };
            }
        };
        if !kind.is_null() {
            // SAFETY: see above.
            unsafe { *kind = shown };
        }
        let fits = !data.is_null() && d.out.len() <= room;
        if expanding {
            let wide = expand(&d.wide);
            let (text, needed) = if ansi {
                let a = w2a(&wide);
                let n = a.len() + 1;
                (a, n)
            } else {
                let w = bytes(&wide);
                let n = w.len();
                (w, n)
            };
            let reported = d.out.len().max(needed);
            put_size(reported);
            if !fits {
                return if data.is_null() { Ok(ERROR_SUCCESS) } else { Err(ERROR_MORE_DATA) };
            }
            // SAFETY: see above; everything placed fits in `room`.
            unsafe {
                d.place(data, room);
                if needed > room {
                    core::ptr::write_bytes(data, 0, unit);
                    return Err(ERROR_MORE_DATA);
                }
                core::ptr::copy_nonoverlapping(text.as_ptr(), data, text.len());
            }
            put_size(d.out.len().max(text.len()));
            return Ok(ERROR_SUCCESS);
        }
        if !is_string(t) {
            put_size(d.out.len());
            if data.is_null() {
                return Ok(ERROR_SUCCESS);
            }
            if !fits {
                return Err(ERROR_MORE_DATA);
            }
            // SAFETY: see above.
            unsafe { d.place(data, room) };
            return Ok(ERROR_SUCCESS);
        }
        // Half a character at the end of the data is not part of the
        // string (as on Windows).
        let whole = d.out.len() - d.out.len() % unit;
        if !fits {
            put_size(whole + unit);
            return if data.is_null() { Ok(ERROR_SUCCESS) } else { Err(ERROR_MORE_DATA) };
        }
        // SAFETY: see above.
        unsafe { d.place(data, room) };
        let mut out = d.out.clone();
        out.truncate(whole);
        let nuls = if t == REG_MULTI_SZ { 2 } else { 1 };
        while out.len() < nuls * unit || out[out.len() - nuls * unit..].iter().any(|&b| b != 0) {
            out.extend_from_slice(&[0, 0][..unit]);
        }
        put_size(out.len());
        if out.len() > room {
            return Err(ERROR_MORE_DATA);
        }
        // SAFETY: see above.
        unsafe { core::ptr::copy_nonoverlapping(out.as_ptr(), data, out.len()) };
        Ok(ERROR_SUCCESS)
    })();
    match accepted.and(result) {
        Ok(r) => r,
        Err(e) => {
            if flags & RRF_ZEROONFAILURE != 0 && !data.is_null() {
                // SAFETY: the caller's buffer holds `room` bytes.
                unsafe { core::ptr::write_bytes(data, 0, room as usize) };
            }
            e
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegGetValueW(h: Hkey, sub: *const u16, name: *const u16, flags: u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32 {
    // SAFETY: the caller passes valid pointers or null.
    unsafe { get_value(h, wstr(sub), wstr(name), flags, kind, data, size, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegGetValueA(h: Hkey, sub: *const u8, name: *const u8, flags: u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32 {
    // SAFETY: the caller passes valid pointers or null.
    unsafe { get_value(h, &astr(sub), &astr(name), flags, kind, data, size, true) }
}
