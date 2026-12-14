//! `<stdlib.h>` functions that are not about memory or numbers in text:
//! `abs`/`div`, `qsort`/`bsearch`, `rand`, bit rotations.

use crate::state::{self, EINVAL, set_errno};
use core::ffi::c_void;

#[unsafe(no_mangle)]
pub extern "C" fn abs(v: i32) -> i32 {
    v.wrapping_abs()
}

#[unsafe(no_mangle)]
pub extern "C" fn labs(v: i32) -> i32 {
    v.wrapping_abs()
}

#[unsafe(no_mangle)]
pub extern "C" fn llabs(v: i64) -> i64 {
    v.wrapping_abs()
}

#[unsafe(no_mangle)]
pub extern "C" fn _abs64(v: i64) -> i64 {
    v.wrapping_abs()
}

#[repr(C)]
pub struct Div {
    pub quot: i32,
    pub rem: i32,
}

#[repr(C)]
pub struct LlDiv {
    pub quot: i64,
    pub rem: i64,
}

#[unsafe(no_mangle)]
pub extern "C" fn div(a: i32, b: i32) -> Div {
    Div { quot: a.wrapping_div(b), rem: a.wrapping_rem(b) }
}

#[unsafe(no_mangle)]
pub extern "C" fn ldiv(a: i32, b: i32) -> Div {
    div(a, b)
}

#[unsafe(no_mangle)]
pub extern "C" fn lldiv(a: i64, b: i64) -> LlDiv {
    LlDiv { quot: a.wrapping_div(b), rem: a.wrapping_rem(b) }
}

#[unsafe(no_mangle)]
pub extern "C" fn imaxdiv(a: i64, b: i64) -> LlDiv {
    lldiv(a, b)
}

// --------------------------------------------------- sorting, searching ----

type Cmp = unsafe extern "C" fn(*const c_void, *const c_void) -> i32;
type CmpS = unsafe extern "C" fn(*mut c_void, *const c_void, *const c_void) -> i32;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn qsort(base: *mut c_void, num: usize, width: usize, cmp: Cmp) {
    // SAFETY: the caller's array and comparator.
    unsafe { opos_rtl::sort::qsort(base.cast(), num, width, &mut |a, b| cmp(a.cast(), b.cast())) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn qsort_s(base: *mut c_void, num: usize, width: usize, cmp: Option<CmpS>, context: *mut c_void) {
    let Some(cmp) = cmp else {
        set_errno(EINVAL);
        return;
    };
    if base.is_null() && num != 0 {
        set_errno(EINVAL);
        return;
    }
    // SAFETY: the caller's array and comparator.
    unsafe { opos_rtl::sort::qsort(base.cast(), num, width, &mut |a, b| cmp(context, a.cast(), b.cast())) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bsearch(key: *const c_void, base: *const c_void, num: usize, width: usize, cmp: Cmp) -> *mut c_void {
    // SAFETY: the caller's array and comparator.
    unsafe { opos_rtl::sort::bsearch(key.cast(), base.cast(), num, width, &mut |a, b| cmp(a.cast(), b.cast())) as *mut c_void }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn bsearch_s(key: *const c_void, base: *const c_void, num: usize, width: usize, cmp: Option<CmpS>, context: *mut c_void) -> *mut c_void {
    let Some(cmp) = cmp else {
        set_errno(EINVAL);
        return core::ptr::null_mut();
    };
    // SAFETY: the caller's array and comparator.
    unsafe { opos_rtl::sort::bsearch(key.cast(), base.cast(), num, width, &mut |a, b| cmp(context, a.cast(), b.cast())) as *mut c_void }
}

// ------------------------------------------------------------- rand ----

/// The runtimes' generator: x = x * 214013 + 2531011 per thread, 15 bits
/// of the high half.
#[unsafe(no_mangle)]
pub extern "C" fn rand() -> i32 {
    let t = state::thread();
    t.rand = t.rand.wrapping_mul(214013).wrapping_add(2531011);
    ((t.rand >> 16) & 0x7FFF) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn srand(seed: u32) {
    state::thread().rand = seed;
}

/// `rand_s`: a random number from the kernel's generator
/// ([`opos_dllrt::gen_random`]). 0, or EINVAL for a null
/// pointer (after the invalid-parameter handler).
///
/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rand_s(out: *mut u32) -> i32 {
    if out.is_null() {
        crate::misc::_invalid_parameter_noinfo();
        set_errno(EINVAL);
        return EINVAL;
    }
    let mut b = [0u8; 4];
    opos_dllrt::gen_random(&mut b);
    // SAFETY: the caller's out pointer.
    unsafe { *out = u32::from_le_bytes(b) };
    0
}

// --------------------------------------------------------- bit twiddles ----

#[unsafe(no_mangle)]
pub extern "C" fn _rotl(v: u32, n: i32) -> u32 {
    v.rotate_left(n as u32 & 31)
}

#[unsafe(no_mangle)]
pub extern "C" fn _rotr(v: u32, n: i32) -> u32 {
    v.rotate_right(n as u32 & 31)
}

#[unsafe(no_mangle)]
pub extern "C" fn _lrotl(v: u32, n: i32) -> u32 {
    _rotl(v, n)
}

#[unsafe(no_mangle)]
pub extern "C" fn _lrotr(v: u32, n: i32) -> u32 {
    _rotr(v, n)
}

#[unsafe(no_mangle)]
pub extern "C" fn _rotl64(v: u64, n: i32) -> u64 {
    v.rotate_left(n as u32 & 63)
}

#[unsafe(no_mangle)]
pub extern "C" fn _rotr64(v: u64, n: i32) -> u64 {
    v.rotate_right(n as u32 & 63)
}

#[unsafe(no_mangle)]
pub extern "C" fn _byteswap_ushort(v: u16) -> u16 {
    v.swap_bytes()
}

#[unsafe(no_mangle)]
pub extern "C" fn _byteswap_ulong(v: u32) -> u32 {
    v.swap_bytes()
}

#[unsafe(no_mangle)]
pub extern "C" fn _byteswap_uint64(v: u64) -> u64 {
    v.swap_bytes()
}
