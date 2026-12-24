//! QR codes (ISO/IEC 18004, model 2), written from the standard: text as
//! bytes, error correction level M, which survives 15% of the picture being
//! unreadable. [`encode`] is all the kernel needs; the layout is public for
//! the reader in `xtask`.

use alloc::vec;
use alloc::vec::Vec;

pub const VERSIONS: usize = 40;

/// Level M: correction codewords in each block, and blocks, by version (the
/// standard's table 9).
const CORRECTION: [u8; VERSIONS] = [
    10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, //
    26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28,
];
const BLOCKS: [u8; VERSIONS] = [
    1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, //
    17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49,
];

/// Level M in the format information.
const LEVEL: u32 = 0b00;
/// Data that is bytes.
pub const MODE_BYTES: u32 = 0b0100;

/// Modules along a side.
pub const fn size(version: usize) -> usize {
    17 + 4 * version
}

/// Bits that say how many bytes follow.
pub const fn count_bits(version: usize) -> usize {
    if version < 10 { 8 } else { 16 }
}

/// How a version's codewords are cut into blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cut {
    pub blocks: usize,
    /// Data codewords of the first blocks; the last `longer` have one more.
    pub data: usize,
    pub longer: usize,
    pub correction: usize,
}

impl Cut {
    pub fn of(version: usize) -> Cut {
        let codewords = Layout::of(version).path.len() / 8;
        let (blocks, correction) = (usize::from(BLOCKS[version - 1]), usize::from(CORRECTION[version - 1]));
        let data = codewords - blocks * correction;
        Cut { blocks, data: data / blocks, longer: data % blocks, correction }
    }

    /// Data codewords of block `i`.
    pub fn length(&self, i: usize) -> usize {
        self.data + usize::from(i >= self.blocks - self.longer)
    }

    pub fn total(&self) -> usize {
        self.data * self.blocks + self.longer
    }

    /// Where each codeword of the picture comes from, in its order: the block
    /// and the place in it (data first, then correction).
    pub fn order(&self) -> Vec<(usize, usize)> {
        let mut order = Vec::new();
        for at in 0..=self.data {
            order.extend((0..self.blocks).filter(|&b| at < self.length(b)).map(|b| (b, at)));
        }
        for at in 0..self.correction {
            order.extend((0..self.blocks).map(|b| (b, self.length(b) + at)));
        }
        order
    }
}

/// How many bytes of text a version holds.
pub fn capacity(version: usize) -> usize {
    (Cut::of(version).total() * 8 - 4 - count_bits(version)) / 8
}

/// The parts of a version's picture that carry no data.
pub struct Layout {
    pub size: usize,
    /// Row by row: the fixed module (true: dark), or None for data and for
    /// the format's and the version's bits.
    pub fixed: Vec<Option<bool>>,
    /// The data's modules (x, y), in the order of its bits.
    pub path: Vec<(usize, usize)>,
}

/// Centres of the small squares, along a side.
pub fn alignments(version: usize) -> Vec<usize> {
    if version == 1 {
        return Vec::new();
    }
    let (count, last) = (version / 7 + 2, size(version) - 7);
    let step = if version == 32 { 26 } else { (last - 6).div_ceil(2 * (count - 1)) * 2 };
    let mut at: Vec<usize> = (0..count - 1).map(|i| last - i * step).collect();
    at.push(6);
    at.reverse();
    at
}

/// Where the format's 15 bits stand, the lowest first, both times.
pub fn format_places(size: usize) -> [[(usize, usize); 15]; 2] {
    let near = core::array::from_fn(|i| match i {
        0..=5 => (8, i),
        6 => (8, 7),
        7 => (8, 8),
        8 => (7, 8),
        _ => (14 - i, 8),
    });
    let far = core::array::from_fn(|i| if i < 8 { (size - 1 - i, 8) } else { (8, size - 15 + i) });
    [near, far]
}

/// Where the version's 18 bits stand (from version 7 on), both times.
pub fn version_places(size: usize) -> [[(usize, usize); 18]; 2] {
    [core::array::from_fn(|i| (size - 11 + i % 3, i / 3)), core::array::from_fn(|i| (i / 3, size - 11 + i % 3))]
}

