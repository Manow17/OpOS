//! Bytes against the documents' tables: vectors are written out by hand
//! from the tables, not made by the crate's own writers.

mod gip;
mod xusb;

use crate::{State, button};

/// xorshift64*: the tests' own numbers, the same in every run.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| (self.next() >> 32) as u8).collect()
    }

    /// Any state, often at an axis's ends.
    pub fn state(&mut self) -> State {
        let mut axis = || match self.next() >> 61 {
            0 => i16::MIN,
            1 => i16::MAX,
            2 => 0,
            _ => (self.next() >> 40) as i16,
        };
        let (left_x, left_y, right_x, right_y) = (axis(), axis(), axis(), axis());
        let r = self.next();
        State {
            buttons: (r >> 8) as u16 & button::ALL,
            left_trigger: (r >> 24) as u8,
            right_trigger: (r >> 32) as u8,
            left_x,
            left_y,
            right_x,
            right_y,
        }
    }
}
