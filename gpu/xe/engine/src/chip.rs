//! The chip itself: which one, waking it, and what a reset loses, set again.

use crate::context::{COPY_PAGES, RENDER_PAGES};
use crate::regs::*;
use crate::workarounds;
use crate::{Frames, Mmio, kinds};
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use opos_gputypes::Error;

/// Longest answers to a wake request, to "stand still" and "be ready", and
/// to a reset take, generously: the manual gives no times.
const WAKE_US: u64 = 50_000;
const STAND_US: u64 = 1_000;
const RESET_US: u64 = 10_000;
/// How long the interrupt waits for what an engine tells.
const IDENTITY_US: u64 = 100;

/// Whether this driver was written for the chip, by its PCI device number.
/// None: not Xe-LP.
pub fn is_proven(device: u32) -> Option<bool> {
    match device {
        // Rocket Lake GT1: UHD 750, 730 and P750 (its vol 3 p.9).
        0x4C8A | 0x4C8B | 0x4C90 | 0x4C9A => Some(true),
        // UHD 770: no manual names it; taken for the same.
        0xA780 => Some(false),
        _ => None,
    }
}

/// What a chip has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Figures {
    /// Execution units, and threads of each.
    pub units: u32,
    pub threads: u32,
    /// Ticks of its timestamps in a second.
    pub timer: u64,
}

pub struct Chip {
    pub mmio: Arc<dyn Mmio>,
    pub frames: Arc<dyn Frames>,
    /// What each engine told by interrupts, until somebody looks.
    events: [AtomicU32; 2],
    /// Somebody is reading the events' registers, which only one may.
    reading: AtomicBool,
}

/// An engine to set up: its registers, and the global address of the page it
/// reports to.
pub struct Engine {
    pub base: u32,
    pub reports: u32,
}

impl Chip {
    pub fn new(mmio: Arc<dyn Mmio>, frames: Arc<dyn Frames>) -> Chip {
        Chip { mmio, frames, events: [const { AtomicU32::new(0) }; 2], reading: AtomicBool::new(false) }
    }

    pub fn read(&self, reg: u32) -> u32 {
        self.mmio.read(reg)
    }

    pub fn write(&self, reg: u32, value: u32) {
        self.mmio.write(reg, value);
    }

    /// Reads `reg` until `there`, for at most `us`.
    pub fn until(&self, reg: u32, us: u64, there: impl Fn(u32) -> bool) -> bool {
        let end = self.frames.now() + us * 10;
        loop {
            // (Whoever was interrupted for long looks once more.)
            let late = self.frames.now() > end;
            if there(self.read(reg)) {
                return true;
            }
            if late {
                return false;
            }
            core::hint::spin_loop();
        }
    }

    /// Wakes the common registers, then the render engine's, for good.
    pub fn wake(&self) -> Result<(), Error> {
        for (ask, ack) in [(WAKE_COMMON, WAKE_COMMON_ACK), (WAKE_RENDER, WAKE_RENDER_ACK)] {
            // Whoever was here before may have left requests.
            self.write(ask, clear(0xFFFF));
            if !self.until(ack, WAKE_US, |v| v & WAKE_KERNEL == 0) {
                return Err(Error::Lost);
            }
            self.write(ask, set(WAKE_KERNEL));
            if !self.until(ack, WAKE_US, |v| v & WAKE_KERNEL != 0) {
                return Err(Error::Lost);
            }
        }
        Ok(())
    }

    /// The timestamps' clock and the units that are not fused off.
    pub fn figures(&self) -> Figures {
        let c = self.read(CONFIG0);
        let crystal = [24_000_000, 19_200_000, 38_400_000, 25_000_000][(c >> 3 & 3) as usize];
        let halves = (self.read(SLICES_ON) & 0xFF).count_ones().min(1) * self.read(HALVES_ON).count_ones();
        let pairs = 8 - (self.read(UNITS_OFF) & 0xFF).count_ones();
        Figures { units: halves * pairs * 2, threads: 7, timer: crystal >> (3 - (c >> 1 & 3)) }
    }

