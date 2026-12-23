//! BC6H: three half floats a texel, with or without a sign. Fourteen modes
//! spread the bits of one or two pairs of colours over the block.

use super::{Bits, ONE, shapes, weight};
use crate::float::half;

/// A mode: bits of the first colour's channels, bits of the others' (which
/// are differences from the first where `differs`), pairs, and where each bit
/// of the block belongs.
struct Mode {
    base: u32,
    other: [u32; 3],
    differs: bool,
    pairs: u32,
    fields: [u8; 77], // 16 * end + 64 * channel + bit; NONE after the last
}

const NONE: u8 = 0xff;

/// Reads the fields in the order they lie in the block, as the format's
/// description names them: red, green or blue of the ends w, x, y, z, then
/// one bit or the last and the first of a run (`rw9:0` starts with bit 0).
const fn mode(base: u32, other: [u32; 3], differs: bool, pairs: u32, text: &str) -> Mode {
    let text = text.as_bytes();
    let mut fields = [NONE; 77];
    let (mut at, mut count) = (0, 0);
    while at < text.len() {
        let channel = match text[at] {
            b'r' => 0,
            b'g' => 1,
            _ => 2,
        };
        let end = text[at + 1] - b'w';
        at += 2;
        let mut range = [0, 0];
        let mut part = 0;
        while at < text.len() && text[at] != b' ' {
            if text[at] == b':' {
                part = 1;
            } else {
                range[part] = range[part] * 10 + (text[at] - b'0');
            }
            at += 1;
        }
        at += 1;
        let (last, mut bit) = if part == 1 { (range[0], range[1]) } else { (range[0], range[0]) };
        loop {
            fields[count] = channel << 6 | end << 4 | bit;
            count += 1;
            if bit == last {
                break;
            }
            bit = if bit < last { bit + 1 } else { bit - 1 };
        }
    }
    assert!(count as u32 == 3 * base + (2 * pairs - 1) * (other[0] + other[1] + other[2]));
    Mode { base, other, differs, pairs, fields }
}

/// By the block's lowest five bits; the first two modes have only two.
#[rustfmt::skip]
const MODES: [Mode; 14] = [
    mode(10, [5, 5, 5], true, 2, "gy4 by4 bz4 rw9:0 gw9:0 bw9:0 rx4:0 gz4 gy3:0 gx4:0 bz0 gz3:0 bx4:0 bz1 by3:0 ry4:0 bz2 rz4:0 bz3"),
    mode(7, [6, 6, 6], true, 2, "gy5 gz4 gz5 rw6:0 bz0 bz1 by4 gw6:0 by5 bz2 gy4 bw6:0 bz3 bz5 bz4 rx5:0 gy3:0 gx5:0 gz3:0 bx5:0 by3:0 ry5:0 rz5:0"),
    mode(11, [5, 4, 4], true, 2, "rw9:0 gw9:0 bw9:0 rx4:0 rw10 gy3:0 gx3:0 gw10 bz0 gz3:0 bx3:0 bw10 bz1 by3:0 ry4:0 bz2 rz4:0 bz3"),
    mode(11, [4, 5, 4], true, 2, "rw9:0 gw9:0 bw9:0 rx3:0 rw10 gz4 gy3:0 gx4:0 gw10 gz3:0 bx3:0 bw10 bz1 by3:0 ry3:0 bz0 bz2 rz3:0 gy4 bz3"),
    mode(11, [4, 4, 5], true, 2, "rw9:0 gw9:0 bw9:0 rx3:0 rw10 by4 gy3:0 gx3:0 gw10 bz0 gz3:0 bx4:0 bw10 by3:0 ry3:0 bz1 bz2 rz3:0 bz4 bz3"),
    mode(9, [5, 5, 5], true, 2, "rw8:0 by4 gw8:0 gy4 bw8:0 bz4 rx4:0 gz4 gy3:0 gx4:0 bz0 gz3:0 bx4:0 bz1 by3:0 ry4:0 bz2 rz4:0 bz3"),
    mode(8, [6, 5, 5], true, 2, "rw7:0 gz4 by4 gw7:0 bz2 gy4 bw7:0 bz3 bz4 rx5:0 gy3:0 gx4:0 bz0 gz3:0 bx4:0 bz1 by3:0 ry5:0 rz5:0"),
    mode(8, [5, 6, 5], true, 2, "rw7:0 bz0 by4 gw7:0 gy5 gy4 bw7:0 gz5 bz4 rx4:0 gz4 gy3:0 gx5:0 gz3:0 bx4:0 bz1 by3:0 ry4:0 bz2 rz4:0 bz3"),
    mode(8, [5, 5, 6], true, 2, "rw7:0 bz1 by4 gw7:0 by5 gy4 bw7:0 bz5 bz4 rx4:0 gz4 gy3:0 gx4:0 bz0 gz3:0 bx5:0 by3:0 ry4:0 bz2 rz4:0 bz3"),
    mode(6, [6, 6, 6], false, 2, "rw5:0 gz4 bz0 bz1 by4 gw5:0 gy5 by5 bz2 gy4 bw5:0 gz5 bz3 bz5 bz4 rx5:0 gy3:0 gx5:0 gz3:0 bx5:0 by3:0 ry5:0 rz5:0"),
    mode(10, [10, 10, 10], false, 1, "rw9:0 gw9:0 bw9:0 rx9:0 gx9:0 bx9:0"),
    mode(11, [9, 9, 9], true, 1, "rw9:0 gw9:0 bw9:0 rx8:0 rw10 gx8:0 gw10 bx8:0 bw10"),
    mode(12, [8, 8, 8], true, 1, "rw9:0 gw9:0 bw9:0 rx7:0 rw10:11 gx7:0 gw10:11 bx7:0 bw10:11"),
    mode(16, [4, 4, 4], true, 1, "rw9:0 gw9:0 bw9:0 rx3:0 rw10:15 gx3:0 gw10:15 bx3:0 bw10:15"),
];

