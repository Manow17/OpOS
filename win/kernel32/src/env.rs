//! The environment block: reading, changing and expanding variables.
//!
//! The block (NAME=value strings, each NUL-terminated, then one more NUL)
//! hangs off the process parameters. Changing a variable builds a new block
//! with the variables in case-insensitive order, as Windows keeps them.

use crate::error::SetLastError;
use crate::nt::{self, params};
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use opos_winabi::params as PP;

const ERROR_ENVVAR_NOT_FOUND: u32 = 203;

struct Lock(UnsafeCell<[usize; 5]>);
// SAFETY: used only through the critical-section functions.
unsafe impl Sync for Lock {}
static LOCK: Lock = Lock(UnsafeCell::new([usize::MAX, u32::MAX as usize, 0, 0, 0]));

fn with<R>(f: impl FnOnce() -> R) -> R {
    let cs = LOCK.0.get() as usize;
    // SAFETY: an initialised critical section.
    unsafe { nt::RtlEnterCriticalSection(cs) };
    let r = f();
    // SAFETY: as above.
    unsafe { nt::RtlLeaveCriticalSection(cs) };
    r
}

fn block() -> *const u16 {
    // SAFETY: a field of the process parameters.
    unsafe { (params().add(PP::ENVIRONMENT) as *const *const u16).read() }
}

/// The variables of the current block (without the final NUL).
fn variables() -> Vec<Vec<u16>> {
    let mut out = Vec::new();
    let mut p = block();
    if p.is_null() {
        return out;
    }
    loop {
        let mut n = 0;
        // SAFETY: inside the double-NUL-terminated block.
        while unsafe { p.add(n).read() } != 0 {
            n += 1;
        }
        if n == 0 {
            break;
        }
        // SAFETY: `n` units.
        out.push(unsafe { core::slice::from_raw_parts(p, n) }.to_vec());
        // SAFETY: the next variable.
        p = unsafe { p.add(n + 1) };
    }
    out
}

fn upper(c: u16) -> u16 {
    if (0x61..=0x7A).contains(&c) { c - 0x20 } else { c }
}

/// The name part of `NAME=value`. A leading '=' belongs to the name (the
/// per-drive current directories are "=C:=C:\\dir").
fn name_of(var: &[u16]) -> &[u16] {
    let eq = var.iter().skip(1).position(|&c| c == u16::from(b'=')).map_or(var.len(), |i| i + 1);
    &var[..eq]
}

fn same_name(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(&x, &y)| upper(x) == upper(y))
}

fn order(a: &[u16], b: &[u16]) -> core::cmp::Ordering {
    a.iter().map(|&c| upper(c)).cmp(b.iter().map(|&c| upper(c)))
}

fn wide_z(p: *const u16) -> &'static [u16] {
    let mut n = 0;
    // SAFETY: the caller's NUL-terminated string.
    while unsafe { p.add(n).read() } != 0 {
        n += 1;
    }
    // SAFETY: `n` units.
    unsafe { core::slice::from_raw_parts(p, n) }
}

