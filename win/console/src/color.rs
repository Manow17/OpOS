//! Colours: the console's default colour table and how the virtual
//! terminal's 256 colours and direct colours become one of its sixteen.

/// The default colour table (COLORREFs, 0x00BBGGRR), in the order of the
/// attribute nibbles: black, blue, green, cyan, red, magenta, yellow,
/// white, then the bright ones. These are the values Windows 11's console
/// reports for a new console (GetConsoleScreenBufferInfoEx).
pub const DEFAULT_TABLE: [u32; 16] = [
    0x0C0C0C, 0xDA3700, 0x0EA113, 0xDD963A, 0x1F0FC5, 0x981788, 0x009CC1, 0xCCCCCC, //
    0x767676, 0xFF783B, 0x0CC616, 0xD6D661, 0x5648E7, 0x9E00B4, 0xA5F1F9, 0xF2F2F2,
];

/// The attribute nibble of ANSI colour `n` (0..7: black, red, green,
/// yellow, blue, magenta, cyan, white): the console's nibbles have blue in
/// bit 0 and red in bit 2.
pub const fn from_ansi(n: u8) -> u8 {
    [0, 4, 2, 6, 1, 5, 3, 7][(n & 7) as usize]
}

/// The red, green and blue of colour `n` of the virtual terminal's 256
/// (16..231 a 6x6x6 cube, 232..255 greys; 0..15 are the console's own).
pub fn xterm(n: u8) -> (u8, u8, u8) {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    match n {
        0..=15 => {
            let c = DEFAULT_TABLE[usize::from(from_ansi(n & 7) | (n & 8))];
            (c as u8, (c >> 8) as u8, (c >> 16) as u8)
        }
        16..=231 => {
            let i = n - 16;
            (LEVELS[usize::from(i / 36)], LEVELS[usize::from(i / 6 % 6)], LEVELS[usize::from(i % 6)])
        }
        _ => {
            let g = 8 + 10 * (n - 232);
            (g, g, g)
        }
    }
}

/// The sixteen colours of the PC's text modes (0x00BBGGRR), which
/// Windows's console matches direct and 256-colour SGR colours against,
/// whatever its own table is: measured, pure red (255,0,0) becomes bright
/// red (12) and pure blue bright blue (9), where the nearest colours of
/// the default table would be the dark ones.
const LEGACY_TABLE: [u32; 16] = [
    0x000000, 0x800000, 0x008000, 0x808000, 0x000080, 0x800080, 0x008080, 0xC0C0C0, //
    0x808080, 0xFF0000, 0x00FF00, 0xFFFF00, 0x0000FF, 0xFF00FF, 0x00FFFF, 0xFFFFFF,
];

/// The attribute nibble whose legacy colour is nearest to (r, g, b)
/// (straight distance in RGB; the first of equally near ones).
pub fn nearest(r: u8, g: u8, b: u8) -> u8 {
    let mut best = (u32::MAX, 0u8);
    for (i, c) in LEGACY_TABLE.iter().enumerate() {
        let d = |a: u8, s: u32| -> u32 {
            let x = i32::from(a) - ((c >> s) & 0xFF) as i32;
            (x * x) as u32
        };
        let dist = d(r, 0) + d(g, 8) + d(b, 16);
        if dist < best.0 {
            best = (dist, i as u8);
        }
    }
    best.1
}

/// The attribute nibble of colour `n` of the 256.
pub fn index(n: u8) -> u8 {
    if n < 16 {
        from_ansi(n & 7) | (n & 8)
    } else {
        let (r, g, b) = xterm(n);
        nearest(r, g, b)
    }
}