impl Layout {
    pub fn of(version: usize) -> Layout {
        let size = size(version);
        let mut fixed = vec![None; size * size];
        let mut taken = vec![false; size * size];
        let mut put = |x: usize, y: usize, dark: Option<bool>| {
            fixed[y * size + x] = dark;
            taken[y * size + x] = true;
        };
        for i in 0..size {
            put(i, 6, Some(i % 2 == 0));
            put(6, i, Some(i % 2 == 0));
        }
        // The three large squares with their light border.
        for (cx, cy) in [(3, 3), (size - 4, 3), (3, size - 4)] {
            for y in cy.saturating_sub(4)..(cy + 5).min(size) {
                for x in cx.saturating_sub(4)..(cx + 5).min(size) {
                    let ring = x.abs_diff(cx).max(y.abs_diff(cy));
                    put(x, y, Some(ring != 2 && ring != 4));
                }
            }
        }
        let small = alignments(version);
        for &cy in &small {
            for &cx in &small {
                let (near, far) = (6, size - 7);
                if [(near, near), (near, far), (far, near)].contains(&(cx, cy)) {
                    continue; // a large square is there
                }
                for y in cy - 2..=cy + 2 {
                    for x in cx - 2..=cx + 2 {
                        put(x, y, Some(x.abs_diff(cx).max(y.abs_diff(cy)) != 1));
                    }
                }
            }
        }
        for (x, y) in format_places(size).into_iter().flatten() {
            put(x, y, None);
        }
        put(8, size - 8, Some(true));
        if version >= 7 {
            for (x, y) in version_places(size).into_iter().flatten() {
                put(x, y, None);
            }
        }
        // Two columns at a time from the right, up and down in turn; the
        // column of the timing pattern is stepped over.
        let mut path = Vec::new();
        let mut upwards = true;
        for right in (1..size).rev().step_by(2).map(|r| if r <= 6 { r - 1 } else { r }) {
            for i in 0..size {
                let y = if upwards { size - 1 - i } else { i };
                path.extend([right, right.wrapping_sub(1)].into_iter().filter(|&x| x < size && !taken[y * size + x]).map(|x| (x, y)));
            }
            upwards = !upwards;
        }
        Layout { size, fixed, path }
    }
}

/// Whether mask `mask` turns the data module at (x, y) over.
pub fn masked(mask: u32, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y) % 2 == 0,
        1 => y % 2 == 0,
        2 => x % 3 == 0,
        3 => (x + y) % 3 == 0,
        4 => (x / 3 + y / 2) % 2 == 0,
        5 => x * y % 2 + x * y % 3 == 0,
        6 => (x * y % 2 + x * y % 3) % 2 == 0,
        _ => ((x + y) % 2 + x * y % 3) % 2 == 0,
    }
}

/// `value` with `bits` check bits behind it: the remainder by `generator`.
const fn checked(value: u32, generator: u32, bits: u32) -> u32 {
    let mut rest = value << bits;
    while rest >> bits != 0 {
        rest ^= generator << (31 - rest.leading_zeros() - bits);
    }
    value << bits | rest
}

/// The format's 15 bits for level M and this mask.
pub const fn format_bits(mask: u32) -> u32 {
    checked(LEVEL << 3 | mask, 0x537, 10) ^ 0x5412
}

/// The version's 18 bits.
pub const fn version_bits(version: usize) -> u32 {
    checked(version as u32, 0x1F25, 12)
}

/// Multiplication in the field of 256 elements the correction counts in.
pub const fn multiply(a: u8, b: u8) -> u8 {
    let (mut a, mut b, mut out) = (a as u32, b as u32, 0);
    while b != 0 {
        if b & 1 != 0 {
            out ^= a;
        }
        a <<= 1;
        if a & 0x100 != 0 {
            a ^= 0x11D;
        }
        b >>= 1;
    }
    out as u8
}

