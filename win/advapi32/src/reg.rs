//! The registry API: `Reg*` in ANSI and wide forms, on the `Nt*Key`
//! services. Functions return Win32 error codes (they do not set the
//! thread's last error), as on Windows.
//!
//! The predefined handles (HKEY_LOCAL_MACHINE, ...) open their key the
//! first time they are used and keep that handle:
//!
//! | Handle | Key |
//! |---|---|
//! | HKEY_CLASSES_ROOT | `\Registry\Machine\SOFTWARE\Classes` |
//! | HKEY_CURRENT_USER | `\Registry\User\.DEFAULT` (the single user) |
//! | HKEY_LOCAL_MACHINE | `\Registry\Machine` |
//! | HKEY_USERS | `\Registry\User` |
//! | HKEY_CURRENT_CONFIG | `\Registry\Machine\SYSTEM\CurrentControlSet\Hardware Profiles\Current` |
//!
//! ANSI functions convert names and string data (REG_SZ, REG_EXPAND_SZ,
//! REG_MULTI_SZ) with the ANSI code page; sizes they report are of the
//! converted data.
//!
//! | Module | What |
//! |---|---|
//! | here | keys, values, enumeration, deleting |
//! | [`get`] | `RegGetValue` |
//! | [`values`] | values of a subkey in one call, the 16-bit functions |
//! | [`tree`] | `RegCopyTree` |
//! | [`hives`] | hive files, other computers, transactions |
//! | [`notify`] | `RegNotifyChangeKeyValue` |

mod get;
mod hives;
mod notify;
mod tree;
mod values;

use crate::nt::*;
use crate::text::*;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

pub type Hkey = usize;

const ERROR_SUCCESS: u32 = 0;
const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_MORE_DATA: u32 = 234;
const ERROR_NO_MORE_ITEMS: u32 = 259;

const STATUS_BUFFER_OVERFLOW: i32 = 0x8000_0005u32 as i32;
const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
const STATUS_NO_MORE_ENTRIES: i32 = 0x8000_001Au32 as i32;
const STATUS_OBJECT_NAME_NOT_FOUND: i32 = 0xC000_0034u32 as i32;

const REG_NONE: u32 = 0;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const REG_BINARY: u32 = 3;
const REG_DWORD: u32 = 4;
const REG_MULTI_SZ: u32 = 7;
const REG_QWORD: u32 = 11;

const KEY_QUERY_VALUE: u32 = 0x0001;
const KEY_SET_VALUE: u32 = 0x0002;
const KEY_ENUMERATE_SUB_KEYS: u32 = 0x0008;
const DELETE: u32 = 0x0001_0000;
const KEY_READ: u32 = 0x0002_0019;
const KEY_ALL_ACCESS: u32 = 0x000F_003F;
const KEY_WOW64_MASK: u32 = 0x0300;
const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
const OBJ_INHERIT: u32 = 0x02;
const OBJ_CASE_INSENSITIVE: u32 = 0x40;

fn err(s: i32) -> u32 {
    opos_rtl::error::from_status(s)
}

fn is_string(kind: u32) -> bool {
    matches!(kind, REG_SZ | REG_EXPAND_SZ | REG_MULTI_SZ)
}

