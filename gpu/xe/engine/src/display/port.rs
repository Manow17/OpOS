//! The lit port's AUX channel: how DisplayPort reaches the I2C chip in which
//! a screen keeps its EDID (Tiger Lake's vol 12 p.417; the messages are
//! VESA's). HDMI's way to it, GMBUS, is not here: no manual gives the places
//! of its registers.

use super::Chip;
use alloc::vec::Vec;
use core::cell::Cell;

/// Port A's channel (2c-1 p.342), its five words of data behind it; each
/// next port's lies `NEXT` further.
const CONTROL: u32 = 0x6_4010;
const WORDS: u32 = 5;
const NEXT: u32 = 0x100;
/// Written: starts; read: not over yet.
const BUSY: u32 = 1 << 31;
/// How it ended; written as 1 to clear.
const DONE: u32 = 1 << 30;
const TIMED_OUT: u32 = 1 << 28;
const GARBLED: u32 = 1 << 25;
/// The longest wait for an answer (4 ms), the usual lengths of the pulses
/// before a message.
const TIMING: u32 = 0b11 << 26 | 7 << 5 | 31;
/// Through Thunderbolt or not: as the firmware chose.
const THUNDERBOLT: u32 = 1 << 11;

/// The channels' power, two bits each: is on, and above it asked for (2c-2
/// p.1066). The firmware asks in the register before this one.
pub const POWER: u32 = 0x4_5444;
/// Ports A to C; the others' power needs more than asking.
const SIMPLE_PORTS: u32 = 3;
/// Whether the display may sleep deeply (2c-1 p.338): not during a message.
const DEEP_SLEEP: u32 = 0x4_5504;

/// The screen's EDID chip on I2C, and what an EDID is made of.
const EDID: u8 = 0x50;
const BLOCK: usize = 128;
const HEADER: [u8; 8] = [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0];
/// Requests: I2C write, I2C read, and "more of this follows".
const WRITE: u8 = 0;
const READ: u8 = 1;
const MORE: u8 = 4;
const MOST: usize = 16;

/// A port with DisplayPort on it, 0 for A, 3 for the first of type C.
pub struct Port(u32);

/// How long everything may take.
struct Patience<'a> {
    now: &'a dyn Fn() -> u64,
    until: u64,
    /// For a clock that stands.
    looks: Cell<u32>,
}

impl Patience<'_> {
    fn left(&self) -> bool {
        self.looks.set(self.looks.get().saturating_sub(1));
        self.looks.get() != 0 && (self.now)() < self.until
    }

    /// Whether `done` came true within `us` microseconds.
    fn until(&self, us: u64, done: impl Fn() -> bool) -> bool {
        let end = (self.now)() + us * 10;
        loop {
            // (Asked once more after the end: this thread may have slept.)
            let over = (self.now)() >= end || !self.left();
            if done() {
                return true;
            }
            if over {
                return false;
            }
            core::hint::spin_loop();
        }
    }
}

impl Port {
    /// The port that a transcoder's control register names (2c-2 p.1343), if
    /// it speaks DisplayPort.
    pub fn fed_by(feeds: u32) -> Option<Port> {
        let displayport = matches!(feeds >> 24 & 7, 2 | 3);
        (feeds & super::ON != 0 && displayport).then_some(())?;
        (feeds >> 27 & 0xF).checked_sub(1).filter(|n| *n < 9).map(Port)
    }

    fn control(&self) -> u32 {
        CONTROL + self.0 * NEXT
    }

    pub fn is_ours(&self, reg: u32) -> bool {
        reg % 4 == 0 && (0..=WORDS * 4).contains(&reg.wrapping_sub(self.control()))
    }

    /// The screen's EDID: its first block, and the second if it has one.
    /// `now` counts 100 ns.
    pub fn edid(&self, chip: &Chip, now: &dyn Fn() -> u64) -> Option<Vec<u8>> {
        const LONGEST: u64 = 5_000_000;
        let patience = Patience { now, until: now() + LONGEST, looks: Cell::new(1_000_000) };
        if chip.read(DEEP_SLEEP) & 0xF != 0 {
            return None;
        }
        let (is_on, ask) = (1 << (2 * self.0), 2 << (2 * self.0));
        let before = chip.read(POWER);
        let asks = before & is_on == 0;
        if asks {
            if self.0 >= SIMPLE_PORTS || before & ask != 0 {
                return None;
            }
            chip.write(POWER, before | ask);
        }
        let edid = patience.until(100, || chip.read(POWER) & is_on != 0).then(|| self.read_edid(chip, &patience)).flatten();
        if asks {
            chip.write(POWER, before);
            // Not to be asked for again sooner.
            patience.until(10, || false);
        }
        edid
    }