/// The correction codewords of `data`: its remainder by the polynomial with
/// the roots 1, 2, 4, 8, ...
fn correction(data: &[u8], count: usize) -> Vec<u8> {
    let mut generator = vec![0u8; count]; // without the leading 1
    generator[count - 1] = 1;
    let mut root = 1;
    for _ in 0..count {
        for i in 0..count {
            generator[i] = multiply(generator[i], root) ^ generator.get(i + 1).copied().unwrap_or(0);
        }
        root = multiply(root, 2);
    }
    let mut rest = vec![0u8; count];
    for &d in data {
        let lead = d ^ rest[0];
        rest.rotate_left(1);
        rest[count - 1] = 0;
        for (r, g) in rest.iter_mut().zip(&generator) {
            *r ^= multiply(*g, lead);
        }
    }
    rest
}

/// A finished picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Code {
    pub version: usize,
    pub size: usize,
    /// Row by row; true is dark.
    pub modules: Vec<bool>,
}

impl Code {
    pub fn dark(&self, x: usize, y: usize) -> bool {
        self.modules[y * self.size + x]
    }
}

/// The smallest code that holds `text`; None: it is too long for any.
pub fn encode(text: &[u8]) -> Option<Code> {
    let version = (1..=VERSIONS).find(|&v| capacity(v) >= text.len())?;
    let layout = Layout::of(version);
    let words = codewords(text, version);
    (0..8).map(|mask| draw(version, &layout, &words, mask)).min_by_key(penalty)
}

/// The text as this version's codewords, in the picture's order.
fn codewords(text: &[u8], version: usize) -> Vec<u8> {
    let cut = Cut::of(version);
    let mut bits: Vec<bool> = Vec::new();
    let mut push = |value: usize, count: usize| bits.extend((0..count).rev().map(|i| value >> i & 1 != 0));
    push(MODE_BYTES as usize, 4);
    push(text.len(), count_bits(version));
    for &b in text {
        push(usize::from(b), 8);
    }
    // The end's four zeros as far as they fit, then whole codewords.
    let room = cut.total() * 8;
    bits.resize((bits.len() + 4).min(room).next_multiple_of(8), false);
    let mut data: Vec<u8> = bits.chunks(8).map(|c| c.iter().fold(0, |a, &b| a << 1 | u8::from(b))).collect();
    let used = data.len();
    data.extend([0xEC, 0x11].into_iter().cycle().take(cut.total() - used));

    let mut rest = &data[..];
    let blocks: Vec<Vec<u8>> = (0..cut.blocks)
        .map(|i| {
            let (block, behind) = rest.split_at(cut.length(i));
            rest = behind;
            let mut block = block.to_vec();
            block.extend(correction(&block, cut.correction));
            block
        })
        .collect();
    cut.order().into_iter().map(|(block, at)| blocks[block][at]).collect()
}

fn draw(version: usize, layout: &Layout, words: &[u8], mask: u32) -> Code {
    let size = layout.size;
    let mut modules: Vec<bool> = layout.fixed.iter().map(|m| m.unwrap_or(false)).collect();
    for (i, &(x, y)) in layout.path.iter().enumerate() {
        // The few modules behind the last codeword stay light, but are masked.
        let bit = words.get(i / 8).is_some_and(|w| w >> (7 - i % 8) & 1 != 0);
        modules[y * size + x] = bit != masked(mask, x, y);
    }
    let mut write = |places: &[(usize, usize)], bits: u32| {
        for (i, &(x, y)) in places.iter().enumerate() {
            modules[y * size + x] = bits >> i & 1 != 0;
        }
    };
    for places in format_places(size) {
        write(&places, format_bits(mask));
    }
    if version >= 7 {
        for places in version_places(size) {
            write(&places, version_bits(version));
        }
    }
    Code { version, size, modules }
}

