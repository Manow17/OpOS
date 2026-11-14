//! The C library functions ntdll exports (and uses itself).

use core::ffi::c_void;

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    // SAFETY: caller contract of memcpy.
    unsafe { core::arch::asm!("rep movsb", inout("rcx") n => _, inout("rdi") dst => _, inout("rsi") src => _, options(nostack, preserves_flags)) };
    dst
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memmove(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void {
    let (d, s) = (dst as usize, src as usize);
    if d <= s || d >= s + n {
        // SAFETY: a forward copy is safe when dst is below src or disjoint.
        unsafe { memcpy(dst, src, n) }
    } else {
        // SAFETY: backward copy for an overlapping dst above src.
        unsafe {
            core::arch::asm!("std", "rep movsb", "cld",
                 inout("rcx") n => _, inout("rdi") d + n - 1 => _, inout("rsi") s + n - 1 => _,
                 options(nostack));
        }
        dst
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut c_void, value: i32, n: usize) -> *mut c_void {
    // SAFETY: caller contract of memset.
    unsafe { core::arch::asm!("rep stosb", inout("rcx") n => _, inout("rdi") dst => _, in("al") value as u8, options(nostack, preserves_flags)) };
    dst
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    let (a, b) = (a as *const u8, b as *const u8);
    for i in 0..n {
        // SAFETY: caller contract of memcmp.
        let (x, y) = unsafe { (a.add(i).read(), b.add(i).read()) };
        if x != y {
            return i32::from(x) - i32::from(y);
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn strlen(s: *const core::ffi::c_char) -> usize {
    let mut n = 0;
    // SAFETY: caller contract: NUL-terminated.
    while unsafe { s.add(n).read() } != 0 {
        n += 1;
    }
    n
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcslen(s: *const u16) -> usize {
    let mut n = 0;
    // SAFETY: caller contract: NUL-terminated.
    while unsafe { s.add(n).read() } != 0 {
        n += 1;
    }
    n
}
