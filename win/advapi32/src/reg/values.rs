//! Values of a subkey in one call (`RegSetKeyValue`, `RegDeleteKeyValue`),
//! and what is left of the 16-bit registry, where each key had one string
//! (`RegQueryValue`, `RegSetValue`): the unnamed value.

use super::*;

const ERROR_INVALID_DATA: u32 = 13;

/// Does something with a subkey of `h`, which is created if it is missing.
fn with_created(h: Hkey, sub: &[u16], f: impl FnOnce(Hkey) -> u32) -> u32 {
    if sub.is_empty() {
        return f(h);
    }
    let mut k = 0;
    let e = create_key(h, sub, &[], 0, KEY_SET_VALUE, false, &mut k, core::ptr::null_mut());
    if e != ERROR_SUCCESS {
        return e;
    }
    let e = f(k);
    close(k);
    e
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegSetKeyValueW(h: Hkey, sub: *const u16, name: *const u16, kind: u32, data: *const u8, size: u32) -> u32 {
    // SAFETY: the caller passes strings or null.
    with_created(h, unsafe { wstr(sub) }, |k| unsafe { RegSetValueExW(k, name, 0, kind, data, size) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegSetKeyValueA(h: Hkey, sub: *const u8, name: *const u8, kind: u32, data: *const u8, size: u32) -> u32 {
    // SAFETY: the caller passes strings or null.
    with_created(h, &unsafe { astr(sub) }, |k| unsafe { RegSetValueExA(k, name, 0, kind, data, size) })
}

fn delete_key_value(h: Hkey, sub: &[u16], name: &[u16]) -> u32 {
    match Sub::open(h, sub, KEY_SET_VALUE) {
        Ok(k) => delete_value(k.handle, name),
        Err(e) => e,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteKeyValueW(h: Hkey, sub: *const u16, name: *const u16) -> u32 {
    // SAFETY: the caller passes strings or null.
    unsafe { delete_key_value(h, wstr(sub), wstr(name)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteKeyValueA(h: Hkey, sub: *const u8, name: *const u8) -> u32 {
    // SAFETY: the caller passes strings or null.
    unsafe { delete_key_value(h, &astr(sub), &astr(name)) }
}

// ------------------------------------------------- the unnamed value ----

/// The unnamed value of a subkey; without one it is an empty string.
fn unnamed(h: Hkey, sub: &[u16], ansi: bool) -> Result<(u32, Data), u32> {
    let k = Sub::open(h, sub, KEY_QUERY_VALUE)?;
    let (kind, data) = match query(k.handle, &[]) {
        Err(ERROR_FILE_NOT_FOUND) => (REG_SZ, vec![0, 0]),
        r => r?,
    };
    Ok((kind, Data::new(kind, data, ansi)))
}

/// Measured on Windows: the data is handed over whatever it is, and is an
/// error if it is no string. REG_EXPAND_SZ is expanded afterwards, for which
/// there must be a buffer, and its size then counts characters.
///
/// # Safety
/// `size` is null or writable; `out` is null or has room for `*size` bytes.
unsafe fn query_unnamed(h: Hkey, sub: &[u16], out: *mut u8, size: *mut i32, ansi: bool) -> u32 {
    if !out.is_null() && size.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's variable.
    let room = if size.is_null() { 0 } else { unsafe { *size }.max(0) as usize };
    // The error for `data`, of which `shown` is the size.
    let give = |data: &[u8], shown: usize| {
        // SAFETY: the caller's variable and buffer, which is large enough.
        unsafe {
            if !size.is_null() {
                *size = shown as i32;
            }
            if !out.is_null() && data.len() <= room {
                core::ptr::copy_nonoverlapping(data.as_ptr(), out, data.len());
            }
        }
        if out.is_null() || data.len() <= room { ERROR_SUCCESS } else { ERROR_MORE_DATA }
    };
    let (kind, data) = match unnamed(h, sub, ansi) {
        Ok(found) => found,
        Err(e) => return e,
    };
    match (give(&data.out, data.out.len()), kind) {
        (ERROR_SUCCESS, REG_SZ) => ERROR_SUCCESS,
        (ERROR_SUCCESS, REG_EXPAND_SZ) if !out.is_null() => {
            let text = expand(&data.wide);
            give(&if ansi { w2a(&text) } else { bytes(&text) }, text.len())
        }
        (ERROR_SUCCESS, _) => ERROR_INVALID_DATA,
        (e, _) => e,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegQueryValueW(h: Hkey, sub: *const u16, out: *mut u16, size: *mut i32) -> u32 {
    // SAFETY: the caller passes a string or null, and its buffer.
    unsafe { query_unnamed(h, wstr(sub), out.cast(), size, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegQueryValueA(h: Hkey, sub: *const u8, out: *mut u8, size: *mut i32) -> u32 {
    // SAFETY: the caller passes a string or null, and its buffer.
    unsafe { query_unnamed(h, &astr(sub), out, size, true) }
}

/// Only REG_SZ is taken, and the size is that of the string whatever the
/// caller says.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegSetValueW(h: Hkey, sub: *const u16, kind: u32, data: *const u16, _size: u32) -> u32 {
    if kind != REG_SZ || data.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller passes strings.
    let (sub, text) = unsafe { (wstr(sub), wstr(data)) };
    let text = bytes(&[text, &[0]].concat());
    with_created(h, sub, |k| set_value(k, &[], REG_SZ, text.as_ptr(), text.len() as u32))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegSetValueA(h: Hkey, sub: *const u8, kind: u32, data: *const u8, size: u32) -> u32 {
    if data.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller passes strings.
    let (sub, text) = unsafe { (astr(sub), astr(data)) };
    let (sub, text) = ([&sub[..], &[0]].concat(), [&text[..], &[0]].concat());
    // SAFETY: NUL-terminated strings.
    unsafe { RegSetValueW(h, sub.as_ptr(), kind, text.as_ptr(), size) }
}
