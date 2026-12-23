//! Known sounds found in recordings.

use super::spectrum::{Complex, Fft, times};
use alloc::vec::Vec;
use opos_rtl::math;

/// Where [`locate`] recognised a sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    /// The sample it begins at.
    pub start: usize,
    /// How alike the two are there, whatever the volume: 1 for the same
    /// sound alone, 0.7 with another as strong over it. Strangers get about
    /// 5 / sqrt(needle's samples).
    pub score: f64,
    /// How loud it is there, as a factor of the needle.
    pub gain: f64,
}

/// Where `sound` begins in `recording` and how alike they are there (0 to
/// 1): [`locate`] without the volume.
pub fn find(sound: &[f32], recording: &[f32]) -> Option<(usize, f32)> {
    locate(sound, recording).map(|found| (found.start, found.score as f32))
}

/// Finds a sound at any volume and under other sounds: the place where the
/// normalised correlation is highest. All of the needle must lie in the
/// haystack, the right way up. `None` if it is longer, silent or nowhere.
/// A sound that repeats itself (a steady tone) fits in many places nearly as
/// well, so under strong noise a smooth one may be taken a period off.
pub fn locate(needle: &[f32], haystack: &[f32]) -> Option<Found> {
    let count = needle.len();
    let power: f64 = needle.iter().map(|&x| square(x)).sum();
    if power <= 0.0 || count > haystack.len() {
        return None;
    }
    // Blocks that overlap by the needle's length, two at a time: one as the
    // real and one as the imaginary part.
    let size = (4 * count)
        .max(8192)
        .min(haystack.len().max(2))
        .next_power_of_two();
    let (step, last) = (size - count + 1, haystack.len() - count);
    let fft = Fft::new(size);
    let mut pattern = alloc::vec![(0.0, 0.0); size];
    for (to, &x) in pattern.iter_mut().zip(needle) {
        to.0 = number(x);
    }
    fft.forward(&mut pattern);
    let mut data: Vec<Complex> = alloc::vec![(0.0, 0.0); size];
    // The score's square times the needle's power, and the place.
    let mut best = (0.0, None);
    for start in (0..=last).step_by(2 * step) {
        let sample = |i: usize| haystack.get(i).map_or(0.0, |&x| number(x));
        for (i, to) in data.iter_mut().enumerate() {
            *to = (sample(start + i), sample(start + step + i));
        }
        fft.forward(&mut data);
        for (x, p) in data.iter_mut().zip(&pattern) {
            *x = times(*x, (p.0, -p.1));
        }
        fft.inverse(&mut data);
        // A window with less power than this is silence and rounding.
        let both = &haystack[start..haystack.len().min(start + step + size)];
        let least = 1e-9 * both.iter().map(|&x| square(x)).sum::<f64>();
        for (start, second) in [(start, false), (start + step, true)] {
            if start > last {
                break;
            }
            let block = &haystack[start..haystack.len().min(start + size)];
            let mut around: f64 = block[..count].iter().map(|&x| square(x)).sum();
            for (i, x) in data[..step.min(last - start + 1)].iter().enumerate() {
                let likeness = if second { x.1 } else { x.0 } / size as f64;
                if likeness > 0.0 && around > least && likeness * likeness > best.0 * around {
                    best = (likeness * likeness / around, Some(start + i));
                }
                around += block.get(i + count).map_or(0.0, |&x| square(x)) - square(block[i]);
            }
        }
    }
    let start = best.1?;
    let (mut product, mut around) = (0.0, 0.0);
    for (&x, &y) in needle.iter().zip(&haystack[start..]) {
        product += number(x) * number(y);
        around += square(y);
    }
    let score = product / math::sqrt(power * around).0;
    (score > 0.0).then_some(Found {
        start,
        score,
        gain: product / power,
    })
}

fn number(x: f32) -> f64 {
    if x.is_finite() { f64::from(x) } else { 0.0 }
}

fn square(x: f32) -> f64 {
    number(x) * number(x)
}

/// The first frame from which the haystack has exactly the needle's samples
/// (both interleaved, whole frames). `None` for an empty needle too. Knuth,
/// Morris and Pratt's method: linear, whatever the samples.
pub fn find_exact(needle: &[i16], haystack: &[i16], channels: usize) -> Option<usize> {
    if needle.is_empty() || channels == 0 {
        return None;
    }
    // For each length matched, how much of it still is when the next sample
    // does not fit.
    let mut shorter = alloc::vec![0; needle.len()];
    let advance = |shorter: &[usize], mut matched: usize, x: i16| {
        while matched > 0 && (matched == needle.len() || needle[matched] != x) {
            matched = shorter[matched - 1];
        }
        matched + usize::from(needle[matched] == x)
    };
    for i in 1..needle.len() {
        shorter[i] = advance(&shorter, shorter[i - 1], needle[i]);
    }
    let mut matched = 0;
    for (i, &x) in haystack.iter().enumerate() {
        matched = advance(&shorter, matched, x);
        if matched == needle.len() && (i + 1 - matched) % channels == 0 {
            return Some((i + 1 - matched) / channels);
        }
    }
    None
}