    /// Starts one or more engines again. `asked`: they are asked to be ready
    /// first, which one that met a catastrophe never answers (vol 14 H p.17).
    pub fn reset(&self, bases: &[u32], asked: bool) -> Result<(), Error> {
        for &base in bases {
            // Else a reset beside a wake message hangs (vol 14 H p.33).
            self.write(base + MODE, set(MODE_STOP));
            self.write(base + SUBMISSION, set(SUBMISSION_NO_PREFETCH));
        }
        for &base in bases {
            // One that hangs does not come to a stand; the reset goes on.
            self.until(base + MODE, STAND_US, |v| v & MODE_IDLE != 0);
        }
        if asked {
            for &base in bases {
                self.write(base + RESET_READY, set(RESET_READY_ASK));
                self.until(base + RESET_READY, STAND_US, |v| v & RESET_READY_YES != 0);
            }
        }
        let which = bases.iter().map(|&b| if b == RENDER { RESET_RENDER } else { RESET_COPY }).sum::<u32>();
        self.write(RESET, which);
        let over = self.until(RESET, RESET_US, |v| v & which == 0);
        for &base in bases {
            self.write(base + RESET_READY, clear(RESET_READY_ASK));
        }
        if over { Ok(()) } else { Err(Error::Lost) }
    }

    /// Everything a reset of the render engine loses that is not its own.
    pub fn set_up(&self) {
        for w in workarounds::ALL {
            w.apply(&*self.mmio);
        }
        kinds::fill(&*self.mmio);
    }

    /// What an engine loses, one that stands still.
    pub fn set_up_engine(&self, e: &Engine) {
        let write = |reg: u32, value: u32| self.write(e.base + reg, value);
        write(SUBMISSION, set(SUBMISSION_LISTS) | clear(SUBMISSION_NO_PREFETCH));
        write(REPORTS, e.reports);
        write(REPORTS_OFF, !0);
        write(SWITCHES_OFF, 0xFF & !SWITCH_IDLE);
        // A command that is none stops the engine. One that a program may not
        // use is passed over, and is no error.
        write(ERRORS, !0);
        write(ERRORS_OFF, !1);
        write(EVENTS_OFF, !EVENTS);
        write(MODE, clear(MODE_STOP));
    }

    /// Has an engine that stands still forget all addresses. The counters'
    /// register between is what makes one that sleeps answer (vol 14 H p.4).
    pub fn drop_addresses(&self, base: u32) {
        let reg = if base == RENDER { DROP_RENDER } else { DROP_COPY };
        self.write(reg, 1);
        self.write(DROP_COUNTERS, 1);
        self.until(reg, RESET_US, |v| v & 1 == 0);
    }

    /// Whether contexts are as long as this driver makes them (vol 2c-1
    /// p.252, 142): lines of 64 bytes.
    pub fn check_sizes(&self) -> Result<(), Error> {
        let render = self.read(RENDER_SIZE) >> 16 & 0xFFF;
        let copy = self.read(COPY_SIZE) >> 8 & 0x1F;
        // The page of reports, and the ring's and the streamer's part.
        let room = |pages: usize| (pages as u32 - 2) * 64;
        if render > room(RENDER_PAGES) || copy > room(COPY_PAGES) { Err(Error::Unsupported) } else { Ok(()) }
    }

    /// Notes what the engines tell, from the interrupt: true if they do.
    /// Takes no lock.
    pub fn interrupt(&self) -> bool {
        // (Who reads already turns the interrupt on again at its end.)
        self.reading.swap(true, Ordering::Acquire) || self.read_events()
    }

    /// What the engines told since the last call.
    pub fn take_events(&self) -> [u32; 2] {
        self.events.each_ref().map(|e| e.swap(0, Ordering::AcqRel))
    }

    /// Whether they told anything since.
    pub fn has_events(&self) -> bool {
        self.events.iter().any(|e| e.load(Ordering::Acquire) != 0)
    }

    /// The faults of one engine that were told until now, by an interrupt or
    /// not yet: they are nobody else's to see.
    pub fn take_faults(&self, unit: usize) -> u32 {
        while self.reading.swap(true, Ordering::Acquire) {
            core::hint::spin_loop();
        }
        self.read_events();
        self.events[unit].fetch_and(!EVENT_FAULTS, Ordering::AcqRel) & EVENT_FAULTS
    }

    /// For who has set `reading`.
    fn read_events(&self) -> bool {
        // In the manual's order (vol 13 p.54-56): off, look, serve each engine,
        // then clear, then on. One that does not answer is not cleared: it
        // would be lost.
        self.write(MASTER, 0);
        let here = self.read(MASTER) & MASTER_ENGINES != 0;
        let told = if here { self.read(ENGINES) } else { 0 };
        let mut heard = 0;
        for (bit, to) in [(ENGINES_RENDER, &self.events[0]), (ENGINES_COPY, &self.events[1])] {
            if told & bit == 0 {
                continue;
            }
            self.write(SELECTOR, bit);
            if self.until(IDENTITY, IDENTITY_US, |v| v & IDENTITY_VALID != 0) {
                let events = self.read(IDENTITY);
                to.fetch_or(events & 0xFFFF, Ordering::AcqRel);
                self.write(IDENTITY, events);
                heard |= bit;
            }
        }
        if heard != 0 {
            self.write(ENGINES, heard);
        }
        // (In this order: an interrupt that comes at once must find it free.)
        self.reading.store(false, Ordering::Release);
        self.write(MASTER, MASTER_ON);
        here
    }