    fn read_edid(&self, chip: &Chip, patience: &Patience) -> Option<Vec<u8>> {
        let left = chip.read(self.control());
        let mut edid = Vec::with_capacity(2 * BLOCK);
        let first = self.block(chip, patience, 0, &mut edid).filter(|()| edid.starts_with(&HEADER));
        if first.is_some() && edid[BLOCK - 2] != 0 && self.block(chip, patience, 1, &mut edid).is_none() {
            edid.truncate(BLOCK);
        }
        // (Without the bits that writing clears or starts.)
        chip.write(self.control(), left & !(BUSY | DONE | TIMED_OUT | GARBLED));
        first.map(|()| edid)
    }

    /// Reads one block behind `to`; None: it did not come whole.
    fn block(&self, chip: &Chip, patience: &Patience, number: u8, to: &mut Vec<u8>) -> Option<()> {
        let start = to.len();
        self.ask(chip, patience, WRITE | MORE, 1, &[number * BLOCK as u8], to)?;
        while to.len() < start + BLOCK {
            let rest = start + BLOCK - to.len();
            let more = if rest > MOST { MORE } else { 0 };
            self.ask(chip, patience, READ | more, rest.min(MOST), &[], to)?;
        }
        let sum = to[start..].iter().fold(0u8, |a, b| a.wrapping_add(*b));
        (sum == 0 && to.len() == start + BLOCK).then_some(())
    }

    /// One request to the EDID's chip, until it is taken.
    fn ask(&self, chip: &Chip, patience: &Patience, request: u8, length: usize, data: &[u8], to: &mut Vec<u8>) -> Option<()> {
        /// Messages that get no answer at all: nobody is there.
        const LOST: u32 = 8;
        let mut lost = 0;
        while lost < LOST && patience.left() {
            let mut message = Vec::with_capacity(5);
            message.extend_from_slice(&[request << 4, 0, EDID, length as u8 - 1]);
            message.extend_from_slice(data);
            let Some(answer) = self.exchange(chip, patience, &message) else {
                lost += 1;
                continue;
            };
            // The channel's word, then I2C's.
            match (answer[0] >> 4 & 3, answer[0] >> 6) {
                (0, 0) if request & READ == 0 => return Some(()),
                // (It may give less than asked for.)
                (0, 0) if (2..=length + 1).contains(&answer.len()) => {
                    to.extend_from_slice(&answer[1..]);
                    return Some(());
                }
                (0, 0) => lost += 1,
                // Later.
                (2, _) | (0, 2) => {
                    patience.until(400, || false);
                }
                _ => return None,
            }
        }
        None
    }

    /// Sends a message; its answer, one byte at least.
    fn exchange(&self, chip: &Chip, patience: &Patience, message: &[u8]) -> Option<Vec<u8>> {
        let control = self.control();
        if !patience.until(10_000, || chip.read(control) & BUSY == 0) {
            return None;
        }
        for (i, bytes) in message.chunks(4).enumerate() {
            let word = bytes.iter().enumerate().fold(0, |w, (n, b)| w | u32::from(*b) << (24 - 8 * n));
            chip.write(control + 4 + 4 * i as u32, word);
        }
        let ended = DONE | TIMED_OUT | GARBLED;
        let through = chip.read(control) & THUNDERBOLT;
        chip.write(control, BUSY | ended | TIMING | through | (message.len() as u32) << 20);
        if !patience.until(10_000, || chip.read(control) & BUSY == 0) {
            return None;
        }
        let how = chip.read(control);
        let length = (how >> 20 & 0x1F) as usize;
        if how & ended != DONE || !(1..=MOST + 1).contains(&length) {
            return None;
        }
        Some((0..length).map(|i| (chip.read(control + 4 + (i as u32 & !3)) >> (24 - 8 * (i % 4))) as u8).collect())
    }
}
