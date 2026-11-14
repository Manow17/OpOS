//! `qsort` and `bsearch` as the Microsoft runtimes do them.
//!
//! The C standard leaves the order of equal elements open, and which of
//! several equal elements `bsearch` finds, but programs can see both. Both
//! `msvcrt.dll` and `ucrtbase.dll` use the same algorithms, reproduced here
//! step for step (the same comparisons in the same order):
//!
//! * `qsort` is an iterative quicksort. Ranges of at most 8 elements are
//!   finished by a selection sort that moves the largest element to the end
//!   (the last of several equal largest ones stays put, the first one found
//!   moves). Larger ranges sort their first, middle and last elements, then
//!   partition around the middle one, whose position moves when it is
//!   swapped, skip the elements equal to it on both sides, and continue with
//!   the smaller part while the larger one waits on a stack.
//! * `bsearch` halves the range, looking at the middle element of an odd
//!   count and the one below the middle of an even count, and returns the
//!   first match it meets.
//!
//! Tests compare the final order and the sequence of comparator calls with
//! the host's DLLs.

/// Ranges this short are selection sorted.
const CUTOFF: isize = 8;

/// Swaps elements `a` and `b` (of `width` bytes).
///
/// # Safety
/// Both must be elements of the caller's array.
unsafe fn swap(base: *mut u8, width: usize, a: isize, b: isize) {
    if a != b {
        // SAFETY: two distinct elements of `width` bytes each.
        unsafe { core::ptr::swap_nonoverlapping(base.offset(a * width as isize), base.offset(b * width as isize), width) };
    }
}

/// Sorts `num` elements of `width` bytes at `base`. `cmp(a, b)` returns a
/// negative, zero or positive value as element `a` is below, equal to or
/// above element `b`.
///
/// # Safety
/// `base` must point at `num * width` writable bytes. `cmp` receives
/// pointers to elements of the array.
pub unsafe fn qsort(base: *mut u8, num: usize, width: usize, cmp: &mut dyn FnMut(*const u8, *const u8) -> i32) {
    if num < 2 || width == 0 {
        return;
    }
    let w = width as isize;
    let at = |i: isize| -> *const u8 {
        // SAFETY: indices stay inside the array (see the loops below).
        unsafe { base.offset(i * w) }
    };
    let mut c = |a: isize, b: isize| cmp(at(a), at(b));
    // Each pending range is pushed once and only the larger part waits, so
    // 64 entries cover any array that fits in memory.
    let mut stack = [(0isize, 0isize); 64];
    let mut depth = 0;
    let (mut lo, mut hi) = (0isize, num as isize - 1);
    loop {
        let size = hi - lo + 1;
        if size <= CUTOFF {
            // SAFETY: lo..=hi are elements.
            unsafe { short_sort(base, width, lo, hi, &mut c) };
        } else {
            let mut mid = lo + size / 2;
            // SAFETY (all swaps): indices between lo and hi.
            unsafe {
                if c(lo, mid) > 0 {
                    swap(base, width, lo, mid);
                }
                if c(lo, hi) > 0 {
                    swap(base, width, lo, hi);
                }
                if c(mid, hi) > 0 {
                    swap(base, width, mid, hi);
                }
            }
            let (mut loguy, mut higuy) = (lo, hi);
            loop {
                if mid > loguy {
                    loop {
                        loguy += 1;
                        if !(loguy < mid && c(loguy, mid) <= 0) {
                            break;
                        }
                    }
                }
                if mid <= loguy {
                    loop {
                        loguy += 1;
                        if !(loguy <= hi && c(loguy, mid) <= 0) {
                            break;
                        }
                    }
                }
                loop {
                    higuy -= 1;
                    if !(higuy > mid && c(higuy, mid) > 0) {
                        break;
                    }
                }
                if higuy < loguy {
                    break;
                }
                // SAFETY: lo <= loguy <= higuy <= hi.
                unsafe { swap(base, width, loguy, higuy) };
                if mid == higuy {
                    mid = loguy;
                }
            }
            // Skip the elements equal to the partition element.
            higuy += 1;
            if mid < higuy {
                loop {
                    higuy -= 1;
                    if !(higuy > mid && c(higuy, mid) == 0) {
                        break;
                    }
                }
            }
            if mid >= higuy {
                loop {
                    higuy -= 1;
                    if !(higuy > lo && c(higuy, mid) == 0) {
                        break;
                    }
                }
            }
            // Continue with the smaller part; the larger one waits.
            if higuy - lo >= hi - loguy {
                if lo < higuy {
                    stack[depth] = (lo, higuy);
                    depth += 1;
                }
                if loguy < hi {
                    lo = loguy;
                    continue;
                }
            } else {
                if loguy < hi {
                    stack[depth] = (loguy, hi);
                    depth += 1;
                }
                if lo < higuy {
                    hi = higuy;
                    continue;
                }
            }
        }
        if depth == 0 {
            return;
        }
        depth -= 1;
        (lo, hi) = stack[depth];
    }
}

/// Selection sort of elements lo..=hi: the largest goes last, repeatedly.
///
/// # Safety
/// lo..=hi are elements of the array at `base`.
unsafe fn short_sort(base: *mut u8, width: usize, lo: isize, mut hi: isize, c: &mut impl FnMut(isize, isize) -> i32) {
    while hi > lo {
        let mut max = lo;
        for p in lo + 1..=hi {
            if c(p, max) > 0 {
                max = p;
            }
        }
        // SAFETY: both in lo..=hi.
        unsafe { swap(base, width, max, hi) };
        hi -= 1;
    }
}

/// Finds an element equal to `key` in the sorted array of `num` elements;
/// `cmp(key, element)` compares like [`qsort`]'s comparator. Returns null
/// if there is none.
///
/// # Safety
/// `base` must point at `num * width` readable bytes.
pub unsafe fn bsearch(key: *const u8, base: *const u8, num: usize, width: usize, cmp: &mut dyn FnMut(*const u8, *const u8) -> i32) -> *const u8 {
    if num == 0 || width == 0 {
        return core::ptr::null();
    }
    let (mut lo, mut n) = (0usize, num);
    let at = |i: usize| -> *const u8 {
        // SAFETY: i < num.
        unsafe { base.add(i * width) }
    };
    while n > 0 {
        let half = n / 2;
        if half == 0 {
            // One element left.
            return if cmp(key, at(lo)) == 0 { at(lo) } else { core::ptr::null() };
        }
        let odd = n & 1 != 0;
        let mid = lo + if odd { half } else { half - 1 };
        let r = cmp(key, at(mid));
        if r == 0 {
            return at(mid);
        }
        if r < 0 {
            n = if odd { half } else { half - 1 };
        } else {
            lo = mid + 1;
            n = half;
        }
    }
    core::ptr::null()
}

#[cfg(test)]
mod tests;