    /// Lets the engines' events through to the processor, or none.
    pub fn interrupts(&self, on: bool) {
        self.write(MASTER, 0);
        let events = if on { EVENTS } else { 0 };
        self.write(EVENTS_ON, events << 16 | events);
        self.write(EVENTS_OFF_RENDER, !events << 16);
        self.write(EVENTS_OFF_COPY, !events << 16);
        if on {
            self.write(MASTER, MASTER_ON);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorder::{Memory, Recorder};

    fn chip() -> (Arc<Recorder>, Chip) {
        let r = Recorder::new();
        (r.clone(), Chip::new(r, Memory::new()))
    }

    #[test]
    fn which_chips() {
        assert_eq!((is_proven(0x4C8A), is_proven(0xA780)), (Some(true), Some(false)));
        // An NVIDIA number, and an Intel chip of another family.
        assert_eq!((is_proven(0x2504), is_proven(0x1912)), (None, None));
    }

    /// The numbers of a UHD 750 and of one with a quarter of its units off.
    #[test]
    fn units_and_clock() {
        let (r, c) = chip();
        r.put(SLICES_ON, 1);
        r.put(HALVES_ON, 0b11);
        r.put(CONFIG0, 2 << 3 | 2 << 1);
        assert_eq!(c.figures(), Figures { units: 32, threads: 7, timer: 19_200_000 });
        r.put(UNITS_OFF, 0b11);
        r.put(CONFIG0, 1 << 3 | 3 << 1);
        assert_eq!(c.figures(), Figures { units: 24, threads: 7, timer: 19_200_000 });
    }

    /// Where the manual does not say whether a register's upper half chooses
    /// bits, one that does not ends with the right value too.
    #[test]
    fn a_plain_register() {
        let (r, c) = chip();
        r.plain(0x9550);
        r.put(0x9550, 0x40);
        c.set_up();
        assert_eq!((r.read(0x9550), r.read(0x7010)), (0x240, 0x4200));
    }

    #[test]
    fn contexts_of_another_length() {
        let (r, c) = chip();
        r.put(RENDER_SIZE, 0x15E << 16);
        r.put(COPY_SIZE, 1 << 8);
        assert_eq!(c.check_sizes(), Ok(()));
        r.put(RENDER_SIZE, 0x600 << 16);
        assert_eq!(c.check_sizes(), Err(Error::Unsupported));
    }

    /// One that cannot answer is not asked whether it is ready.
    #[test]
    fn a_reset_after_a_catastrophe() {
        let (r, c) = chip();
        c.reset(&[COPY], false).unwrap();
        assert_eq!(r.writes(), [(0x2_209C, 0x0100_0100), (0x2_229C, 0x0400_0400), (0x941C, 0b100), (0x2_20D0, 0x0001_0000)]);
    }

    /// Events: the first register off, one engine after the other, then all
    /// cleared, then on (vol 13 p.54-56).
    #[test]
    fn an_interrupt_in_order() {
        let (r, c) = chip();
        r.put(ENGINES, 1 << 15 | 1);
        assert!(!c.interrupt());
        assert_eq!(r.writes(), [(0x19_0010, 0), (0x19_0010, 1 << 31)]);
        r.answer(MASTER, 1);
        r.answer(IDENTITY, IDENTITY_VALID | 0x101);
        assert!(c.interrupt());
        let one = |bit| [(0x19_0070, bit), (0x19_0060, 1 << 31 | 0x101)];
        let all = [&[(0x19_0010, 0)][..], &one(1), &one(1 << 15), &[(0x19_0018, 0x8001), (0x19_0010, 1 << 31)]].concat();
        assert_eq!(r.writes(), all);
        assert_eq!((c.take_events(), c.has_events()), ([0x101; 2], false));
        // Events that cannot be read are not cleared.
        r.answer(IDENTITY, 0x101);
        assert!(c.interrupt());
        assert!(r.writes().iter().all(|w| w.0 != ENGINES && w.0 != IDENTITY));
        assert!(!c.has_events());
    }
}