/// How hard a picture is to read, by the standard's four rules: long runs of
/// one colour, blocks of one colour, what looks like a large square, and
/// more of one colour than of the other.
fn penalty(code: &Code) -> usize {
    let size = code.size;
    let mut points = 0;
    for turned in [false, true] {
        let at = |line: usize, i: usize| if turned { code.dark(line, i) } else { code.dark(i, line) };
        for line in 0..size {
            let mut run = 0;
            for i in 0..size {
                run = if i > 0 && at(line, i) == at(line, i - 1) { run + 1 } else { 1 };
                points += match run {
                    5 => 3,
                    6.. => 1,
                    _ => 0,
                };
            }
            // 1:1:3:1:1 with four light ones on a side.
            for start in 0..size - 10 {
                let seen = (0..11).fold(0u32, |a, i| a << 1 | u32::from(at(line, start + i)));
                if seen == 0b1011101_0000 || seen == 0b0000_1011101 {
                    points += 40;
                }
            }
        }
    }
    for y in 1..size {
        for x in 1..size {
            let c = code.dark(x, y);
            if c == code.dark(x - 1, y) && c == code.dark(x, y - 1) && c == code.dark(x - 1, y - 1) {
                points += 3;
            }
        }
    }
    let dark = code.modules.iter().filter(|m| **m).count();
    points + (dark * 20).abs_diff(size * size * 10) / (size * size) * 10
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes a version holds at level M: the standard's table 7.
    const CAPACITY: [usize; VERSIONS] = [
        14, 26, 42, 62, 84, 106, 122, 152, 180, 213, 251, 287, 331, 362, 412, 450, 504, 560, 624, 666, //
        711, 779, 857, 911, 997, 1059, 1125, 1190, 1264, 1370, 1452, 1538, 1628, 1722, 1809, 1911, 1989, 2099, 2213, 2331,
    ];

    #[test]
    fn capacities_are_the_standards() {
        for v in 1..=VERSIONS {
            assert_eq!(capacity(v), CAPACITY[v - 1], "version {v}");
        }
    }

    /// Annex E's rows, some of them.
    #[test]
    fn small_squares_stand_where_the_standard_has_them() {
        assert_eq!(alignments(2), [6, 18]);
        assert_eq!(alignments(7), [6, 22, 38]);
        assert_eq!(alignments(20), [6, 34, 62, 90]);
        assert_eq!(alignments(25), [6, 32, 58, 84, 110]);
        assert_eq!(alignments(32), [6, 34, 60, 86, 112, 138]);
        assert_eq!(alignments(39), [6, 26, 54, 82, 110, 138, 166]);
        assert_eq!(alignments(40), [6, 30, 58, 86, 114, 142, 170]);
    }

    /// The standard's worked example (annex I): 01234567 as a 1-M code.
    #[test]
    fn correction_of_the_standards_example() {
        let data = [0x10, 0x20, 0x0C, 0x56, 0x61, 0x80, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11];
        assert_eq!(correction(&data, 10), [0xA5, 0x24, 0xD4, 0xC1, 0xED, 0x36, 0xC7, 0x87, 0x2C, 0x55]);
    }

    /// The examples of annexes C and D.
    #[test]
    fn check_bits_of_the_standards_examples() {
        assert_eq!(format_bits(0b101), 0b100000011001110);
        assert_eq!(version_bits(7), 0b000111110010010100);
    }

    #[test]
    fn every_module_has_one_purpose() {
        for v in 1..=VERSIONS {
            let l = Layout::of(v);
            let mut seen: Vec<u8> = l.fixed.iter().map(|f| u8::from(f.is_some())).collect();
            for &(x, y) in &l.path {
                seen[y * l.size + x] += 1;
            }
            for (x, y) in format_places(l.size).into_iter().flatten().chain(version_places(l.size).into_iter().flatten().filter(|_| v >= 7)) {
                seen[y * l.size + x] += 1;
            }
            assert!(seen.iter().all(|&n| n == 1), "version {v}");
            let mut order = Cut::of(v).order();
            assert_eq!(order.len(), l.path.len() / 8);
            order.sort_unstable();
            order.dedup();
            assert_eq!(order.len(), l.path.len() / 8, "version {v}");
        }
    }

    #[test]
    fn the_smallest_code_that_fits() {
        assert_eq!(encode(&[b'a'; 14]).unwrap().version, 1);
        assert_eq!(encode(&[b'a'; 15]).unwrap().version, 2);
        assert_eq!(encode(b"").unwrap().version, 1);
        assert_eq!(encode(&[b'a'; 2331]).unwrap().version, 40);
        assert!(encode(&[b'a'; 2332]).is_none());
    }
}
