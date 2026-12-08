//! Raster operations: how a pen or brush (P), a source (S) and the
//! destination (D) combine, bit by bit. Measured on Windows 11 they work on
//! the whole pixel value, including the top byte of 32-bit pixels
//! (NOTSRCCOPY of black writes 0xFFFFFFFF, WHITENESS too).

/// R2_*: a binary operation is `1 + ` a 4-bit truth table, bit
/// `P << 1 | D` giving the result.
pub const R2_BLACK: u32 = 1;
pub const R2_NOT: u32 = 6;
pub const R2_XORPEN: u32 = 7;
pub const R2_NOP: u32 = 11;
pub const R2_COPYPEN: u32 = 13;
pub const R2_WHITE: u32 = 16;

pub const SRCCOPY: u32 = 0x00CC_0020;
pub const PATCOPY: u32 = 0x00F0_0021;
pub const PATINVERT: u32 = 0x005A_0049;
pub const DSTINVERT: u32 = 0x0055_0009;
pub const BLACKNESS: u32 = 0x0000_0042;
pub const WHITENESS: u32 = 0x00FF_0062;

/// Binary raster operation `code` (R2_*) of pen `p` and destination `d`.
pub fn rop2(code: u32, p: u32, d: u32) -> u32 {
    match code {
        R2_COPYPEN => p,
        R2_NOP => d,
        R2_XORPEN => p ^ d,
        R2_NOT => !d,
        R2_BLACK => 0,
        R2_WHITE => u32::MAX,
        _ => {
            let t = code.wrapping_sub(1) & 15;
            let mut r = 0;
            if t & 1 != 0 {
                r |= !p & !d;
            }
            if t & 2 != 0 {
                r |= !p & d;
            }
            if t & 4 != 0 {
                r |= p & !d;
            }
            if t & 8 != 0 {
                r |= p & d;
            }
            r
        }
    }
}

/// The 8-bit truth table of a ternary raster operation (bits 16..23 of
/// the ROP code): bit `P << 2 | S << 1 | D` is the result.
pub const fn table(rop: u32) -> u32 {
    (rop >> 16) & 0xFF
}

/// Whether the operation reads the source, the pattern, the destination.
pub const fn uses_source(rop: u32) -> bool {
    let t = table(rop);
    ((t >> 2) & 0x33) != (t & 0x33)
}

pub const fn uses_pattern(rop: u32) -> bool {
    let t = table(rop);
    ((t >> 4) & 0x0F) != (t & 0x0F)
}

pub const fn uses_dest(rop: u32) -> bool {
    let t = table(rop);
    ((t >> 1) & 0x55) != (t & 0x55)
}

/// Ternary raster operation `rop` of pattern `p`, source `s` and
/// destination `d`.
pub fn rop3(rop: u32, p: u32, s: u32, d: u32) -> u32 {
    match table(rop) {
        0xCC => s,
        0xF0 => p,
        0xAA => d,
        0x66 => s ^ d,
        0x88 => s & d,
        0xEE => s | d,
        0x5A => p ^ d,
        0x55 => !d,
        0x33 => !s,
        0x00 => 0,
        0xFF => u32::MAX,
        t => {
            let mut r = 0;
            for i in 0..8 {
                if t & (1 << i) != 0 {
                    let pp = if i & 4 != 0 { p } else { !p };
                    let ss = if i & 2 != 0 { s } else { !s };
                    let dd = if i & 1 != 0 { d } else { !d };
                    r |= pp & ss & dd;
                }
            }
            r
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Measured: BitBlt of a 32 bpp source into a 32 bpp DIB with a solid
    /// brush RGB(0x33, 0x66, 0x99) (pixel 0x00336699).
    #[test]
    fn ternary_operations_as_measured() {
        let src = [0x000000u32, 0xFFFFFF, 0x5A5A5A, 0xC3A50F];
        let dst = |k: u32| 0x0F0F0F + 0x3C1E0A * k;
        let p = 0x336699;
        let cases: &[(u32, [u32; 4])] = &[
            (0x00CC0020, [0x00000000, 0x00ffffff, 0x005a5a5a, 0x00c3a50f]),
            (0x00660046, [0x000f0f0f, 0x00b4d2e6, 0x00dd1179, 0x0000cc22]),
            (0x00330008, [0xffffffff, 0xff000000, 0xffa5a5a5, 0xff3c5af0]),
            (0x00bb0226, [0xffffffff, 0xff4b2d19, 0xffa7efa7, 0xffff7bfd]),
            (0x00fb0a09, [0xffffffff, 0xff7b6f99, 0xffb7efbf, 0xffff7ffd]),
            (0x005a0049, [0x003c6996, 0x00784b80, 0x00b42dba, 0x00f00fb4]),
            (0x00e20746, [0x000f0f0f, 0x00336699, 0x00974339, 0x00036c29]),
            (0x00b8074a, [0x00336699, 0x004b2d19, 0x00236e83, 0x00f3639d]),
            (0x00ff0062, [0xffffffff; 4]),
        ];
        for &(rop, want) in cases {
            for k in 0..4 {
                assert_eq!(rop3(rop, p, src[k], dst(k as u32)), want[k], "rop {rop:08x} pixel {k}");
            }
        }
        assert!(uses_source(SRCCOPY) && !uses_pattern(SRCCOPY) && !uses_dest(SRCCOPY));
        assert!(!uses_source(PATINVERT) && uses_pattern(PATINVERT) && uses_dest(PATINVERT));
    }

    #[test]
    fn binary_operations_follow_their_tables() {
        for code in 1..=16 {
            let t = code - 1;
            for (p, d) in [(0u32, 0u32), (0, 1), (1, 0), (1, 1)] {
                assert_eq!(rop2(code, p, d) & 1, (t >> (p << 1 | d)) & 1, "R2 {code}");
            }
        }
    }
}
