//! From a factor to the places where it cuts a line of length 1.

use opos_gputypes::shader::Partition;

/// 1 in fixed point.
pub const ONE: u32 = 1 << 16;
/// The most pieces of a line.
pub const MOST: usize = 64;

/// A factor in fixed point, within the limits of its partition.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Factor(u32);

impl Factor {
    pub const ONE: Factor = Factor(ONE);

    /// What is no number counts as the least.
    pub fn new(partition: Partition, factor: f32) -> Factor {
        let (least, most) = match partition {
            Partition::Whole | Partition::Pow2 => (1.0, 64.0),
            Partition::Odd => (1.0, 63.0),
            Partition::Even => (2.0, 64.0),
        };
        let factor = if factor > least { factor.min(most) } else { least };
        // A power of two is the hull shader's own affair: WARP only rounds up.
        if matches!(partition, Partition::Whole | Partition::Pow2) {
            let below = factor as u32;
            return Factor((below + u32::from(below as f32 != factor)) * ONE);
        }
        // To the nearest, halves to the even one. Every step is exact.
        let scaled = factor * ONE as f32;
        let below = scaled as u32;
        let rest = scaled - below as f32;
        Factor(below + u32::from(rest > 0.5 || (rest == 0.5 && below % 2 == 1)))
    }

    /// The inside of a patch of which any factor is above 1: it has a middle,
    /// even where that has no width.
    pub fn with_middle(self, partition: Partition) -> Factor {
        self.max(Factor(if partition == Partition::Odd { ONE + 1 } else { 2 * ONE }))
    }
}

/// The places from 0 to 1, both among them, in rising order.
pub struct Places {
    at: [u32; MOST + 1],
    pieces: usize,
}

impl Places {
    /// The places of a whole number of pieces lie evenly. Between two such
    /// numbers each half of the line has one place more than the lower one: one
    /// place has split in two (`split`), and all are on their way from
    /// where the lower number has them to where the higher one does.
    pub fn new(partition: Partition, Factor(factor): Factor) -> Places {
        let whole = factor.div_ceil(ONE);
        let (pieces, least) = match partition {
            Partition::Whole | Partition::Pow2 => (whole, whole),
            Partition::Odd => (whole | 1, 1),
            Partition::Even => (whole + whole % 2, 2),
        };
        let before = if pieces > least { pieces - 2 } else { pieces };
        // How far on the way, from 0 to ONE.
        let way = if pieces > before { (factor - before * ONE).div_ceil(2) } else { 0 };
        let (from, to) = (piece(before), piece(pieces));
        let split = if pieces > before { split(before / 2) } else { pieces };

        let mut at = [0; MOST + 1];
        for low in 0..pieces.div_ceil(2) {
            let old = if low > split { low - 1 } else { low };
            let place = u64::from(old * from) * u64::from(ONE - way) + u64::from(low * to) * u64::from(way);
            let place = ((place + u64::from(ONE / 2)) / u64::from(ONE)) as u32;
            at[low as usize] = place;
            at[(pieces - low) as usize] = ONE - place;
        }
        if pieces % 2 == 0 {
            at[pieces as usize / 2] = ONE / 2;
        }
        Places { at, pieces: pieces as usize }
    }

    pub fn pieces(&self) -> usize {
        self.pieces
    }

    pub fn all(&self) -> &[u32] {
        &self.at[..=self.pieces]
    }

    /// Those of the frame number `depth` from the border.
    pub fn within(&self, depth: usize) -> &[u32] {
        &self.at[depth..=self.pieces - depth]
    }
}

/// The length of one of `pieces` pieces, rounded.
fn piece(pieces: u32) -> u32 {
    (ONE + pieces / 2) / pieces
}

/// Which place of a half splits when the half grows from `pieces` pieces to one
/// more. Between two powers of two it is every second one, from the end inwards.
pub const fn split(pieces: u32) -> u32 {
    if pieces == 0 { 0 } else { 2 * (pieces - (1 << pieces.ilog2())) + 1 }
}
