//! `<mbstring.h>`: strings in the multibyte code page (`_mbscmp`,
//! `_mbschr`, `_mbctoupper` ...).
//!
//! OpOS has single-byte code pages only, so every character is one byte, no
//! byte is a lead byte, and most of these are the `str*` functions. They
//! differ from those as measured on Windows: many report a null pointer as
//! an invalid parameter (comparisons then give `INT_MAX`), and the case
//! functions follow the multibyte code page, which is the system's until
//! `_setmbcp` changes it, and not the locale. `_setmbcp` refuses the
//! code pages with two-byte characters.

use crate::misc::invalid;
use crate::state::{self, EINVAL};
use crate::string::{_stricmp, _strnicmp, strchr, strcmp, strcspn, strlen, strncmp, strncpy, strpbrk, strrchr, strspn, strstr, strtok};
use crate::sys::{self, Lock};
use alloc::boxed::Box;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering};
use opos_rtl::{locale as rl, nls};

type S = *const u8;
type M = *mut u8;

/// What comparisons give for a null pointer (`_NLSCMPERROR`).
const NOT_COMPARED: i32 = i32::MAX;

// ------------------------------------------------------- the code page ----

/// The multibyte code page's other case of each byte.
struct Cases {
    upper: [u8; 256],
    lower: [u8; 256],
}

impl Cases {
    /// Those of code page `cp`; 0: only the ASCII letters have two cases.
    fn of(cp: u32) -> Cases {
        // UTF-8 has no other letters that are one byte.
        if cp == 0 || cp == nls::UTF8 {
            let same: [u8; 256] = core::array::from_fn(|c| c as u8);
            Cases { upper: same.map(|c| c.to_ascii_uppercase()), lower: same.map(|c| c.to_ascii_lowercase()) }
        } else {
            Cases { upper: rl::case_map(cp, true), lower: rl::case_map(cp, false) }
        }
    }
}

/// Null until it is needed: then the system's code page.
static CASES: AtomicPtr<Cases> = AtomicPtr::new(null_mut());
static LOCK: Lock = Lock::new();

fn cases() -> &'static Cases {
    LOCK.with(|| {
        if CASES.load(Ordering::Acquire).is_null() {
            // SAFETY: plain call.
            set_cases(unsafe { sys::GetACP() });
        }
    });
    // SAFETY: set above, and never freed.
    unsafe { &*CASES.load(Ordering::Acquire) }
}

/// The tables before stay: another thread may be reading them.
fn set_cases(cp: u32) {
    CASES.store(Box::into_raw(Box::new(Cases::of(cp))), Ordering::Release);
}

/// `_setmbcp`: 0, or -1 for a code page that OpOS does not have.
#[unsafe(no_mangle)]
pub extern "C" fn _setmbcp(code_page: i32) -> i32 {
    // _MB_CP_SBCS, _MB_CP_OEM, _MB_CP_ANSI and _MB_CP_LOCALE.
    let cp = match code_page {
        0 => Some(0),
        // SAFETY: plain calls.
        -2 => Some(unsafe { sys::GetOEMCP() }),
        -3 => Some(unsafe { sys::GetACP() }),
        -4 => Some(crate::locale::current().ctype_cp),
        _ => u32::try_from(code_page).ok().filter(|&cp| nls::supported(cp) && (cp != nls::UTF8 || state::ucrt())),
    };
    match cp {
        Some(cp) => {
            LOCK.with(|| set_cases(cp));
            0
        }
        None => {
            state::set_errno(EINVAL);
            -1
        }
    }
}

/// `_getmbcp`: 0, as for every single-byte code page.
#[unsafe(no_mangle)]
pub extern "C" fn _getmbcp() -> i32 {
    0
}

/// `_ismbblead`: no byte is the first of two.
#[unsafe(no_mangle)]
pub extern "C" fn _ismbblead(_c: u32) -> i32 {
    0
}

/// `_ismbbtrail`: nor the second.
#[unsafe(no_mangle)]
pub extern "C" fn _ismbbtrail(_c: u32) -> i32 {
    0
}

/// `_mbctoupper`; what is not one byte stays.
#[unsafe(no_mangle)]
pub extern "C" fn _mbctoupper(c: u32) -> u32 {
    u8::try_from(c).map_or(c, |c| cases().upper[usize::from(c)].into())
}

#[unsafe(no_mangle)]
pub extern "C" fn _mbctolower(c: u32) -> u32 {
    u8::try_from(c).map_or(c, |c| cases().lower[usize::from(c)].into())
}

