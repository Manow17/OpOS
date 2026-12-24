//! What the pipeline counts of its own work, out of the commands alone: right
//! for lists, strips and points of which nothing lies outside the view.

use super::stream::{PRIMITIVE, Stream, Told, WALKER};

const VERTICES: u32 = 0x2310;
const PRIMITIVES: u32 = 0x2318;
const VERTEX_SHADERS: u32 = 0x2320;
const CLIPPED: u32 = 0x2338;
const LEFT: u32 = 0x2340;
const COMPUTE: u32 = 0x2290;

/// Which stages count at the moment, and what they are given.
#[derive(Default)]
pub struct Counts {
    fetch: bool,
    vertex: bool,
    clip: bool,
    topology: u32,
}

impl Counts {
    /// Takes in a command that runs, a draw with its numbers in it.
    pub fn see(&mut self, front: &mut Stream, told: &Told) {
        let w = &told.words;
        match told.code() {
            0x680b => self.fetch = w[0] & 1 != 0,
            0x784b => self.topology = w[1] & 0x3f,
            0x7810 => self.vertex = w[7] >> 10 & 1 != 0,
            0x7812 => self.clip = w[1] >> 10 & 1 != 0,
            PRIMITIVE => {
                let each = u64::from(match self.topology {
                    1 => w[2],
                    4 => w[2] / 3,
                    5 => w[2].saturating_sub(2),
                    // Lines and fans: no scene counts them.
                    _ => 0,
                });
                let (vertices, primitives) = (u64::from(w[2]) * u64::from(w[4]), each * u64::from(w[4]));
                for (counts, register, by) in [
                    (self.fetch, VERTICES, vertices),
                    (self.fetch, PRIMITIVES, primitives),
                    (self.vertex, VERTEX_SHADERS, vertices),
                    (self.clip, CLIPPED, primitives),
                    (self.clip, LEFT, primitives),
                ] {
                    front.add(register, if counts { by } else { 0 });
                }
            }
            WALKER => {
                let groups: u64 = [7, 10, 12].iter().map(|&i| u64::from(w[i])).product();
                let [wide, high, deep] = [0, 8, 16].map(|at| w[4] >> at & 0x3f);
                // The last thread of a row has fewer lanes.
                let lanes = 8 << (w[4] >> 30);
                let row = wide * lanes + (0..lanes).filter(|lane| w[13] >> lane & 1 != 0).count() as u32;
                front.add(COMPUTE, groups * u64::from(row * (high + 1) * (deep + 1)));
            }
            _ => {}
        }
    }
}
