//! Row copies and fills for the blits' fast paths: SSE2 loops rather than
//! the DLL's `memmove` and `memset` (`rep movsb`, `rep stosb`), which an
//! emulator such as QEMU's TCG runs a byte at a time.

use core::arch::x86_64::{__m128i, _mm_loadu_si128, _mm_set1_epi32, _mm_storeu_si128};

/// Copies `n` bytes from `src` to `dst`; the two may overlap (as
/// `memmove`: backwards when `dst` is inside the source).
///
/// # Safety
/// Both ranges must be valid for `n` bytes.
pub unsafe fn copy(dst: *mut u8, src: *const u8, n: usize) {
    let (d, s) = (dst as usize, src as usize);
    // SAFETY: per the caller; the direction keeps every byte read before
    // it is overwritten (each step loads all its chunks before storing).
    unsafe {
        if d > s && d < s + n {
            let mut i = n;
            while i >= 64 {
                i -= 64;
                let a = _mm_loadu_si128(src.add(i) as *const __m128i);
                let b = _mm_loadu_si128(src.add(i + 16) as *const __m128i);
                let c = _mm_loadu_si128(src.add(i + 32) as *const __m128i);
                let e = _mm_loadu_si128(src.add(i + 48) as *const __m128i);
                _mm_storeu_si128(dst.add(i + 48) as *mut __m128i, e);
                _mm_storeu_si128(dst.add(i + 32) as *mut __m128i, c);
                _mm_storeu_si128(dst.add(i + 16) as *mut __m128i, b);
                _mm_storeu_si128(dst.add(i) as *mut __m128i, a);
            }
            while i >= 16 {
                i -= 16;
                _mm_storeu_si128(dst.add(i) as *mut __m128i, _mm_loadu_si128(src.add(i) as *const __m128i));
            }
            while i > 0 {
                i -= 1;
                dst.add(i).write_volatile(src.add(i).read());
            }
        } else {
            let mut i = 0;
            while i + 64 <= n {
                let a = _mm_loadu_si128(src.add(i) as *const __m128i);
                let b = _mm_loadu_si128(src.add(i + 16) as *const __m128i);
                let c = _mm_loadu_si128(src.add(i + 32) as *const __m128i);
                let e = _mm_loadu_si128(src.add(i + 48) as *const __m128i);
                _mm_storeu_si128(dst.add(i) as *mut __m128i, a);
                _mm_storeu_si128(dst.add(i + 16) as *mut __m128i, b);
                _mm_storeu_si128(dst.add(i + 32) as *mut __m128i, c);
                _mm_storeu_si128(dst.add(i + 48) as *mut __m128i, e);
                i += 64;
            }
            while i + 16 <= n {
                _mm_storeu_si128(dst.add(i) as *mut __m128i, _mm_loadu_si128(src.add(i) as *const __m128i));
                i += 16;
            }
            // (Volatile: kept a loop, not turned into a `memcpy` call.)
            while i < n {
                dst.add(i).write_volatile(src.add(i).read());
                i += 1;
            }
        }
    }
}

/// Sets `n` 32-bit pixels from `dst` to `v`.
///
/// # Safety
/// The range must be valid for `n` pixels.
pub unsafe fn fill32(dst: *mut u32, n: usize, v: u32) {
    // SAFETY: per the caller.
    unsafe {
        let w = _mm_set1_epi32(v as i32);
        let mut i = 0;
        while i + 16 <= n {
            _mm_storeu_si128(dst.add(i) as *mut __m128i, w);
            _mm_storeu_si128(dst.add(i + 4) as *mut __m128i, w);
            _mm_storeu_si128(dst.add(i + 8) as *mut __m128i, w);
            _mm_storeu_si128(dst.add(i + 12) as *mut __m128i, w);
            i += 16;
        }
        while i + 4 <= n {
            _mm_storeu_si128(dst.add(i) as *mut __m128i, w);
            i += 4;
        }
        while i < n {
            dst.add(i).write_volatile(v);
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    #[test]
    fn copies_like_memmove_in_both_directions() {
        for n in [0usize, 1, 15, 16, 17, 63, 64, 65, 200] {
            for shift in [0isize, 1, 3, 16, 17, 64, -1, -5, -16, -70] {
                let mut buf: Vec<u8> = (0..600).map(|i| i as u8).collect();
                let mut want = buf.clone();
                let s = 150usize;
                let d = (150 + shift) as usize;
                want.copy_within(s..s + n, d);
                let p = buf.as_mut_ptr();
                // SAFETY: both ranges inside the buffer.
                unsafe { copy(p.add(d), p.add(s), n) };
                assert_eq!(buf, want, "n {n} shift {shift}");
            }
        }
    }

    #[test]
    fn fills_every_pixel_and_no_more() {
        for n in [0usize, 1, 3, 4, 5, 16, 17, 33] {
            let mut buf = alloc::vec![7u32; 40];
            // SAFETY: inside the buffer.
            unsafe { fill32(buf.as_mut_ptr().add(2), n, 0xABCD) };
            for (i, &v) in buf.iter().enumerate() {
                assert_eq!(v, if (2..2 + n).contains(&i) { 0xABCD } else { 7 }, "n {n} at {i}");
            }
        }
    }
}
