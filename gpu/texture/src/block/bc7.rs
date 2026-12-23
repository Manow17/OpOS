//! BC7: eight modes of one to three pairs of colours, some with alpha's
//! indices apart.

use super::{Bits, shapes, weight};

struct Mode {
    pairs: u32,
    shape: u32,    // bits of the shape's number
    rotation: u32, // bits that swap alpha with a colour
    choice: u32,   // bits that swap the two sets of indices
    color: u32,    // bits of a colour's channel
    alpha: u32,
    own: bool,    // a last bit for each end
    shared: bool, // a last bit for each pair
    index: u32,
    second: u32, // bits of alpha's own indices
}

const fn mode(pairs: u32, shape: u32, swaps: [u32; 2], channels: [u32; 2], last: [bool; 2], index: [u32; 2]) -> Mode {
    let ([rotation, choice], [color, alpha], [own, shared], [index, second]) = (swaps, channels, last, index);
    Mode { pairs, shape, rotation, choice, color, alpha, own, shared, index, second }
}

const MODES: [Mode; 8] = [
    mode(3, 4, [0, 0], [4, 0], [true, false], [3, 0]),
    mode(2, 6, [0, 0], [6, 0], [false, true], [3, 0]),
    mode(3, 6, [0, 0], [5, 0], [false, false], [2, 0]),
    mode(2, 6, [0, 0], [7, 0], [true, false], [2, 0]),
    mode(1, 0, [2, 1], [5, 6], [false, false], [2, 3]),
    mode(1, 0, [2, 0], [7, 8], [false, false], [2, 2]),
    mode(1, 0, [0, 0], [7, 7], [true, false], [4, 0]),
    mode(2, 6, [0, 0], [5, 5], [true, false], [2, 0]),
];

/// The texels in 0 to 255. A block without a mode is all zeros.
pub fn decode(v: u128) -> [[u32; 4]; 16] {
    let mut bits = Bits(v);
    let number = (v as u32).trailing_zeros();
    let Some(mode) = MODES.get(number as usize) else {
        return [[0; 4]; 16];
    };
    bits.take(number + 1);
    let shape = bits.take(mode.shape) as usize;
    let rotation = bits.take(mode.rotation) as usize;
    let swapped = bits.take(mode.choice) == 1;

    // Two ends for each pair: red of all, green of all, and so on.
    let ends = 2 * mode.pairs as usize;
    let mut end = [[255; 4]; 6];
    let mut width = [mode.color, mode.color, mode.color, mode.alpha];
    for channel in 0..4 {
        if width[channel] != 0 {
            end[..ends].iter_mut().for_each(|e| e[channel] = bits.take(width[channel]));
        }
    }
    if mode.own || mode.shared {
        let mut last = 0;
        for (i, e) in end[..ends].iter_mut().enumerate() {
            if mode.own || i % 2 == 0 {
                last = bits.take(1);
            }
            (0..4).filter(|&c| width[c] != 0).for_each(|c| e[c] = e[c] << 1 | last);
        }
        width = width.map(|w| if w != 0 { w + 1 } else { 0 });
    }
    for e in &mut end[..ends] {
        for (channel, width) in e.iter_mut().zip(width).filter(|(_, width)| *width != 0) {
            // The highest bits again below the lowest.
            *channel = *channel << (8 - width) | *channel << (8 - width) >> width;
        }
    }

    let (pairs, short) = match mode.pairs {
        1 => (0, 1),
        2 => ((0..16).fold(0, |v, i| v | (shapes::TWO[shape] as u32 >> i & 1) << (2 * i)), shapes::SHORT_TWO[shape]),
        _ => (shapes::THREE[shape], shapes::SHORT_THREE[shape]),
    };
    let mut indices = |width: u32, short: u16| -> [u32; 16] {
        core::array::from_fn(|i| bits.take(width - (short as u32 >> i & 1)))
    };
    let first = indices(mode.index, short);
    let second = if mode.second != 0 { indices(mode.second, 1) } else { first };
    let mut color = (first, mode.index);
    let mut alpha = (second, if mode.second != 0 { mode.second } else { mode.index });
    if swapped {
        core::mem::swap(&mut color, &mut alpha);
    }
    core::array::from_fn(|i| {
        let pair = (pairs >> (2 * i) & 3) as usize;
        let (a, b) = (end[2 * pair], end[2 * pair + 1]);
        let mut texel = core::array::from_fn(|channel| {
            let (indices, bits) = if channel == 3 { &alpha } else { &color };
            let w = weight(indices[i], *bits) as u32;
            (a[channel] * (64 - w) + b[channel] * w + 32) >> 6
        });
        if rotation != 0 {
            texel.swap(3, rotation - 1);
        }
        texel
    })
}
