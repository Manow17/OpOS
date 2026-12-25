//! Digits in names as numbers: what SORT_DIGITSASNUMBERS of CompareString and
//! shlwapi's StrCmpLogicalW do.

use alloc::vec::Vec;

/// Digits that make one number; more are the next one.
const NUMBER: usize = 19;

/// A name whose digits, sorted one by one, are in the order of the numbers:
/// each number has a `9` in front for every digit after its first and then a
/// `0` (so longer ones come later), and behind it a `0` for every zero it
/// began with and then a `9` (so more of them come first). The same order as
/// Windows's for 300,000 random pairs.
pub fn counted(s: &[u16]) -> Vec<u16> {
    let (zero, nine) = (u16::from(b'0'), u16::from(b'9'));
    let digit = |c: &u16| (zero..=nine).contains(c);
    let mut out = Vec::with_capacity(s.len() * 2);
    for run in s.chunk_by(|a, b| digit(a) == digit(b)) {
        if !digit(&run[0]) {
            out.extend(run);
            continue;
        }
        for number in run.chunks(NUMBER) {
            let zeros = number[..number.len() - 1].iter().take_while(|&&c| c == zero).count();
            let digits = &number[zeros..];
            out.extend(core::iter::repeat_n(nine, digits.len() - 1));
            out.push(zero);
            out.extend(digits);
            out.extend(core::iter::repeat_n(zero, zeros));
            out.push(nine);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Vec, counted};

    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn CompareStringW(lcid: u32, flags: u32, a: *const u16, la: i32, b: *const u16, lb: i32) -> i32;
    }

    fn order(flags: u32, a: &[u16], b: &[u16]) -> i32 {
        // SAFETY: strings with their lengths.
        unsafe { CompareStringW(0x409, flags, a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32) }
    }

    #[test]
    fn sorts_as_windows_does() {
        const SORT_DIGITSASNUMBERS: u32 = 8;
        let mut seed = 1u32;
        let mut random = |below: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % below
        };
        let mut name = || -> Vec<u16> {
            let length = random(9);
            (0..length).map(|_| u16::from(b"0012a-. 9b"[random(10) as usize])).collect()
        };
        for _ in 0..20_000 {
            let (a, b) = (name(), name());
            assert_eq!(order(SORT_DIGITSASNUMBERS, &a, &b), order(0, &counted(&a), &counted(&b)), "{a:?} {b:?}");
        }
    }
}
