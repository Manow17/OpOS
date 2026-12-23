//! How a voice's channels go into those of a send that was given no matrix.
//!
//! The law was found in what GetOutputMatrix gives on Windows (`matrix/`
//! has the recordings, which the test compares). Speakers stand on a circle;
//! a channel whose speaker the send lacks is panned with constant power
//! between the two next to it, the way round that its place lies. All gains
//! are then divided by the greatest sum of a row and rounded to thousandths.
//! The low frequency channel stays out of this: it goes to its like, or
//! evenly to all, which leaves the others a little less.

use crate::instance::Version;
use alloc::vec;
use alloc::vec::Vec;
use core::f64::consts::FRAC_PI_2;
use opos_rtl::math;

const FRONT_LEFT: u32 = 0x1;
const FRONT_RIGHT: u32 = 0x2;
const CENTRE: u32 = 0x4;
const LOW: u32 = 0x8;
/// 5.1 with the surrounds behind or beside, and the two kinds of 7.1.
const FIVE_BACK: u32 = 0x3F;
const FIVE_SIDE: u32 = 0x60F;
const SEVEN: u32 = 0x63F;
const SEVEN_WIDE: u32 = 0xFF;

/// Where each speaker stands, in the order of the mask's bits: degrees
/// clockwise from the front. The low one stands nowhere, and those above the
/// eleventh are at the ceiling, which nothing is panned to or from.
const PLACES: [Option<i32>; 11] = [Some(-30), Some(30), Some(0), None, Some(-135), Some(135), Some(-15), Some(15), Some(180), Some(-110), Some(110)];

/// The speakers that a number of channels stands for.
pub fn speakers(version: Version, channels: u32) -> u32 {
    match channels {
        1 => CENTRE,
        2 => FRONT_LEFT | FRONT_RIGHT,
        3 => 0xB,
        4 => 0x33,
        5 => 0x3B,
        6 if version == Version::V7 => FIVE_BACK,
        6 => FIVE_SIDE,
        7 => 0x70F,
        8 => SEVEN,
        _ => 0,
    }
}

/// The matrix from `from` channels, for the speakers `mask` (0: the usual
/// ones), into `to` channels: a row for each of `to`.
pub fn default(version: Version, from: u32, mask: u32, to: u32) -> Vec<f32> {
    let (columns, rows) = (from as usize, to as usize);
    let mut gains = vec![0.0; columns * rows];
    let into = speakers(version, to);
    let mask = if mask == 0 { speakers(version, from) } else { mask };
    let surround = |m| m == FIVE_BACK || m == FIVE_SIDE;
    if from > 8 || into == 0 || surround(mask) && surround(into) {
        // More than eight channels, or 5.1 into 5.1 whatever the surrounds
        // are called: one to one.
        gains.iter_mut().step_by(columns + 1).take(columns).for_each(|g| *g = 1.0);
        return gains;
    }
    if version == Version::V9
        && let Some(known) = special(mask, to)
    {
        gains.copy_from_slice(known);
        return gains;
    }
    let bits = |mask: u32| (0..32).filter(move |b| mask >> b & 1 != 0);
    let place = |bit: u32| PLACES.get(bit as usize).copied().flatten();
    // The send's speakers around the circle. Mono is heard from both sides
    // even where there is a centre.
    let mono = mask == CENTRE && to > 1;
    let mut ring: Vec<(i32, usize)> = bits(into).enumerate().filter_map(|(row, bit)| Some((place(bit)?, row))).filter(|p| !(mono && p.0 == 0)).collect();
    ring.sort_unstable();
    let mut exact = vec![0.0f64; columns * rows];
    for (column, at) in bits(mask).enumerate().filter_map(|(column, bit)| Some((column, place(bit)?))) {
        let next = ring.iter().position(|p| p.0 > at).unwrap_or(0);
        let (left, right) = (ring[(next + ring.len() - 1) % ring.len()], ring[next]);
        let (whole, part) = ((right.0 - left.0).rem_euclid(360), (at - left.0).rem_euclid(360));
        if part == 0 || whole == 0 {
            exact[left.1 * columns + column] = 1.0;
        } else {
            let angle = FRAC_PI_2 * f64::from(part) / f64::from(whole);
            exact[left.1 * columns + column] = math::cos(angle).0;
            exact[right.1 * columns + column] = math::sin(angle).0;
        }
    }
    let loudest = exact.chunks(columns).map(|row| row.iter().sum::<f64>()).fold(0.0, f64::max);
    if loudest > 0.0 {
        for (g, e) in gains.iter_mut().zip(&exact) {
            *g = ((e / loudest * 1000.0 + 0.5) as u32) as f32 / 1000.0;
        }
    }
    let Some(low) = bits(mask).position(|b| 1 << b == LOW) else { return gains };
    if let Some(row) = bits(into).position(|b| 1 << b == LOW) {
        gains[row * columns + low] = 1.0;
        return gains;
    }
    // Its share is what one gain would be if all were the same; then all of
    // them make room for it.
    let others = to * (from - 1);
    let share = 1.0 / if others == 0 { to as f32 } else { others as f32 };
    let room = if others == 0 { 1.0 } else { 1.0 + share };
    for row in gains.chunks_mut(columns) {
        row[low] = share;
        row.iter_mut().for_each(|g| *g /= room);
    }
    gains
}

/// Where 2.9 does not follow the law: it does not make 5.1 and 7.1 quieter
/// to fold them.
fn special(mask: u32, to: u32) -> Option<&'static [f32]> {
    const HALF: f32 = 0.707_945_764;
    const FIVE_TO_TWO: [f32; 12] = [1.0, 0.0, HALF, 0.0, HALF, 0.0, 0.0, 1.0, HALF, 0.0, 0.0, HALF];
    const SEVEN_TO_TWO: [f32; 16] = [1.0, 0.0, HALF, 0.0, HALF, 0.0, HALF, 0.0, 0.0, 1.0, HALF, 0.0, 0.0, HALF, 0.0, HALF];
    // The backs by 22.5 degrees to the front, the sides by 25.7 to the other.
    const TURN: (f32, f32, f32) = (0.382_683_43, 0.900_968_85, 0.433_883_73);
    #[rustfmt::skip]
    const SEVEN_TO_FIVE: [f32; 48] = [
        1.0, 0.0, 0.0, 0.0, TURN.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0, 0.0, TURN.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0,
        0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0,
        0.0, 0.0, 0.0, 0.0, 1.0, 0.0, TURN.1, TURN.2,
        0.0, 0.0, 0.0, 0.0, 0.0, 1.0, TURN.2, TURN.1,
    ];
    match (mask, to) {
        (FIVE_BACK | FIVE_SIDE, 2) => Some(&FIVE_TO_TWO),
        (SEVEN | SEVEN_WIDE, 2) => Some(&SEVEN_TO_TWO),
        (SEVEN | SEVEN_WIDE, 6) => Some(&SEVEN_TO_FIVE),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