fn ustr(s: &[u16]) -> Result<UnicodeString, u32> {
    if s.len() > 32_767 {
        return Err(ERROR_INVALID_PARAMETER);
    }
    Ok(UnicodeString { length: (2 * s.len()) as u16, maximum: (2 * s.len()) as u16, buffer: s.as_ptr() })
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

// ------------------------------------------------------------- handles ----

/// HKEY_CLASSES_ROOT ... HKEY_CURRENT_USER_LOCAL_SETTINGS, by their low
/// bits (0x80000000 + n).
static PREDEFINED: [AtomicUsize; 8] = [const { AtomicUsize::new(0) }; 8];
const PREDEFINED_PATHS: [Option<&str>; 8] = [
    Some("\\Registry\\Machine\\SOFTWARE\\Classes"),
    Some("\\Registry\\User\\.DEFAULT"),
    Some("\\Registry\\Machine"),
    Some("\\Registry\\User"),
    None, // HKEY_PERFORMANCE_DATA
    Some("\\Registry\\Machine\\SYSTEM\\CurrentControlSet\\Hardware Profiles\\Current"),
    None, // HKEY_DYN_DATA
    None, // HKEY_CURRENT_USER_LOCAL_SETTINGS
];

/// Which predefined handle `h` is. They are 32-bit values, normally
/// sign-extended; as on Windows only the low 32 bits count, so the
/// zero-extended forms some languages declare work too.
fn predefined(h: Hkey) -> Option<usize> {
    let low = h as u32;
    (0x8000_0000..0x8000_0008).contains(&low).then(|| (low - 0x8000_0000) as usize)
}

fn attributes(root: usize, name: &UnicodeString, inherit: bool) -> ObjectAttributes {
    ObjectAttributes { length: 48, root, name, attributes: OBJ_CASE_INSENSITIVE | if inherit { OBJ_INHERIT } else { 0 }, security: 0, qos: 0 }
}

fn nt_open(root: usize, name: &[u16], access: u32) -> Result<usize, i32> {
    let n = ustr(name).map_err(|_| 0xC000_000Du32 as i32)?;
    let oa = attributes(root, &n, false);
    let mut h = 0;
    // SAFETY: valid pointers to locals.
    let s = unsafe { NtOpenKey(&mut h, access, &oa) };
    if s < 0 { Err(s) } else { Ok(h) }
}

fn nt_create(root: usize, name: &[u16], class: &[u16], options: u32, access: u32, inherit: bool) -> Result<(usize, u32), i32> {
    let n = ustr(name).map_err(|_| 0xC000_000Du32 as i32)?;
    let c = ustr(class).map_err(|_| 0xC000_000Du32 as i32)?;
    let oa = attributes(root, &n, inherit);
    let (mut h, mut disposition) = (0, 0);
    // SAFETY: valid pointers to locals.
    let s = unsafe { NtCreateKey(&mut h, access, &oa, 0, if class.is_empty() { core::ptr::null() } else { &c }, options, &mut disposition) };
    if s < 0 { Err(s) } else { Ok((h, disposition)) }
}

fn close(h: usize) {
    // SAFETY: a handle this module opened.
    unsafe { NtClose(h) };
}

/// The NT handle behind `h`: itself, or for a predefined handle the key it
/// stands for (opened on first use).
pub(crate) fn real(h: Hkey) -> Result<usize, u32> {
    if h == 0 {
        return Err(ERROR_INVALID_HANDLE);
    }
    let Some(i) = predefined(h) else { return Ok(h) };
    let cached = PREDEFINED[i].load(Ordering::Acquire);
    if cached != 0 {
        return Ok(cached);
    }
    let path: Vec<u16> = PREDEFINED_PATHS[i].ok_or(ERROR_INVALID_HANDLE)?.encode_utf16().collect();
    let k = nt_open(0, &path, MAXIMUM_ALLOWED).map_err(err)?;
    match PREDEFINED[i].compare_exchange(0, k, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => Ok(k),
        Err(other) => {
            close(k);
            Ok(other)
        }
    }
}

/// A subkey of `h` opened for `access` (or `h` itself for an empty name),
/// closed when dropped if it was opened here.
struct Sub {
    handle: usize,
    owned: bool,
}

impl Sub {
    fn open(h: Hkey, name: &[u16], access: u32) -> Result<Sub, u32> {
        let root = real(h)?;
        if name.is_empty() {
            return Ok(Sub { handle: root, owned: false });
        }
        Ok(Sub { handle: nt_open(root, name, access).map_err(err)?, owned: true })
    }
}

impl Drop for Sub {
    fn drop(&mut self) {
        if self.owned {
            close(self.handle);
        }
    }
}

// ----------------------------------------------------- open and create ----

fn open_key(h: Hkey, name: &[u16], access: u32, out: *mut Hkey) -> u32 {
    if out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let r = real(h).and_then(|root| nt_open(root, name, access).map_err(err));
    // SAFETY: checked above; the caller passes a writable HKEY.
    unsafe { *out = *r.as_ref().unwrap_or(&0) };
    r.err().unwrap_or(ERROR_SUCCESS)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegOpenKeyExW(h: Hkey, sub: *const u16, _options: u32, access: u32, out: *mut Hkey) -> u32 {
    // SAFETY: the caller passes a string or null.
    open_key(h, unsafe { wstr(sub) }, access, out)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegOpenKeyExA(h: Hkey, sub: *const u8, _options: u32, access: u32, out: *mut Hkey) -> u32 {
    // SAFETY: the caller passes a string or null.
    open_key(h, &unsafe { astr(sub) }, access, out)
}

/// RegOpenKey: an empty name gives back `h` itself.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegOpenKeyW(h: Hkey, sub: *const u16, out: *mut Hkey) -> u32 {
    // SAFETY: the caller passes a string or null.
    let name = unsafe { wstr(sub) };
    if name.is_empty() && !out.is_null() {
        // SAFETY: checked.
        unsafe { *out = h };
        return ERROR_SUCCESS;
    }
    open_key(h, name, MAXIMUM_ALLOWED, out)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegOpenKeyA(h: Hkey, sub: *const u8, out: *mut Hkey) -> u32 {
    // SAFETY: the caller passes a string or null.
    let name = unsafe { astr(sub) };
    if name.is_empty() && !out.is_null() {
        // SAFETY: checked.
        unsafe { *out = h };
        return ERROR_SUCCESS;
    }
    open_key(h, &name, MAXIMUM_ALLOWED, out)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegOpenCurrentUser(access: u32, out: *mut Hkey) -> u32 {
    if out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let path: Vec<u16> = "\\Registry\\User\\.DEFAULT".encode_utf16().collect();
    let r = nt_open(0, &path, access);
    // SAFETY: checked above.
    unsafe { *out = *r.as_ref().unwrap_or(&0) };
    r.err().map_or(ERROR_SUCCESS, err)
}

/// Creates (or opens) `name` below `h`, creating missing keys on the way.
#[allow(clippy::too_many_arguments)]
fn create_key(h: Hkey, name: &[u16], class: &[u16], options: u32, access: u32, inherit: bool, out: *mut Hkey, disposition: *mut u32) -> u32 {
    if out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let result = (|| -> Result<(usize, u32), u32> {
        let root = real(h)?;
        match nt_create(root, name, class, options, access, inherit) {
            Err(STATUS_OBJECT_NAME_NOT_FOUND) => {}
            r => return r.map_err(err),
        }
        // A key on the way is missing: one key at a time.
        let parts: Vec<&[u16]> = name.split(|&c| c == b'\\' as u16).filter(|p| !p.is_empty()).collect();
        let mut cur = root;
        for (i, p) in parts.iter().enumerate() {
            let last = i + 1 == parts.len();
            let step = if last { nt_create(cur, p, class, options, access, inherit) } else { nt_create(cur, p, &[], options, MAXIMUM_ALLOWED, false) };
            if cur != root {
                close(cur);
            }
            let (k, d) = step.map_err(err)?;
            if last {
                return Ok((k, d));
            }
            cur = k;
        }
        Err(ERROR_INVALID_PARAMETER)
    })();
    // SAFETY: checked above; the caller passes writable locations.
    unsafe {
        *out = result.map_or(0, |r| r.0);
        if let (Ok((_, d)), false) = (&result, disposition.is_null()) {
            *disposition = *d;
        }
    }
    result.err().unwrap_or(ERROR_SUCCESS)
}

/// SECURITY_ATTRIBUTES.bInheritHandle.
pub(crate) fn inherit(sa: *const u8) -> bool {
    // SAFETY: the caller passes a SECURITY_ATTRIBUTES or null.
    !sa.is_null() && unsafe { (sa.add(16) as *const i32).read_unaligned() } != 0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegCreateKeyExW(
    h: Hkey,
    sub: *const u16,
    _reserved: u32,
    class: *const u16,
    options: u32,
    access: u32,
    sa: *const u8,
    out: *mut Hkey,
    disposition: *mut u32,
) -> u32 {
    // SAFETY: the caller passes strings or null.
    let (name, class) = unsafe { (wstr(sub), wstr(class)) };
    create_key(h, name, class, options, access, inherit(sa), out, disposition)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegCreateKeyExA(
    h: Hkey,
    sub: *const u8,
    _reserved: u32,
    class: *const u8,
    options: u32,
    access: u32,
    sa: *const u8,
    out: *mut Hkey,
    disposition: *mut u32,
) -> u32 {
    // SAFETY: the caller passes strings or null.
    let (name, class) = unsafe { (astr(sub), astr(class)) };
    create_key(h, &name, &class, options, access, inherit(sa), out, disposition)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegCreateKeyW(h: Hkey, sub: *const u16, out: *mut Hkey) -> u32 {
    // SAFETY: the caller passes a string or null.
    create_key(h, unsafe { wstr(sub) }, &[], 0, MAXIMUM_ALLOWED, false, out, core::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegCreateKeyA(h: Hkey, sub: *const u8, out: *mut Hkey) -> u32 {
    // SAFETY: the caller passes a string or null.
    create_key(h, &unsafe { astr(sub) }, &[], 0, MAXIMUM_ALLOWED, false, out, core::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub extern "system" fn RegCloseKey(h: Hkey) -> u32 {
    if h == 0 {
        return ERROR_INVALID_HANDLE;
    }
    if predefined(h).is_some() {
        return ERROR_SUCCESS;
    }
    // SAFETY: closing a handle is safe whatever its value.
    err(unsafe { NtClose(h) })
}

#[unsafe(no_mangle)]
pub extern "system" fn RegFlushKey(h: Hkey) -> u32 {
    match real(h) {
        // SAFETY: plain service call.
        Ok(k) => err(unsafe { NtFlushKey(k) }),
        Err(e) => e,
    }
}

// -------------------------------------------------------------- values ----

fn set_value(h: Hkey, name: &[u16], kind: u32, data: *const u8, size: u32) -> u32 {
    let k = match real(h) {
        Ok(k) => k,
        Err(e) => return e,
    };
    let n = match ustr(name) {
        Ok(n) => n,
        Err(e) => return e,
    };
    // SAFETY: the kernel checks the data pointer.
    err(unsafe { NtSetValueKey(k, &n, 0, kind, data, size) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegSetValueExW(h: Hkey, name: *const u16, _reserved: u32, kind: u32, data: *const u8, size: u32) -> u32 {
    // Measured: of a text without its NUL, a NUL right behind it is stored
    // too. (Not looked for on another page, which may not be there.)
    let end = data.wrapping_add(size as usize).cast::<u16>();
    // SAFETY: the caller passes `size` readable bytes, more than one here;
    // what is behind them is on the last one's page.
    let more = is_string(kind) && !data.is_null() && size >= 2 && size % 2 == 0 && (1..4095).contains(&(end as usize % 4096))
        && unsafe { end.sub(1).read_unaligned() != 0 && end.read_unaligned() == 0 };
    // SAFETY: the caller passes a string or null.
    set_value(h, unsafe { wstr(name) }, kind, data, if more { size + 2 } else { size })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegSetValueExA(h: Hkey, name: *const u8, _reserved: u32, kind: u32, data: *const u8, size: u32) -> u32 {
    // SAFETY: the caller passes a string or null.
    let name = unsafe { astr(name) };
    if is_string(kind) && !data.is_null() {
        // SAFETY: the caller passes `size` readable bytes.
        let w = bytes(&unsafe { a2w_n(data, size as usize) });
        return set_value(h, &name, kind, w.as_ptr(), w.len() as u32);
    }
    set_value(h, &name, kind, data, size)
}

/// The type and data of value `name` of key `k`.
fn query(k: usize, name: &[u16]) -> Result<(u32, Vec<u8>), u32> {
    let n = ustr(name)?;
    let mut buf = vec![0u8; 12 + 256];
    loop {
        let mut needed = 0u32;
        // SAFETY: the buffer is as long as stated.
        let s = unsafe { NtQueryValueKey(k, &n, 2, buf.as_mut_ptr(), buf.len() as u32, &mut needed) };
        match s {
            STATUS_BUFFER_OVERFLOW | STATUS_BUFFER_TOO_SMALL if needed as usize > buf.len() => buf.resize(needed as usize, 0),
            s if s < 0 => return Err(err(s)),
            _ => {
                let (kind, len) = (u32_at(&buf, 4), u32_at(&buf, 8) as usize);
                buf.truncate(12 + len);
                buf.drain(..12);
                return Ok((kind, buf));
            }
        }
    }
}

/// String data as the wide functions return it: a string that does not end
/// in a NUL character gets one (and its size counts it), as on Windows; an
/// empty one stays empty, and so does one of an odd length (Windows hands
/// back its bytes as they are; the half character at the end is not part
/// of the string).
fn terminated(t: u32, mut d: Vec<u8>) -> Vec<u8> {
    if is_string(t) && !d.is_empty() && d.len() % 2 == 0 && d[d.len() - 2..] != [0, 0] {
        d.extend_from_slice(&[0, 0]);
    }
    d
}

/// A value's data as RegQueryValueEx returns it: `wide` (terminated) and,
/// for the ANSI functions, `out` (converted).
struct Data {
    wide: Vec<u8>,
    out: Vec<u8>,
}

impl Data {
    fn new(t: u32, d: Vec<u8>, ansi: bool) -> Data {
        // (The wide function's size does not count a NUL that is not stored.)
        let wide = if ansi { terminated(t, d) } else { d };
        let out = if ansi && is_string(t) { w2a(&units(&wide)) } else { wide.clone() };
        Data { wide, out }
    }

    /// Puts `out` in a caller's buffer of `room` bytes the way Windows does.
    /// An ANSI function receives the wide data first when it fits and
    /// converts it in place, so the rest of the wide text stays behind.
    ///
    /// # Safety
    /// `data` holds `room` bytes, and `out` fits.
    unsafe fn place(&self, data: *mut u8, room: usize) {
        // SAFETY: the caller's contract.
        unsafe {
            if self.out.len() != self.wide.len() && self.wide.len() <= room {
                core::ptr::copy_nonoverlapping(self.wide.as_ptr(), data, self.wide.len());
            }
            core::ptr::copy_nonoverlapping(self.out.as_ptr(), data, self.out.len());
        }
    }
}

unsafe fn query_value(h: Hkey, name: &[u16], reserved: *const u32, kind: *mut u32, data: *mut u8, size: *mut u32, ansi: bool) -> u32 {
    if !reserved.is_null() || (!data.is_null() && size.is_null()) {
        return ERROR_INVALID_PARAMETER;
    }
    let k = match real(h) {
        Ok(k) => k,
        Err(e) => return e,
    };
    let (t, d) = match query(k, name) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let stored = d.len();
    let d = Data::new(t, d, ansi);
    // SAFETY: the caller's contract.
    unsafe {
        if !kind.is_null() {
            *kind = t;
        }
        if size.is_null() {
            return ERROR_SUCCESS;
        }
        let room = *size as usize;
        *size = d.out.len() as u32;
        if data.is_null() {
            return ERROR_SUCCESS;
        }
        if d.out.len() > room {
            return ERROR_MORE_DATA;
        }
        d.place(data, room);
        // The wide function also writes a NUL character just past the last
        // whole character of a string that does not end in one, when there
        // is room (measured, k32rtlreg.c).
        let at = stored & !1;
        if !ansi && is_string(t) && stored > 0 && !(stored == at && d.wide.ends_with(&[0, 0])) && at + 2 <= room {
            core::ptr::write_bytes(data.add(at), 0, 2);
        }
    }
    ERROR_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegQueryValueExW(h: Hkey, name: *const u16, reserved: *const u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32 {
    // SAFETY: the caller passes valid pointers or null.
    unsafe { query_value(h, wstr(name), reserved, kind, data, size, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegQueryValueExA(h: Hkey, name: *const u8, reserved: *const u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32 {
    // SAFETY: the caller passes valid pointers or null.
    unsafe { query_value(h, &astr(name), reserved, kind, data, size, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteValueW(h: Hkey, name: *const u16) -> u32 {
    // SAFETY: the caller passes a string or null.
    delete_value(h, unsafe { wstr(name) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteValueA(h: Hkey, name: *const u8) -> u32 {
    // SAFETY: the caller passes a string or null.
    delete_value(h, &unsafe { astr(name) })
}

fn delete_value(h: Hkey, name: &[u16]) -> u32 {
    let k = match real(h) {
        Ok(k) => k,
        Err(e) => return e,
    };
    match ustr(name) {
        // SAFETY: plain service call.
        Ok(n) => err(unsafe { NtDeleteValueKey(k, &n) }),
        Err(e) => e,
    }
}

/// Expands `%NAME%` references in (terminated) wide REG_EXPAND_SZ data;
/// the result ends in its NUL.
fn expand(d: &[u8]) -> Vec<u16> {
    // Data may be empty or end in half a character: the expansion needs a
    // terminated string.
    let mut src = units(d);
    if src.last() != Some(&0) {
        src.push(0);
    }
    let mut out = vec![0u16; 256];
    loop {
        // SAFETY: both buffers are as long as stated.
        let n = unsafe { ExpandEnvironmentStringsW(src.as_ptr(), out.as_mut_ptr(), out.len() as u32) } as usize;
        if n == 0 {
            return src;
        }
        if n <= out.len() {
            out.truncate(n);
            return out;
        }
        out.resize(n, 0);
    }
}

// --------------------------------------------------------- enumeration ----

/// Runs an enumeration or query service with a buffer that grows to fit.
fn fetch(f: impl Fn(*mut u8, u32, &mut u32) -> i32) -> Result<Vec<u8>, i32> {
    let mut buf = vec![0u8; 512];
    loop {
        let mut needed = 0u32;
        match f(buf.as_mut_ptr(), buf.len() as u32, &mut needed) {
            STATUS_BUFFER_OVERFLOW | STATUS_BUFFER_TOO_SMALL if needed as usize > buf.len() => buf.resize(needed as usize, 0),
            s if s < 0 => return Err(s),
            _ => {
                buf.truncate(needed as usize);
                return Ok(buf);
            }
        }
    }
}

/// A subkey by index: name, class and last write time (KeyNodeInformation).
fn enum_key(k: usize, index: u32) -> Result<(Vec<u16>, Vec<u16>, u64), u32> {
    // SAFETY: `fetch` passes a buffer as long as stated.
    let b = fetch(|p, len, needed| unsafe { NtEnumerateKey(k, index, 1, p, len, needed) }).map_err(|s| if s == STATUS_NO_MORE_ENTRIES { ERROR_NO_MORE_ITEMS } else { err(s) })?;
    let time = u64::from(u32_at(&b, 0)) | (u64::from(u32_at(&b, 4)) << 32);
    let (class_off, class_len, name_len) = (u32_at(&b, 12) as usize, u32_at(&b, 16) as usize, u32_at(&b, 20) as usize);
    let name = units(&b[24..24 + name_len]);
    let class = if class_len == 0 { Vec::new() } else { units(&b[class_off..class_off + class_len]) };
    Ok((name, class, time))
}

/// Copies a name and its NUL into a buffer of `*count` characters, setting
/// `*count` to its length. If it does not fit: ERROR_MORE_DATA and the
/// buffer left alone, except that an ANSI name whose wide form (`wide`
/// characters, without the NUL) fits the count is cut to fit, as Windows
/// does (it reads the wide name into a buffer of that many characters
/// before converting).
///
/// # Safety
/// `out` holds `*count` elements; `count` is writable.
unsafe fn give_name<T: Copy + Default>(name: &[T], wide: usize, ansi: bool, out: *mut T, count: *mut u32) -> u32 {
    // SAFETY: the caller's contract.
    unsafe {
        let room = *count as usize;
        if name.len() < room {
            core::ptr::copy_nonoverlapping(name.as_ptr(), out, name.len());
            *out.add(name.len()) = T::default();
            *count = name.len() as u32;
            return ERROR_SUCCESS;
        }
        if ansi && wide <= room && room > 0 {
            core::ptr::copy_nonoverlapping(name.as_ptr(), out, room - 1);
            *out.add(room - 1) = T::default();
        }
    }
    ERROR_MORE_DATA
}

#[allow(clippy::too_many_arguments)]
unsafe fn enum_key_ex<T: Copy + Default>(
    h: Hkey,
    index: u32,
    name: *mut T,
    count: *mut u32,
    reserved: *const u32,
    class: *mut T,
    class_count: *mut u32,
    time: *mut u64,
    convert: impl Fn(&[u16]) -> Vec<T>,
) -> u32 {
    if name.is_null() || count.is_null() || !reserved.is_null() || (!class.is_null() && class_count.is_null()) {
        return ERROR_INVALID_PARAMETER;
    }
    let k = match real(h) {
        Ok(k) => k,
        Err(e) => return e,
    };
    let (wide_name, wide_class, t) = match enum_key(k, index) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let (n, c) = (convert(&wide_name), convert(&wide_class));
    let ansi = size_of::<T>() == 1;
    // SAFETY: the caller's contract.
    unsafe {
        let r = give_name(&n, wide_name.len(), ansi, name, count);
        if r != ERROR_SUCCESS {
            return r;
        }
        if !class.is_null() {
            let r = give_name(&c, wide_class.len(), ansi, class, class_count);
            if r != ERROR_SUCCESS {
                return r;
            }
        } else if !class_count.is_null() {
            *class_count = c.len() as u32;
        }
        if !time.is_null() {
            time.write_unaligned(t);
        }
    }
    ERROR_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegEnumKeyExW(h: Hkey, index: u32, name: *mut u16, count: *mut u32, reserved: *const u32, class: *mut u16, class_count: *mut u32, time: *mut u64) -> u32 {
    // SAFETY: the caller passes valid pointers or null.
    unsafe { enum_key_ex(h, index, name, count, reserved, class, class_count, time, |w| w.to_vec()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegEnumKeyExA(h: Hkey, index: u32, name: *mut u8, count: *mut u32, reserved: *const u32, class: *mut u8, class_count: *mut u32, time: *mut u64) -> u32 {
    // SAFETY: the caller passes valid pointers or null.
    unsafe { enum_key_ex(h, index, name, count, reserved, class, class_count, time, w2a) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegEnumKeyW(h: Hkey, index: u32, name: *mut u16, count: u32) -> u32 {
    let mut c = count;
    // SAFETY: the caller passes a buffer of `count` characters.
    unsafe { enum_key_ex(h, index, name, &mut c, core::ptr::null(), core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut(), |w| w.to_vec()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegEnumKeyA(h: Hkey, index: u32, name: *mut u8, count: u32) -> u32 {
    let mut c = count;
    // SAFETY: the caller passes a buffer of `count` bytes.
    unsafe { enum_key_ex(h, index, name, &mut c, core::ptr::null(), core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut(), w2a) }
}

/// A value by index: name, type and data (KeyValueFullInformation).
fn enum_value(k: usize, index: u32) -> Result<(Vec<u16>, u32, Vec<u8>), u32> {
    // SAFETY: `fetch` passes a buffer as long as stated.
    let b = fetch(|p, len, needed| unsafe { NtEnumerateValueKey(k, index, 1, p, len, needed) }).map_err(|s| if s == STATUS_NO_MORE_ENTRIES { ERROR_NO_MORE_ITEMS } else { err(s) })?;
    let (t, off, len, name_len) = (u32_at(&b, 4), u32_at(&b, 8) as usize, u32_at(&b, 12) as usize, u32_at(&b, 16) as usize);
    Ok((units(&b[20..20 + name_len]), t, b[off..off + len].to_vec()))
}

#[allow(clippy::too_many_arguments)]
unsafe fn enum_value_ex<T: Copy + Default>(
    h: Hkey,
    index: u32,
    name: *mut T,
    count: *mut u32,
    reserved: *const u32,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
    ansi: bool,
    convert: impl Fn(&[u16]) -> Vec<T>,
) -> u32 {
    if name.is_null() || count.is_null() || !reserved.is_null() || (!data.is_null() && size.is_null()) {
        return ERROR_INVALID_PARAMETER;
    }
    let k = match real(h) {
        Ok(k) => k,
        Err(e) => return e,
    };
    let (n, t, d) = match enum_value(k, index) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let d = Data::new(t, d, ansi);
    // What Windows leaves when something does not fit (measured): the wide
    // function reports the type and size whatever fails, and copies the
    // name when only the data is too big; the ANSI function copies nothing
    // when the data is too big, and when only the name is, cuts the name
    // and still copies the data.
    // SAFETY: the caller's contract.
    unsafe {
        let room = if size.is_null() { 0 } else { *size as usize };
        let data_fits = data.is_null() || d.out.len() <= room;
        let report = || {
            if !kind.is_null() {
                *kind = t;
            }
            if !size.is_null() {
                *size = d.out.len() as u32;
            }
        };
        if ansi && !data_fits {
            report();
            return ERROR_MORE_DATA;
        }
        let r = give_name(&convert(&n), n.len(), ansi, name, count);
        report();
        if r != ERROR_SUCCESS {
            if ansi && n.len() <= *count as usize && !data.is_null() {
                d.place(data, room);
            }
            return r;
        }
        if !data_fits {
            return ERROR_MORE_DATA;
        }
        if !data.is_null() {
            d.place(data, room);
        }
    }
    ERROR_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegEnumValueW(h: Hkey, index: u32, name: *mut u16, count: *mut u32, reserved: *const u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32 {
    // SAFETY: the caller passes valid pointers or null.
    unsafe { enum_value_ex(h, index, name, count, reserved, kind, data, size, false, |w| w.to_vec()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegEnumValueA(h: Hkey, index: u32, name: *mut u8, count: *mut u32, reserved: *const u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32 {
    // SAFETY: the caller passes valid pointers or null.
    unsafe { enum_value_ex(h, index, name, count, reserved, kind, data, size, true, w2a) }
}

#[allow(clippy::too_many_arguments)]
unsafe fn query_info<T: Copy + Default>(
    h: Hkey,
    class: *mut T,
    class_count: *mut u32,
    reserved: *const u32,
    subkeys: *mut u32,
    max_subkey: *mut u32,
    max_class: *mut u32,
    values: *mut u32,
    max_value_name: *mut u32,
    max_value: *mut u32,
    security: *mut u32,
    time: *mut u64,
    convert: impl Fn(&[u16]) -> Vec<T>,
) -> u32 {
    if !reserved.is_null() || (!class.is_null() && class_count.is_null()) {
        return ERROR_INVALID_PARAMETER;
    }
    let k = match real(h) {
        Ok(k) => k,
        Err(e) => return e,
    };
    // SAFETY: `fetch` passes a buffer as long as stated.
    let b = match fetch(|p, len, needed| unsafe { NtQueryKey(k, 2, p, len, needed) }) {
        Ok(b) => b,
        Err(s) => return err(s),
    };
    let (class_off, class_len) = (u32_at(&b, 12) as usize, u32_at(&b, 16) as usize);
    let c = if class_len == 0 { Vec::new() } else { convert(&units(&b[class_off..class_off + class_len])) };
    let put = |p: *mut u32, v: u32| {
        if !p.is_null() {
            // SAFETY: the caller passes writable locations or null.
            unsafe { *p = v };
        }
    };
    put(subkeys, u32_at(&b, 20));
    put(max_subkey, u32_at(&b, 24) / 2);
    put(max_class, u32_at(&b, 28) / 2);
    put(values, u32_at(&b, 32));
    put(max_value_name, u32_at(&b, 36) / 2);
    put(max_value, u32_at(&b, 40));
    // The size of the descriptor OpOS gives every key it creates.
    put(security, 76);
    if !time.is_null() {
        // SAFETY: the caller passes a writable FILETIME.
        unsafe { time.write_unaligned(u64::from(u32_at(&b, 0)) | (u64::from(u32_at(&b, 4)) << 32)) };
    }
    if !class.is_null() {
        // SAFETY: the caller's buffer holds `*class_count` elements.
        return unsafe { give_name(&c, class_len / 2, size_of::<T>() == 1, class, class_count) };
    }
    put(class_count, c.len() as u32);
    ERROR_SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegQueryInfoKeyW(
    h: Hkey,
    class: *mut u16,
    class_count: *mut u32,
    reserved: *const u32,
    subkeys: *mut u32,
    max_subkey: *mut u32,
    max_class: *mut u32,
    values: *mut u32,
    max_value_name: *mut u32,
    max_value: *mut u32,
    security: *mut u32,
    time: *mut u64,
) -> u32 {
    // SAFETY: the caller passes valid pointers or null.
    unsafe { query_info(h, class, class_count, reserved, subkeys, max_subkey, max_class, values, max_value_name, max_value, security, time, |w| w.to_vec()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegQueryInfoKeyA(
    h: Hkey,
    class: *mut u8,
    class_count: *mut u32,
    reserved: *const u32,
    subkeys: *mut u32,
    max_subkey: *mut u32,
    max_class: *mut u32,
    values: *mut u32,
    max_value_name: *mut u32,
    max_value: *mut u32,
    security: *mut u32,
    time: *mut u64,
) -> u32 {
    // SAFETY: the caller passes valid pointers or null.
    unsafe { query_info(h, class, class_count, reserved, subkeys, max_subkey, max_class, values, max_value_name, max_value, security, time, w2a) }
}

// ------------------------------------------------------------ deleting ----

fn delete_key(h: Hkey, name: Option<&[u16]>, access: u32) -> u32 {
    let Some(name) = name else { return ERROR_INVALID_PARAMETER };
    let k = match real(h).and_then(|root| nt_open(root, name, DELETE | (access & KEY_WOW64_MASK)).map_err(err)) {
        Ok(k) => k,
        Err(e) => return e,
    };
    // SAFETY: plain service calls.
    let s = unsafe { NtDeleteKey(k) };
    close(k);
    err(s)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteKeyW(h: Hkey, sub: *const u16) -> u32 {
    // SAFETY: the caller passes a string or null.
    delete_key(h, (!sub.is_null()).then(|| unsafe { wstr(sub) }), 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteKeyA(h: Hkey, sub: *const u8) -> u32 {
    // SAFETY: the caller passes a string or null.
    let name = (!sub.is_null()).then(|| unsafe { astr(sub) });
    delete_key(h, name.as_deref(), 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteKeyExW(h: Hkey, sub: *const u16, access: u32, _reserved: u32) -> u32 {
    // SAFETY: the caller passes a string or null.
    delete_key(h, (!sub.is_null()).then(|| unsafe { wstr(sub) }), access)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteKeyExA(h: Hkey, sub: *const u8, access: u32, _reserved: u32) -> u32 {
    // SAFETY: the caller passes a string or null.
    let name = (!sub.is_null()).then(|| unsafe { astr(sub) });
    delete_key(h, name.as_deref(), access)
}

/// Deletes every subkey (with everything below it) and every value of `k`.
fn empty_key(k: usize) -> u32 {
    loop {
        let name = match enum_key(k, 0) {
            Ok((n, _, _)) => n,
            Err(ERROR_NO_MORE_ITEMS) => break,
            Err(e) => return e,
        };
        let c = match nt_open(k, &name, KEY_ALL_ACCESS) {
            Ok(c) => c,
            Err(s) => return err(s),
        };
        let mut r = empty_key(c);
        if r == ERROR_SUCCESS {
            // SAFETY: plain service call.
            r = err(unsafe { NtDeleteKey(c) });
        }
        close(c);
        if r != ERROR_SUCCESS {
            return r;
        }
    }
    loop {
        let name = match enum_value(k, 0) {
            Ok((n, _, _)) => n,
            Err(ERROR_NO_MORE_ITEMS) => return ERROR_SUCCESS,
            Err(e) => return e,
        };
        let r = delete_value(k, &name);
        if r != ERROR_SUCCESS {
            return r;
        }
    }
}

fn delete_tree(h: Hkey, name: &[u16]) -> u32 {
    let k = match Sub::open(h, name, KEY_ALL_ACCESS | KEY_ENUMERATE_SUB_KEYS) {
        Ok(k) => k,
        Err(e) => return e,
    };
    let r = empty_key(k.handle);
    if r != ERROR_SUCCESS || !k.owned {
        return r;
    }
    // SAFETY: plain service call.
    err(unsafe { NtDeleteKey(k.handle) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteTreeW(h: Hkey, sub: *const u16) -> u32 {
    // SAFETY: the caller passes a string or null.
    delete_tree(h, unsafe { wstr(sub) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteTreeA(h: Hkey, sub: *const u8) -> u32 {
    // SAFETY: the caller passes a string or null.
    delete_tree(h, &unsafe { astr(sub) })
}