/// `_mbclen`: every character is one byte.
#[unsafe(no_mangle)]
pub extern "C" fn _mbclen(_character: *const u8) -> usize {
    1
}

// ------------------------------------------------------------ strings ----

/// `value` unless a pointer is null, which is an invalid parameter.
fn checked<R>(pointers: &[S], otherwise: R, value: impl FnOnce() -> R) -> R {
    if pointers.iter().any(|p| p.is_null()) {
        invalid(EINVAL);
        return otherwise;
    }
    value()
}

/// Changes a string byte by byte.
///
/// # Safety
/// `s` is null or a NUL-terminated string.
unsafe fn mapped(s: M, map: &[u8; 256]) -> M {
    if !s.is_null() {
        // SAFETY: the caller's string.
        for i in 0..unsafe { strlen(s.cast_const().cast()) } {
            // SAFETY: before its terminator.
            unsafe { *s.add(i) = map[usize::from(*s.add(i))] };
        }
    }
    s
}

macro_rules! strings {
    ($($name:ident($($a:ident: $t:ty),*) -> $r:ty = $body:expr;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name($($a: $t),*) -> $r {
            // SAFETY: the caller passes strings and buffers as documented.
            unsafe { $body }
        }
    )*};
}

strings! {
    _mbslen(s: S) -> usize = strlen(s.cast());
    _mbscmp(x: S, y: S) -> i32 = checked(&[x, y], NOT_COMPARED, || strcmp(x.cast(), y.cast()));
    _mbsicmp(x: S, y: S) -> i32 = checked(&[x, y], NOT_COMPARED, || _stricmp(x.cast(), y.cast()));
    _mbsncmp(x: S, y: S, n: usize) -> i32 = strncmp(x.cast(), y.cast(), n);
    _mbsnbcmp(x: S, y: S, n: usize) -> i32 = strncmp(x.cast(), y.cast(), n);
    _mbsnicmp(x: S, y: S, n: usize) -> i32 = compared(x, y, n);
    _mbsnbicmp(x: S, y: S, n: usize) -> i32 = compared(x, y, n);
    _mbsncpy(d: M, s: S, n: usize) -> M = copied(d, s, n);
    _mbsnbcpy(d: M, s: S, n: usize) -> M = copied(d, s, n);
    _mbschr(s: S, c: u32) -> M = checked(&[s], null_mut(), || strchr(s.cast(), c as i32).cast());
    _mbsrchr(s: S, c: u32) -> M = checked(&[s], null_mut(), || strrchr(s.cast(), c as i32).cast());
    _mbsstr(s: S, part: S) -> M = strstr(s.cast(), part.cast()).cast();
    _mbspbrk(s: S, set: S) -> M = strpbrk(s.cast(), set.cast()).cast();
    _mbsspn(s: S, set: S) -> usize = strspn(s.cast(), set.cast());
    _mbscspn(s: S, set: S) -> usize = strcspn(s.cast(), set.cast());
    _mbstok(s: M, delimiters: S) -> M = checked(&[delimiters], null_mut(), || strtok(s.cast(), delimiters.cast()).cast());
    _mbsnextc(s: S) -> u32 = checked(&[s], 0, || u32::from(*s));
    _mbsinc(s: S) -> M = checked(&[s], null_mut(), || s.add(1).cast_mut());
    _mbsdec(start: S, s: S) -> M = checked(&[start, s], null_mut(), || if s > start { s.sub(1).cast_mut() } else { null_mut() });
    _mbsupr(s: M) -> M = mapped(s, &cases().upper);
    _mbslwr(s: M) -> M = mapped(s, &cases().lower);
}

/// `_mbsnicmp`: 0 for no bytes at all, whatever the pointers.
///
/// # Safety
/// The arguments are null or strings.
unsafe fn compared(x: S, y: S, n: usize) -> i32 {
    if n == 0 {
        return 0;
    }
    // SAFETY: the caller's strings.
    checked(&[x, y], NOT_COMPARED, || unsafe { _strnicmp(x.cast(), y.cast(), n) })
}

/// `_mbsncpy`: `n` bytes, with zeros behind a shorter string.
///
/// # Safety
/// `d` is null or has room for `n` bytes; `s` is null or a string.
unsafe fn copied(d: M, s: S, n: usize) -> M {
    if n == 0 {
        return d;
    }
    // SAFETY: the caller's buffer and string.
    checked(&[d.cast_const(), s], null_mut(), || unsafe { strncpy(d.cast(), s.cast(), n).cast() })
}