/// The number whose highest of `bits` bits is its sign.
fn signed(v: i32, bits: u32) -> i32 {
    v << (32 - bits) >> (32 - bits)
}

/// An end's channel in 16 bits, or 15 and a sign.
fn widen(v: i32, bits: u32, sign: bool) -> i32 {
    if sign {
        if bits >= 16 {
            return v;
        }
        let size = match v.abs() {
            0 => 0,
            size if size >= (1 << (bits - 1)) - 1 => 0x7fff,
            size => ((size << 15) + 0x4000) >> (bits - 1),
        };
        if v < 0 { -size } else { size }
    } else {
        match v {
            _ if bits >= 15 => v,
            0 => 0,
            _ if v == (1 << bits) - 1 => 0xffff,
            _ => ((v << 16) + 0x8000) >> bits,
        }
    }
}

/// A block of a mode that does not exist is black.
pub fn decode(v: u128, sign: bool) -> [[u32; 4]; 16] {
    let mut bits = Bits(v);
    let low = bits.take(2);
    let number = match low {
        0 | 1 => low,
        2 => 2 + bits.take(3),
        _ => 10 + bits.take(3),
    };
    let Some(mode) = MODES.get(number as usize) else {
        return [[0, 0, 0, ONE]; 16];
    };
    let mut end = [[0i32; 3]; 4];
    for &field in mode.fields.iter().take_while(|&&field| field != NONE) {
        end[field as usize >> 4 & 3][field as usize >> 6] |= (bits.take(1) as i32) << (field & 15);
    }
    let ends = 2 * mode.pairs as usize;
    for channel in 0..3 {
        let first = if sign { signed(end[0][channel], mode.base) } else { end[0][channel] };
        end[0][channel] = first;
        for e in &mut end[1..ends] {
            if mode.differs {
                let sum = first + signed(e[channel], mode.other[channel]) & (1 << mode.base) - 1;
                e[channel] = if sign { signed(sum, mode.base) } else { sum };
            } else if sign {
                e[channel] = signed(e[channel], mode.other[channel]);
            }
        }
        for e in &mut end[..ends] {
            e[channel] = widen(e[channel], mode.base, sign);
        }
    }
    let (shape, short, width) = match mode.pairs {
        2 => {
            let shape = bits.take(5) as usize;
            (shapes::TWO[shape], shapes::SHORT_TWO[shape], 3)
        }
        _ => (0, 1, 4),
    };
    core::array::from_fn(|i| {
        let w = weight(bits.take(width - (short as u32 >> i & 1)), width);
        let pair = 2 * (shape as usize >> i & 1);
        let color = |channel: usize| {
            let v = (end[pair][channel] * (64 - w) + end[pair + 1][channel] * w + 32) >> 6;
            // Into the range of halves.
            half(match (sign, v < 0) {
                (false, _) => v * 31 >> 6,
                (true, false) => v * 31 >> 5,
                (true, true) => match -v * 31 >> 5 {
                    0 => 0,
                    size => 0x8000 | size,
                },
            } as u32)
        };
        [color(0), color(1), color(2), ONE]
    })
}
