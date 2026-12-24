//! Where in its triangle a pixel is, at any place in the pixel: the weights
//! of the second and the third corner.

use super::target::SLOTS;
use super::{Message, Seat};
use opos_gputypes::Error;

/// The pixels of a thread, in quads of four slots.
#[derive(Clone)]
pub struct Pixels {
    /// The weights at each pixel's centre, linear on the screen.
    pub linear: [[f32; SLOTS]; 2],
    /// The same with perspective.
    pub perspective: [[f32; SLOTS]; 2],
    /// 1/w at each centre.
    pub over_w: [f32; SLOTS],
    /// The samples covered.
    pub coverage: [u32; SLOTS],
    /// The samples' places from the centre in pixels.
    pub samples: [[f32; 2]; 8],
    pub count: u32,
}

impl Default for Pixels {
    fn default() -> Pixels {
        Pixels { linear: [[0.0; SLOTS]; 2], perspective: [[0.0; SLOTS]; 2], over_w: [1.0; SLOTS], coverage: [1; SLOTS], samples: [[0.0; 2]; 8], count: 1 }
    }
}

/// What is linear on the screen, from its values at a quad's centres.
pub fn moved(row: &[f32; SLOTS], slot: usize, [x, y]: [f32; 2]) -> f32 {
    let quad = &row[slot & !3..][..4];
    row[slot] + (quad[1] - quad[0]) * x + (quad[2] - quad[0]) * y
}

impl Pixels {
    /// The weights at a place, `offset` pixels from the slot's centre.
    pub fn at(&self, slot: usize, perspective: bool, offset: [f32; 2]) -> [f32; 2] {
        let rows = if perspective { &self.perspective } else { &self.linear };
        if offset == [0.0; 2] {
            return [rows[0][slot], rows[1][slot]];
        }
        if !perspective {
            return [moved(&rows[0], slot, offset), moved(&rows[1], slot, offset)];
        }
        // With perspective it is the weight over w that is linear.
        let w = 1.0 / moved(&self.over_w, slot, offset);
        [0, 1].map(|n| {
            let over: [f32; SLOTS] = core::array::from_fn(|s| rows[n][s] * self.over_w[s]);
            moved(&over, slot, offset) * w
        })
    }

    pub fn sample(&self, n: u32) -> [f32; 2] {
        self.samples.get(n as usize).copied().filter(|_| n < self.count).unwrap_or([0.0; 2])
    }

    /// The centre if all of the pixel is covered, else its first sample that is.
    pub fn centroid(&self, slot: usize) -> [f32; 2] {
        let covered = self.coverage[slot];
        if covered == 0 || covered == (1 << self.count) - 1 { [0.0; 2] } else { self.sample(covered.trailing_zeros()) }
    }
}

pub fn interpolate(m: &mut Message, seat: &mut Seat) -> Result<(), Error> {
    let pixels = seat.pixels.ok_or(Error::Invalid("a place in a pixel from a thread that has none"))?;
    if m.header() {
        return Err(Error::Invalid("a place in a pixel and a header"));
    }
    let wide = 1 + m.bits(16, 16) as usize;
    let kind = m.bits(13, 12);
    // A message has at least one register, asked for or not.
    m.expect(if kind == 3 { 2 * wide } else { 1 }, 2 * wide)?;
    // Sixteenths of a pixel, four bits with a sign.
    let part = |v: u32| ((v << 28) as i32 >> 28) as f32 / 16.0;
    for slot in m.slots().filter(|s| *s < 8 * wide) {
        let offset = match kind {
            0 => [part(m.bits(3, 0)), part(m.bits(7, 4))],
            1 => pixels.sample(m.bits(7, 4)),
            2 => pixels.centroid(slot),
            _ => [part(m.word(slot)), part(m.word(wide * 8 + slot))],
        };
        let weights = pixels.at(slot, m.bits(14, 14) == 0, offset);
        for (n, weight) in weights.iter().enumerate() {
            m.give_word((slot / 8 * 2 + n) * 8 + slot % 8, weight.to_bits());
        }
    }
    Ok(())
}
