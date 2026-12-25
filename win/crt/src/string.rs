//! `<string.h>` and the wide string functions.
//!
//! Comparisons return -1, 0 or 1, as the Microsoft runtimes do. The copy
//! and fill functions are the ones the compiler calls too, so they are
//! written in assembly: compiled Rust loops could be turned back into calls
//! to themselves.

use crate::state;
use core::arch::asm;
use core::ffi::{c_char, c_void};

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    // SAFETY: the caller's contract.
    unsafe { asm!("rep movsb", inout("rcx") n => _, inout("rdi") dst => _, inout("rsi") src => _, options(nostack, preserves_flags)) };
    dst
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memmove(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    let (d, s) = (dst as usize, src as usize);
    if d <= s || d >= s + n {
        // SAFETY: a forward copy is safe when dst is below src or disjoint.
        unsafe { memcpy(dst, src, n) }
    } else {
        // SAFETY: a backward copy for an overlapping dst above src.
        unsafe {
            asm!("std", "rep movsb", "cld",
                 inout("rcx") n => _, inout("rdi") d + n - 1 => _, inout("rsi") s + n - 1 => _,
                 options(nostack));
        }
        dst
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut c_void, value: i32, n: usize) -> *mut c_void {
    // SAFETY: the caller's contract.
    unsafe { asm!("rep stosb", inout("rcx") n => _, inout("rdi") dst => _, in("al") value as u8, options(nostack, preserves_flags)) };
    dst
}

fn sign(a: i32, b: i32) -> i32 {
    (a > b) as i32 - (a < b) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    let (a, b) = (a as *const u8, b as *const u8);
    for i in 0..n {
        // SAFETY: the caller's contract.
        let (x, y) = unsafe { (*a.add(i), *b.add(i)) };
        if x != y {
            return sign(x.into(), y.into());
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memchr(s: *const c_void, c: i32, n: usize) -> *mut c_void {
    let s = s as *const u8;
    for i in 0..n {
        // SAFETY: the caller's contract.
        if unsafe { *s.add(i) } == c as u8 {
            return unsafe { s.add(i) } as *mut c_void;
        }
    }
    core::ptr::null_mut()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _memicmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    let (a, b) = (a as *const u8, b as *const u8);
    for i in 0..n {
        // SAFETY: the caller's contract.
        let (x, y) = unsafe { ((*a.add(i)).to_ascii_lowercase(), (*b.add(i)).to_ascii_lowercase()) };
        if x != y {
            return sign(x.into(), y.into());
        }
    }
    0
}

/// `_memccpy`: copies up to and with the first `c`; the end of the copy, or
/// null without one in `n` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _memccpy(dst: *mut c_void, src: *const c_void, c: i32, n: usize) -> *mut c_void {
    // SAFETY: the caller's contract.
    unsafe {
        let found = memchr(src, c, n);
        if found.is_null() {
            memcpy(dst, src, n);
            return found;
        }
        let count = found.byte_offset_from(src) as usize + 1;
        memcpy(dst, src, count).byte_add(count)
    }
}

/// `_swab`: swaps the bytes of each pair.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _swab(src: *mut u8, dst: *mut u8, n: i32) {
    for i in (0..n.max(1) as usize - 1).step_by(2) {
        // SAFETY: the caller's buffers of `n` bytes, which may be the same.
        unsafe {
            let (a, b) = (*src.add(i), *src.add(i + 1));
            *dst.add(i) = b;
            *dst.add(i + 1) = a;
        }
    }
}

// ------------------------------------------------- shared by both widths ----

/// A string unit: `u8` (narrow) or `u16` (wide).
pub(crate) trait Ch: Copy + Eq + Into<u32> + 'static {
    const NUL: Self;
    fn from_u32(c: u32) -> Self;
    fn lower(self) -> u32 {
        let c: u32 = self.into();
        if (0x41..=0x5A).contains(&c) { c + 0x20 } else { c }
    }
    fn upper(self) -> u32 {
        let c: u32 = self.into();
        if (0x61..=0x7A).contains(&c) { c - 0x20 } else { c }
    }
}

impl Ch for u8 {
    const NUL: u8 = 0;
    fn from_u32(c: u32) -> u8 {
        c as u8
    }
}

impl Ch for u16 {
    const NUL: u16 = 0;
    fn from_u32(c: u32) -> u16 {
        c as u16
    }
}

/// # Safety (all helpers below)
/// Pointers are NUL-terminated strings (or buffers of the stated size), as
/// the C functions require.
pub(crate) unsafe fn len<C: Ch>(s: *const C) -> usize {
    let mut n = 0;
    // SAFETY: see above.
    while unsafe { *s.add(n) } != C::NUL {
        n += 1;
    }
    n
}

pub(crate) unsafe fn nlen<C: Ch>(s: *const C, max: usize) -> usize {
    let mut n = 0;
    // SAFETY: see above.
    while n < max && unsafe { *s.add(n) } != C::NUL {
        n += 1;
    }
    n
}

unsafe fn copy<C: Ch>(dst: *mut C, src: *const C) -> *mut C {
    let mut i = 0;
    loop {
        // SAFETY: see above.
        let c = unsafe { *src.add(i) };
        unsafe { *dst.add(i) = c };
        if c == C::NUL {
            return dst;
        }
        i += 1;
    }
}

unsafe fn ncopy<C: Ch>(dst: *mut C, src: *const C, n: usize) -> *mut C {
    let mut i = 0;
    // SAFETY: see above; the rest of the n units are zero filled.
    unsafe {
        while i < n && *src.add(i) != C::NUL {
            *dst.add(i) = *src.add(i);
            i += 1;
        }
        while i < n {
            *dst.add(i) = C::NUL;
            i += 1;
        }
    }
    dst
}

unsafe fn ncat<C: Ch>(dst: *mut C, src: *const C, n: usize) -> *mut C {
    // SAFETY: see above.
    unsafe {
        let d = dst.add(len(dst));
        let k = nlen(src, n);
        for i in 0..k {
            *d.add(i) = *src.add(i);
        }
        *d.add(k) = C::NUL;
    }
    dst
}

unsafe fn ncmp<C: Ch>(a: *const C, b: *const C, n: usize, fold: bool) -> i32 {
    for i in 0..n {
        // SAFETY: see above.
        let (x, y) = unsafe { (*a.add(i), *b.add(i)) };
        let (x, y): (u32, u32) = if fold { (x.lower(), y.lower()) } else { (x.into(), y.into()) };
        if x != y {
            return sign(x as i32, y as i32);
        }
        if x == 0 {
            return 0;
        }
    }
    0
}

unsafe fn find<C: Ch>(s: *const C, c: C) -> *mut C {
    let mut p = s;
    loop {
        // SAFETY: see above.
        let x = unsafe { *p };
        if x == c {
            return p as *mut C;
        }
        if x == C::NUL {
            return core::ptr::null_mut();
        }
        p = unsafe { p.add(1) };
    }
}

unsafe fn rfind<C: Ch>(s: *const C, c: C) -> *mut C {
    let mut found = core::ptr::null_mut();
    let mut p = s;
    loop {
        // SAFETY: see above.
        let x = unsafe { *p };
        if x == c {
            found = p as *mut C;
        }
        if x == C::NUL {
            return found;
        }
        p = unsafe { p.add(1) };
    }
}

unsafe fn contains<C: Ch>(set: *const C, c: C) -> bool {
    // SAFETY: see above.
    c != C::NUL && unsafe { !find(set, c).is_null() }
}

unsafe fn spn<C: Ch>(s: *const C, set: *const C, inside: bool) -> usize {
    let mut n = 0;
    // SAFETY: see above.
    unsafe {
        while *s.add(n) != C::NUL && contains(set, *s.add(n)) == inside {
            n += 1;
        }
    }
    n
}

unsafe fn substr<C: Ch>(hay: *const C, needle: *const C) -> *mut C {
    // SAFETY: see above.
    unsafe {
        let n = len(needle);
        if n == 0 {
            return hay as *mut C;
        }
        let mut p = hay;
        while *p != C::NUL {
            if ncmp(p, needle, n, false) == 0 {
                return p as *mut C;
            }
            p = p.add(1);
        }
    }
    core::ptr::null_mut()
}

/// `strtok`'s scanner: the next token of `s` (or of `*context` when `s` is
/// null).
pub(crate) unsafe fn tok<C: Ch>(s: *mut C, delims: *const C, context: &mut *mut C) -> *mut C {
    // SAFETY: see above.
    unsafe {
        let mut p = if s.is_null() { *context } else { s };
        if p.is_null() {
            return p;
        }
        while *p != C::NUL && contains(delims, *p) {
            p = p.add(1);
        }
        let start = p;
        while *p != C::NUL && !contains(delims, *p) {
            p = p.add(1);
        }
        if *p != C::NUL {
            *p = C::NUL;
            p = p.add(1);
        }
        *context = p;
        if start == p { core::ptr::null_mut() } else { start }
    }
}

pub(crate) unsafe fn map<C: Ch>(s: *mut C, upper: bool) -> *mut C {
    let mut p = s;
    // SAFETY: see above.
    unsafe {
        while *p != C::NUL {
            *p = C::from_u32(if upper { (*p).upper() } else { (*p).lower() });
            p = p.add(1);
        }
    }
    s
}

unsafe fn dup<C: Ch>(s: *const C) -> *mut C {
    if s.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: see above.
    unsafe {
        let n = len(s) + 1;
        let p = crate::heap::alloc(n * size_of::<C>(), false) as *mut C;
        if !p.is_null() {
            core::ptr::copy_nonoverlapping(s, p, n);
        }
        p
    }
}

unsafe fn rev<C: Ch>(s: *mut C) -> *mut C {
    // SAFETY: see above.
    unsafe {
        let n = len(s);
        if n > 1 {
            core::slice::from_raw_parts_mut(s, n).reverse();
        }
    }
    s
}

// ----------------------------------------------------------------- narrow ----

macro_rules! narrow {
    ($($name:ident($($a:ident: $t:ty),*) -> $r:ty = $body:expr;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name($($a: $t),*) -> $r {
            // SAFETY: the caller passes C strings as documented.
            unsafe { $body }
        }
    )*};
}

type S = *const c_char;
type M = *mut c_char;

fn b(s: S) -> *const u8 {
    s.cast()
}

fn m(s: M) -> *mut u8 {
    s.cast()
}

narrow! {
    strlen(s: S) -> usize = len(b(s));
    strnlen(s: S, n: usize) -> usize = nlen(b(s), n);
    strcpy(d: M, s: S) -> M = copy(m(d), b(s)).cast();
    strncpy(d: M, s: S, n: usize) -> M = ncopy(m(d), b(s), n).cast();
    strcat(d: M, s: S) -> M = ncat(m(d), b(s), usize::MAX).cast();
    strncat(d: M, s: S, n: usize) -> M = ncat(m(d), b(s), n).cast();
    strcmp(x: S, y: S) -> i32 = ncmp(b(x), b(y), usize::MAX, false);
    strncmp(x: S, y: S, n: usize) -> i32 = ncmp(b(x), b(y), n, false);
    _stricmp(x: S, y: S) -> i32 = ncmp(b(x), b(y), usize::MAX, true);
    _strnicmp(x: S, y: S, n: usize) -> i32 = ncmp(b(x), b(y), n, true);
    _strcmpi(x: S, y: S) -> i32 = ncmp(b(x), b(y), usize::MAX, true);
    strchr(s: S, c: i32) -> M = find(b(s), c as u8).cast();
    strrchr(s: S, c: i32) -> M = rfind(b(s), c as u8).cast();
    strstr(h: S, n: S) -> M = substr(b(h), b(n)).cast();
    strspn(s: S, set: S) -> usize = spn(b(s), b(set), true);
    strcspn(s: S, set: S) -> usize = spn(b(s), b(set), false);
    _strlwr(s: M) -> M = map(m(s), false).cast();
    _strupr(s: M) -> M = map(m(s), true).cast();
    _strdup(s: S) -> M = dup(b(s)).cast();
    _strrev(s: M) -> M = rev(m(s)).cast();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn strpbrk(s: S, set: S) -> M {
    // SAFETY: C strings.
    unsafe {
        let n = spn(b(s), b(set), false);
        if *b(s).add(n) == 0 { core::ptr::null_mut() } else { s.add(n) as M }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn strtok(s: M, delims: S) -> M {
    let t = state::thread();
    // SAFETY: C strings; the per-thread position.
    unsafe { tok(m(s), b(delims), &mut t.strtok).cast() }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strset(s: M, c: i32) -> M {
    // SAFETY: a C string.
    unsafe {
        let n = len(b(s));
        core::ptr::write_bytes(s, c as u8, n);
    }
    s
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strnset(s: M, c: i32, n: usize) -> M {
    // SAFETY: a C string.
    unsafe {
        let k = nlen(b(s), n);
        core::ptr::write_bytes(s, c as u8, k);
    }
    s
}

// ------------------------------------------------------------------- wide ----

type W = *const u16;
type WM = *mut u16;

macro_rules! wide {
    ($($name:ident($($a:ident: $t:ty),*) -> $r:ty = $body:expr;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name($($a: $t),*) -> $r {
            // SAFETY: the caller passes wide C strings as documented.
            unsafe { $body }
        }
    )*};
}

wide! {
    wcslen(s: W) -> usize = len(s);
    wcsnlen(s: W, n: usize) -> usize = nlen(s, n);
    wcscpy(d: WM, s: W) -> WM = copy(d, s);
    wcsncpy(d: WM, s: W, n: usize) -> WM = ncopy(d, s, n);
    wcscat(d: WM, s: W) -> WM = ncat(d, s, usize::MAX);
    wcsncat(d: WM, s: W, n: usize) -> WM = ncat(d, s, n);
    wcscmp(x: W, y: W) -> i32 = ncmp(x, y, usize::MAX, false);
    wcsncmp(x: W, y: W, n: usize) -> i32 = ncmp(x, y, n, false);
    _wcsicmp(x: W, y: W) -> i32 = ncmp(x, y, usize::MAX, true);
    _wcsnicmp(x: W, y: W, n: usize) -> i32 = ncmp(x, y, n, true);
    wcschr(s: W, c: u16) -> WM = find(s, c);
    wcsrchr(s: W, c: u16) -> WM = rfind(s, c);
    wcsstr(h: W, n: W) -> WM = substr(h, n);
    wcsspn(s: W, set: W) -> usize = spn(s, set, true);
    wcscspn(s: W, set: W) -> usize = spn(s, set, false);
    _wcslwr(s: WM) -> WM = map(s, false);
    _wcsupr(s: WM) -> WM = map(s, true);
    _wcsdup(s: W) -> WM = dup(s);
    _wcsrev(s: WM) -> WM = rev(s);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcspbrk(s: W, set: W) -> WM {
    // SAFETY: wide C strings.
    unsafe {
        let n = spn(s, set, false);
        if *s.add(n) == 0 { core::ptr::null_mut() } else { s.add(n) as WM }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wcsset(s: WM, c: u16) -> WM {
    // SAFETY: a wide C string.
    unsafe { wmemset(s, c, len(s)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wcsnset(s: WM, c: u16, n: usize) -> WM {
    // SAFETY: a wide C string.
    unsafe { wmemset(s, c, nlen(s, n)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wmemcpy(d: WM, s: W, n: usize) -> WM {
    // SAFETY: the caller's buffers.
    unsafe { memcpy(d.cast(), s.cast(), n * 2).cast() }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wmemmove(d: WM, s: W, n: usize) -> WM {
    // SAFETY: the caller's buffers.
    unsafe { memmove(d.cast(), s.cast(), n * 2).cast() }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wmemset(d: WM, c: u16, n: usize) -> WM {
    for i in 0..n {
        // SAFETY: the caller's buffer.
        unsafe { *d.add(i) = c };
    }
    d
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wmemcmp(a: W, b: W, n: usize) -> i32 {
    for i in 0..n {
        // SAFETY: the caller's buffers.
        let (x, y) = unsafe { (*a.add(i), *b.add(i)) };
        if x != y {
            return sign(x.into(), y.into());
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wmemchr(s: W, c: u16, n: usize) -> WM {
    for i in 0..n {
        // SAFETY: the caller's buffer.
        if unsafe { *s.add(i) } == c {
            return unsafe { s.add(i) } as WM;
        }
    }
    core::ptr::null_mut()
}
