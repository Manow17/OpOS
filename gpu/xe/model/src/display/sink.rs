//! The screen at the other end of the AUX channel: requests and replies are
//! DisplayPort's, the description is E-EDID's (both VESA's).

/// Whole lines and columns, with the blanks, of a mode with little blank.
pub fn totals(width: u32, height: u32) -> (u32, u32) {
    (width + 160, height + (height / 25).max(20))
}

#[derive(Clone, Copy, Default)]
pub struct Reply {
    pub bytes: [u8; 20],
    pub size: usize,
}

/// Where the description is read next.
#[derive(Default)]
pub struct Sink {
    at: usize,
}

const NATIVE: u8 = 8;
const READ: u8 = 1;
/// An address nobody has, for a transfer over the old two wires.
const NOBODY: u8 = 4 << 4;

impl Sink {
    /// `None`: this is no request, and nothing comes back.
    pub fn answer(&mut self, message: &[u8], (width, height): (u32, u32)) -> Option<Reply> {
        let [head, high, low, rest @ ..] = message else { return None };
        let (command, address) = (head >> 4, (*head as usize & 0xF) << 16 | (*high as usize) << 8 | *low as usize);
        let length = rest.first().map_or(0, |n| *n as usize + 1);
        let data = rest.get(1..).unwrap_or(&[]);
        let reading = command & READ != 0;
        if length > 16 || (reading && !data.is_empty()) || (!reading && data.len() != length) {
            return None;
        }
        let mut reply = Reply { size: 1, ..Reply::default() };
        if command & NATIVE == 0 && address != 0x50 {
            reply.bytes[0] = NOBODY;
        } else if reading {
            let edid = edid(width, height);
            for i in 0..length {
                reply.bytes[1 + i] = if command & NATIVE != 0 {
                    register(address + i)
                } else {
                    self.at += 1;
                    edid[(self.at - 1) % 128]
                };
            }
            reply.size = 1 + length;
        } else if command & NATIVE == 0 {
            if let Some(first) = data.first() {
                self.at = *first as usize;
            }
        }
        Some(reply)
    }
}

/// The receiver's own registers: version 1.2, four lanes of 5.4 Gbit/s, one
/// screen.
fn register(address: usize) -> u8 {
    match address {
        0 => 0x12,
        1 => 0x14,
        2 => 0x84,
        0x200 => 1,
        _ => 0,
    }
}

/// A block of 128 bytes with one mode, at 60 Hz.
pub fn edid(width: u32, height: u32) -> [u8; 128] {
    let mut e = [0u8; 128];
    e[1..7].fill(0xFF);
    // "OPS", product 1; made in 2026; version 1.4.
    e[8..12].copy_from_slice(&[0x3E, 0x13, 1, 0]);
    e[16..20].copy_from_slice(&[1, 36, 1, 4]);
    // Digital, 8 bits, DisplayPort; 60 cm by 34; 2.2; the first mode is
    // the panel's own.
    e[20..25].copy_from_slice(&[0xA5, 60, 34, 120, 0x02]);
    // No standard timings.
    e[38..54].fill(1);
    let (across, down) = totals(width, height);
    let clock = across as u64 * down as u64 * 60 / 10_000;
    let (blank_x, blank_y) = (across - width, down - height);
    let high = |a: u32, b: u32| ((a >> 8 & 0xF) << 4 | b >> 8 & 0xF) as u8;
    let mode = [
        clock as u8, (clock >> 8) as u8,
        width as u8, blank_x as u8, high(width, blank_x),
        height as u8, blank_y as u8, high(height, blank_y),
        // Sync: 48 pixels after the picture, 32 long; 3 lines, 5 long.
        48, 32, 0x35, 0,
        // 600 mm by 340.
        0x58, 0x54, 0x21, 0, 0, 0x1A,
    ];
    e[54..72].copy_from_slice(&mode);
    // The name, then two places with nothing.
    e[72..77].copy_from_slice(&[0, 0, 0, 0xFC, 0]);
    e[77..90].copy_from_slice(b"OpOS model\n  ");
    e[93] = 0x10;
    e[111] = 0x10;
    let sum = e.iter().fold(0u8, |all, b| all.wrapping_add(*b));
    e[127] = sum.wrapping_neg();
    e
}
