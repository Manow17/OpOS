//! The volume meter: the highest and the root mean square level of each
//! channel in one pass. The same to the last bit as Windows's (1 to 9
//! channels, 1 to 500 frames of noise, NaNs, infinities and denormals).

use super::sqrt;

/// What one channel had in a pass.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Level {
    pub peak: f32,
    pub rms: f32,
}

/// The levels of one of the interleaved `channels` of `samples`. The mean
/// is over `frames`, what the meter was locked for, not over what the pass
/// has: 100 of 480 frames of 0.75 are 0.342. Both levels are roots of
/// squares, so 2e19 is already infinite; without a frame the peak is NaN.
pub fn level(samples: impl Iterator<Item = f32>, frames: u32) -> Level {
    let (mut highest, mut sum) = (-1.0f32, 0.0f32);
    for x in samples {
        let square = x * x;
        if square > highest {
            highest = square;
        }
        sum += square;
    }
    Level { peak: sqrt(highest), rms: sqrt(sum / frames as f32) }
}