/// A run of frames that a recording has exactly as expected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// Its first frame in what was expected.
    pub expected: usize,
    /// Its first frame in the recording.
    pub found: usize,
    pub frames: usize,
}

impl Piece {
    /// What lies between this piece and the next: how many expected frames
    /// were left out (negative: played again), and how many frames of the
    /// recording are something else, such as silence. A stall gives (0, n),
    /// a loss (n, 0), n damaged frames (n, n).
    pub fn gap(&self, next: &Piece) -> (isize, usize) {
        let missing = next.expected as isize - (self.expected + self.frames) as isize;
        (missing, next.found.saturating_sub(self.found + self.frames))
    }
}

/// Explains a recording of known samples (both interleaved; a part of a
/// frame at the end is ignored): the runs it has of the expected frames, in
/// the recording's order. One piece of full length means nothing is wrong.
///
/// Made for [`super::noise`], in which every few frames are
/// unique; of samples that repeat, a run may be taken for an earlier one.
/// Every run of 7 frames is found, some of 4 to 6, none shorter. A run is
/// made as long as it fits, so a gap's edge can be off by a frame if the
/// frame there happens to be the expected one (1 in 65536 with one channel).
pub fn compare(expected: &[i16], found: &[i16], channels: usize) -> Vec<Piece> {
    let mut pieces: Vec<Piece> = Vec::new();
    if channels == 0 {
        return pieces;
    }
    let window = WINDOW * channels;
    let windows = Windows::new(expected, window);
    let same = |e: usize, f: usize| {
        let frame = expected.get(e * channels..(e + 1) * channels);
        frame.is_some() && frame == found.get(f * channels..(f + 1) * channels)
    };
    let mut at = 0;
    while at + WINDOW <= found.len() / channels {
        let end = pieces
            .last()
            .map_or((0, 0), |p| (p.expected + p.frames, p.found + p.frames));
        // Where it would be had the recording just gone on, or anywhere.
        let on = end.0 + (at - end.1);
        let start = if (0..WINDOW).all(|i| same(on + i, at + i)) {
            on
        } else if let Some(i) = windows.find(&found[at * channels..][..window]) {
            i * WINDOW
        } else {
            at += 1;
            continue;
        };
        let back = (1..=start.min(at - end.1))
            .take_while(|i| same(start - i, at - i))
            .count();
        let more = (WINDOW..).take_while(|i| same(start + i, at + i)).count();
        pieces.push(Piece {
            expected: start - back,
            found: at - back,
            frames: back + WINDOW + more,
        });
        at += WINDOW + more;
    }
    pieces
}

/// The frames that [`compare`] looks up at once.
const WINDOW: usize = 4;

/// A hash table of the windows of samples, one after another.
struct Windows<'a> {
    samples: &'a [i16],
    /// Samples a window.
    size: usize,
    /// A window's number + 1, or 0; a power of two of them, half unused.
    slots: Vec<u32>,
}

impl<'a> Windows<'a> {
    fn new(samples: &'a [i16], size: usize) -> Windows<'a> {
        let slots = (samples.len() / size * 2 + 2).next_power_of_two();
        let mut windows = Windows {
            samples,
            size,
            slots: alloc::vec![0; slots],
        };
        for (i, window) in samples.chunks_exact(size).enumerate() {
            // Silence is no landmark. Of the same windows the first counts.
            if window.iter().any(|&x| x != window[0]) {
                let slot = windows.slot(window);
                if windows.slots[slot] == 0 {
                    windows.slots[slot] = i as u32 + 1;
                }
            }
        }
        windows
    }

    /// The slot that has the window, or the free one it would go to.
    fn slot(&self, window: &[i16]) -> usize {
        let mix = |h: u64, &x: &i16| {
            (h ^ u64::from(x as u16))
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .rotate_left(29)
        };
        let mut slot = window.iter().fold(0, mix) as usize;
        loop {
            slot &= self.slots.len() - 1;
            match self.slots[slot] {
                0 => return slot,
                i if self.samples[(i as usize - 1) * self.size..][..self.size] == *window => {
                    return slot;
                }
                _ => slot += 1,
            }
        }
    }

    fn find(&self, window: &[i16]) -> Option<usize> {
        (self.slots[self.slot(window)] as usize).checked_sub(1)
    }
}
