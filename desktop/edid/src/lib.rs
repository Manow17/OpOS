//! `opos-edid`: the sizes a screen offers, read from its EDID (VESA's
//! E-EDID standard, release A).
//!
//! An EDID is a base block of 128 bytes and up to 255 extension blocks of
//! the same size; the bytes of each block sum to 0. Read are:
//!
//! * the base block's detailed timings, standard timings and established
//!   timings, and the two display descriptors that hold more of them
//!   (standard timings, CVT codes);
//! * CTA-861 extensions: the detailed timings and the common video codes;
//! * DisplayID extensions: detailed timings of types I and VII (the only
//!   place for a screen wider than 4095 pixels).
//!
//! The bytes come from a device and may say anything. A block whose sum is
//! wrong or that ends early is passed over, and with it, if it is the base
//! block, everything; so is each entry that makes no sense. Interlaced
//! modes are left out: nothing in OpOS shows them.

#![no_std]

extern crate alloc;

use alloc::vec::Vec;

type Mode = (u32, u32, u32);

const BLOCK: usize = 128;
const HEADER: [u8; 8] = [0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00];
/// Blocks looked at (what virtio-gpu's reply holds).
const MAX_BLOCKS: usize = 8;
const DETAILED: usize = 18;

const CTA: u8 = 0x02;
const DISPLAY_ID: u8 = 0x70;

/// The established timings, from bit 7 of byte 35 on (0: interlaced).
const ESTABLISHED: [Mode; 17] = [
    (720, 400, 70_000),
    (720, 400, 88_000),
    (640, 480, 60_000),
    (640, 480, 67_000),
    (640, 480, 72_000),
    (640, 480, 75_000),
    (800, 600, 56_000),
    (800, 600, 60_000),
    (800, 600, 72_000),
    (800, 600, 75_000),
    (832, 624, 75_000),
    (0, 0, 0),
    (1024, 768, 60_000),
    (1024, 768, 70_000),
    (1024, 768, 75_000),
    (1280, 1024, 75_000),
    (1152, 870, 75_000),
];

/// The size and rate behind the video codes screens commonly name.
fn video_code(code: u8) -> Option<Mode> {
    Some(match code {
        1 => (640, 480, 60_000),
        4 => (1280, 720, 60_000),
        16 => (1920, 1080, 60_000),
        19 => (1280, 720, 50_000),
        31 => (1920, 1080, 50_000),
        32 => (1920, 1080, 24_000),
        33 => (1920, 1080, 25_000),
        34 => (1920, 1080, 30_000),
        47 => (1280, 720, 120_000),
        63 => (1920, 1080, 120_000),
        95 => (3840, 2160, 30_000),
        96 => (3840, 2160, 50_000),
        97 => (3840, 2160, 60_000),
        _ => return None,
    })
}

/// The modes found, each once.
#[derive(Default)]
struct Modes(Vec<Mode>);

impl Modes {
    fn add(&mut self, m: Mode) {
        let sane = (320..=16384).contains(&m.0) && (200..=16384).contains(&m.1) && (10_000..=1_000_000).contains(&m.2);
        if sane && !self.0.contains(&m) {
            self.0.push(m);
        }
    }

    /// A mode from its pixel clock and its lines with their blanking.
    fn timed(&mut self, clock_hz: u64, [w, w_blank]: [u32; 2], [h, h_blank]: [u32; 2]) {
        let total = u64::from(w + w_blank) * u64::from(h + h_blank);
        if let Some(mhz) = (clock_hz * 1000 + total / 2).checked_div(total) {
            self.add((w, h, u32::try_from(mhz).unwrap_or(u32::MAX)));
        }
    }

    /// A detailed timing of the base block's kind (a pixel clock of 0
    /// makes it a display descriptor).
    fn detailed(&mut self, d: &[u8; DETAILED]) {
        let clock = u64::from(u16::from_le_bytes([d[0], d[1]])) * 10_000;
        let pair = |lo: u8, blank: u8, high: u8| [u32::from(lo) | u32::from(high & 0xF0) << 4, u32::from(blank) | u32::from(high & 0x0F) << 8];
        if clock != 0 && d[17] & 0x80 == 0 {
            self.timed(clock, pair(d[2], d[3], d[4]), pair(d[5], d[6], d[7]));
        }
    }

    /// Two bytes: the width, and the aspect ratio with the rate.
    fn standard(&mut self, s: [u8; 2]) {
        if s[0] == 0 || s == [1, 1] {
            return;
        }
        let w = (u32::from(s[0]) + 31) * 8;
        let h = match s[1] >> 6 {
            0 => w * 10 / 16,
            1 => w * 3 / 4,
            2 => w * 4 / 5,
            _ => w * 9 / 16,
        };
        self.add((w, h, (u32::from(s[1] & 0x3F) + 60) * 1000));
    }