/// The value of `name`, if set. An entry without '=' is not a variable.
pub fn get(name: &[u16]) -> Option<Vec<u16>> {
    with(|| variables().into_iter().find(|v| name_of(v).len() < v.len() && same_name(name_of(v), name)).map(|v| v[name_of(&v).len() + 1..].to_vec()))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetEnvironmentVariableW(name: *const u16, buf: *mut u16, size: u32) -> u32 {
    if name.is_null() {
        SetLastError(ERROR_ENVVAR_NOT_FOUND);
        return 0;
    }
    match get(wide_z(name)) {
        None => {
            SetLastError(ERROR_ENVVAR_NOT_FOUND);
            0
        }
        Some(v) => {
            if (size as usize) <= v.len() {
                // Too small: the size needed, with the terminator.
                return v.len() as u32 + 1;
            }
            // SAFETY: the caller's buffer of `size` units.
            unsafe {
                core::ptr::copy_nonoverlapping(v.as_ptr(), buf, v.len());
                buf.add(v.len()).write(0);
            }
            SetLastError(0);
            v.len() as u32
        }
    }
}

/// Sets (or with None removes) a variable.
pub fn set(name: &[u16], value: Option<&[u16]>) -> bool {
    if name.is_empty() || name[1..].contains(&u16::from(b'=')) {
        return false;
    }
    with(|| {
        let mut vars = variables();
        vars.retain(|v| !same_name(name_of(v), name));
        if let Some(value) = value {
            let mut v = name.to_vec();
            v.push(u16::from(b'='));
            v.extend_from_slice(value);
            let at = vars.iter().position(|x| order(name_of(x), name) == core::cmp::Ordering::Greater).unwrap_or(vars.len());
            vars.insert(at, v);
        }
        let mut new: Vec<u16> = Vec::new();
        for v in &vars {
            new.extend_from_slice(v);
            new.push(0);
        }
        new.push(0);
        if new.len() == 1 {
            new.push(0);
        }
        let bytes = new.len() * 2;
        // SAFETY: a new block from the process heap; the old one stays
        // allocated (a program may still hold pointers into it).
        unsafe {
            let p = nt::RtlAllocateHeap(nt::process_heap(), 0, bytes) as *mut u16;
            if p.is_null() {
                return false;
            }
            core::ptr::copy_nonoverlapping(new.as_ptr(), p, new.len());
            (params().add(PP::ENVIRONMENT) as *mut *mut u16).write(p);
            (params().add(PP::ENVIRONMENT_SIZE) as *mut usize).write(bytes);
        }
        true
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32 {
    if name.is_null() {
        SetLastError(87);
        return 0;
    }
    let v = if value.is_null() { None } else { Some(wide_z(value)) };
    let n = wide_z(name);
    // Removing a variable that is not there succeeds, the last error left
    // alone (as on Windows).
    if v.is_none() && get(n).is_none() {
        return 1;
    }
    if set(n, v) {
        1
    } else {
        SetLastError(87);
        0
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetEnvironmentVariableA(name: *const u8, value: *const u8) -> i32 {
    if name.is_null() {
        SetLastError(87);
        return 0;
    }
    let n = crate::file::ansi_arg(name);
    let v = if value.is_null() { None } else { Some(crate::file::ansi_arg(value)) };
    SetEnvironmentVariableW(n.as_ptr(), v.as_ref().map_or(core::ptr::null(), |v| v.as_ptr()))
}

/// GetEnvironmentVariableA: the value in the ANSI code page; sizes count
/// bytes.
#[unsafe(no_mangle)]
pub extern "system" fn GetEnvironmentVariableA(name: *const u8, buf: *mut u8, size: u32) -> u32 {
    if name.is_null() {
        SetLastError(ERROR_ENVVAR_NOT_FOUND);
        return 0;
    }
    let n = crate::file::ansi_arg(name);
    let Some(v) = get(wide_z(n.as_ptr())) else {
        SetLastError(ERROR_ENVVAR_NOT_FOUND);
        return 0;
    };
    let a = crate::nls::to_ansi(&v);
    if (size as usize) <= a.len() || buf.is_null() {
        return a.len() as u32 + 1;
    }
    // SAFETY: the caller's buffer of `size` bytes.
    unsafe {
        core::ptr::copy_nonoverlapping(a.as_ptr(), buf, a.len());
        buf.add(a.len()).write(0);
    }
    SetLastError(0);
    a.len() as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetEnvironmentStringsW() -> *mut u16 {
    with(|| {
        let src = block();
        if src.is_null() {
            return core::ptr::null_mut();
        }
        let mut n = 0;
        // SAFETY: the double-NUL-terminated block.
        while !(unsafe { src.add(n).read() } == 0 && unsafe { src.add(n + 1).read() } == 0) {
            n += 1;
        }
        let len = n + 2;
        // SAFETY: a copy the caller frees with FreeEnvironmentStringsW.
        unsafe {
            let p = nt::RtlAllocateHeap(nt::process_heap(), 0, len * 2) as *mut u16;
            if !p.is_null() {
                core::ptr::copy_nonoverlapping(src, p, len);
            }
            p
        }
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn FreeEnvironmentStringsW(p: *mut u16) -> i32 {
    // SAFETY: a block from GetEnvironmentStringsW.
    i32::from(unsafe { nt::RtlFreeHeap(nt::process_heap(), 0, p as *mut u8) })
}

/// The block in the ANSI code page, which the caller frees with
/// FreeEnvironmentStringsA.
#[unsafe(no_mangle)]
pub extern "system" fn GetEnvironmentStringsA() -> *mut u8 {
    let wide = GetEnvironmentStringsW();
    if wide.is_null() {
        return core::ptr::null_mut();
    }
    let mut n = 0;
    // SAFETY: the block just copied, which ends with two NULs.
    while unsafe { wide.add(n).read() } != 0 || unsafe { wide.add(n + 1).read() } != 0 {
        n += 1;
    }
    // SAFETY: as above; it is ours to free.
    let ansi = crate::nls::to_ansi(unsafe { core::slice::from_raw_parts(wide, n + 2) });
    FreeEnvironmentStringsW(wide);
    // SAFETY: a new block with room for all of it.
    unsafe {
        let p = nt::RtlAllocateHeap(nt::process_heap(), 0, ansi.len());
        if !p.is_null() {
            core::ptr::copy_nonoverlapping(ansi.as_ptr(), p, ansi.len());
        }
        p
    }
}

/// The ANSI one, as on Windows.
#[unsafe(no_mangle)]
pub extern "system" fn GetEnvironmentStrings() -> *mut u8 {
    GetEnvironmentStringsA()
}

#[unsafe(no_mangle)]
pub extern "system" fn FreeEnvironmentStringsA(p: *mut u8) -> i32 {
    FreeEnvironmentStringsW(p.cast())
}

/// Replaces `%NAME%` with the variable's value (unknown names stay as
/// they are); returns the expanded string without a terminator.
pub fn expand(src: &[u16]) -> Vec<u16> {
    opos_rtl::environ::expand(src, get)
}

#[unsafe(no_mangle)]
pub extern "system" fn ExpandEnvironmentStringsW(src: *const u16, dst: *mut u16, size: u32) -> u32 {
    if src.is_null() {
        SetLastError(87);
        return 0;
    }
    let v = expand(wide_z(src));
    // SAFETY: the caller's buffer of `size` units.
    unsafe { crate::out::length(&v, dst, size) };
    v.len() as u32 + 1
}

/// Measured (k32name.c): unlike the W function this one wants room for one
/// byte more than the string and its NUL.
///
/// # Safety
/// `src` is null or NUL-terminated; `dst` is null or has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExpandEnvironmentStringsA(src: *const u8, dst: *mut u8, size: u32) -> u32 {
    if src.is_null() {
        SetLastError(87);
        return 0;
    }
    let v = crate::nls::to_ansi(&expand(wide_z(crate::file::ansi_arg(src).as_ptr())));
    if size as usize <= v.len() + 1 || dst.is_null() {
        if size > 0 && !dst.is_null() {
            // SAFETY: the caller's buffer.
            unsafe { dst.write(0) };
        }
        return v.len() as u32 + 2;
    }
    // SAFETY: the caller's buffer, which is long enough.
    unsafe { crate::out::length(&v, dst, size) };
    v.len() as u32 + 1
}