    /// Three bytes: the lines, the aspect ratio and a bit for each rate.
    fn cvt(&mut self, c: &[u8]) {
        let h = ((u32::from(c[0]) | u32::from(c[1] & 0xF0) << 4) + 1) * 2;
        let (x, y) = [(4, 3), (16, 9), (16, 10), (15, 9)][usize::from(c[1] >> 2 & 3)];
        let w = h * x / y / 8 * 8;
        for (bit, hz) in [(3, 60), (0, 60), (4, 50), (2, 75), (1, 85)] {
            if c[2] & 1 << bit != 0 {
                self.add((w, h, hz * 1000));
            }
        }
    }

    fn descriptor(&mut self, d: &[u8; DETAILED]) {
        match (d[0], d[1], d[3]) {
            (0, 0, 0xFA) => d[5..17].chunks_exact(2).for_each(|s| self.standard([s[0], s[1]])),
            (0, 0, 0xF8) => d[6..18].chunks_exact(3).filter(|c| c.iter().any(|&b| b != 0)).for_each(|c| self.cvt(c)),
            _ => {}
        }
    }

    fn base(&mut self, b: &[u8]) {
        let entries = || b[54..126].as_chunks::<DETAILED>().0;
        // The first detailed timing is the preferred mode.
        entries().iter().for_each(|d| self.detailed(d));
        entries().iter().for_each(|d| self.descriptor(d));
        b[38..54].chunks_exact(2).for_each(|s| self.standard([s[0], s[1]]));
        for (i, &m) in ESTABLISHED.iter().enumerate() {
            if b[35 + i / 8] & 0x80 >> (i % 8) != 0 {
                self.add(m);
            }
        }
    }

    fn cta(&mut self, b: &[u8]) {
        // Where the detailed timings start (0: there is nothing at all);
        // the data blocks lie before them.
        let start = usize::from(b[2]);
        if !(4..BLOCK - 1).contains(&start) {
            return;
        }
        let (mut data, timings) = b[4..BLOCK - 1].split_at(start - 4);
        timings.as_chunks::<DETAILED>().0.iter().take_while(|d| d[..2] != [0, 0]).for_each(|d| self.detailed(d));
        while let [head, rest @ ..] = data {
            let Some((block, next)) = rest.split_at_checked(usize::from(head & 0x1F)) else { return };
            if head >> 5 == 2 {
                // Up to 192, bit 7 only marks the native ones.
                let code = |v: u8| if (129..=192).contains(&v) { v & 0x7F } else { v };
                block.iter().filter_map(|&v| video_code(code(v))).for_each(|m| self.add(m));
            }
            data = next;
        }
    }

    fn display_id(&mut self, b: &[u8]) {
        // A section: version, length, two bytes, then data blocks (tag,
        // revision, length).
        let Some(mut data) = b[5..BLOCK - 1].get(..usize::from(b[2])) else { return };
        while let [tag, _, len, rest @ ..] = data {
            let Some((block, next)) = rest.split_at_checked(usize::from(*len)) else { return };
            // The pixel clock's unit.
            let unit = match tag {
                0x03 => 10_000,
                0x22 => 1_000,
                _ => 0,
            };
            if unit != 0 {
                for t in block.as_chunks::<20>().0.iter().filter(|t| t[3] & 0x10 == 0) {
                    let clock = u64::from(u32::from_le_bytes([t[0], t[1], t[2], 0])) + 1;
                    let at = |i: usize| u32::from(u16::from_le_bytes([t[i], t[i + 1]])) + 1;
                    self.timed(clock * unit, [at(4), at(6)], [at(12), at(14)]);
                }
            }
            data = next;
        }
    }
}

/// Width, height and refresh rate in mHz of each mode, the preferred one
/// first. Damaged bytes give what can be read of them.
pub fn edid_modes(edid: &[u8]) -> Vec<(u32, u32, u32)> {
    let mut modes = Modes::default();
    let whole = |b: &&[u8]| b.iter().fold(0u8, |sum, &v| sum.wrapping_add(v)) == 0;
    let mut blocks = edid.chunks_exact(BLOCK).take(MAX_BLOCKS);
    let Some(base) = blocks.next().filter(|b| b.starts_with(&HEADER)).filter(whole) else { return modes.0 };
    modes.base(base);
    for b in blocks.take(usize::from(base[126])).filter(whole) {
        match b[0] {
            CTA => modes.cta(b),
            DISPLAY_ID => modes.display_id(b),
            _ => {}
        }
    }
    modes.0
}

#[cfg(test)]
mod tests;
