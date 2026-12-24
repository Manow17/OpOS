//! The screen as the firmware left it: flips, the vertical blank, the cursor.
//!
//! The mode, the clocks and the voltages stay the firmware's. What this file
//! writes at all is [`Chip::is_ours`]'s list, and [`Chip::write`] writes
//! nothing else: a wrong display register can leave a screen dark. A screen
//! that is set up in any way this file does not know is left alone
//! ([`Planes::find`] fails), and the kernel goes on copying to it.
//!
//! No call takes a lock or waits, except `find` and `edid`: `unflip` has to
//! work in a panic.

mod port;

use crate::regs::{GLOBAL_PAGES, GLOBAL_TABLE, MASTER, MASTER_ON};
use crate::{GlobalTable, Mmio};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use opos_gputypes::Error;
use port::Port;

// Registers, with their pages in Rocket Lake's manual, volume 2, or in Tiger
// Lake's 2c (parts 1 and 2). Those of pipe A; B's and C's lie `PIPE` further
// each. "Armed": a write takes effect at the vertical blank after the next
// write to the plane's or the cursor's address.

const PIPES: u32 = 3;
const PIPE: u32 = 0x1000;

/// Plane 1 (p.213, 283, 287), armed by the address.
const PLANE_CONTROL: u32 = 0x7_0180;
const PLANE_STRIDE: u32 = 0x7_0188;
const PLANE_ADDRESS: u32 = 0x7_019C;
/// Its place and size (p.279), where in the picture it begins, the address
/// it reads now (p.291), its colours (p.199), its part of the display's
/// buffer (p.193) and its first watermark.
const PLANE_PLACE: u32 = 0x7_018C;
const PLANE_SIZE: u32 = 0x7_0190;
const PLANE_START: u32 = 0x7_01A4;
const PLANE_LIVE: u32 = 0x7_01AC;
const PLANE_COLOURS: u32 = 0x7_01CC;
const PLANE_BUFFER: u32 = 0x7_027C;
const PLANE_MARK: u32 = 0x7_0240;
/// From one plane of a pipe to the next, and how many there are.
const PLANE: u32 = 0x100;
const PLANES: u32 = 5;

const ON: u32 = 1 << 31;
/// 8:8:8:8, and its field; blue lowest, or red.
const FORMAT_8888: u32 = 0b0_1000 << 23;
const FORMAT: u32 = 0b1_1111 << 23;
const RED_LOWEST: u32 = 1 << 20;
/// Colour key, decompression, tiling, flips that do not wait, mirroring,
/// stereo, turning: all off for a plane this file knows.
const UNKNOWN: u32 = 0b11 << 21 | 1 << 15 | 1 << 4 | 0b111 << 10 | 1 << 9 | 1 << 8 | 0b11 << 6 | 0b11;
/// How a plane's alpha counts; 0: not.
const COLOURS_ALPHA: u32 = 0b11 << 4;
/// A picture in rows lies at a multiple of this, and its stride counts this
/// many bytes, at most so often.
const PAGE: u32 = 4096;
const STRIDE_UNIT: u32 = 64;
const STRIDE_MOST: u32 = 512;

/// The pipe: its size (p.183), whether it is lit (2c-2 p.1340), the port it
/// feeds (2c-2 p.1343), its frames so far (p.160) and when the last began.
const PIPE_SIZE: u32 = 0x6_001C;
const LIT: u32 = 0x7_0008;
const LIT_BOTH: u32 = 0b11 << 30;
const LIT_INTERLACED: u32 = 0b11 << 21;
const FEEDS: u32 = 0x6_0400;
const FRAMES: u32 = 0x7_0040;
const FRAME_TIME: u32 = 0x7_0048;
/// Counts microseconds (2c-2 p.1330).
const CLOCK: u32 = 0x4_4070;

/// The cursor (p.59, 53, 70), armed by the address.
const CURSOR_CONTROL: u32 = 0x7_0080;
const CURSOR_ADDRESS: u32 = 0x7_0084;
const CURSOR_PLACE: u32 = 0x7_0088;
/// The address it reads now.
const CURSOR_LIVE: u32 = 0x7_00AC;
/// Rows of it left out (p.65), its first two watermarks, its part of the
/// display's buffer, laid out as a plane's.
const CURSOR_ROWS: u32 = 0x7_00A0;
const CURSOR_MARKS: [u32; 2] = [0x7_0140, 0x7_0144];
const CURSOR_BUFFER: u32 = 0x7_017C;
/// 64x64, premultiplied. Of what the firmware left only its turns at the
/// memory stay.
const CURSOR_64: u32 = 0b10_0111;
const CURSOR_TURNS: u32 = 0b111 << 28;
const CURSOR_SIDE: i32 = 64;
/// Blocks of the display's buffer that a cursor needs (vol 12 p.299).
const CURSOR_BLOCKS: u32 = 8;

/// A pipe's events (p.80): held back, seen (written as 1 to clear), let
/// through. The next pipe's lie `EVENTS` further.
const EVENTS_HELD: u32 = 0x4_4404;
const EVENTS_SEEN: u32 = 0x4_4408;
const EVENTS_THROUGH: u32 = 0x4_440C;
const EVENTS: u32 = 0x10;
const BLANK: u32 = 1 << 0;
/// All of the display's (p.102): bit 31 lets them through, the others tell
/// who has any, the pipes from bit 16 on.
const DISPLAY: u32 = 0x4_4200;
const DISPLAY_PIPES: u32 = 16;
/// The display's bit in the chip's first register. Volume 12 (p.199) has it
/// written back to clear it, volume 2c (p.1040) calls it read only: written.
const MASTER_DISPLAY: u32 = 1 << 16;

/// The screen refreshing itself (2c-2 p.1238; p.357), by pipe; compressing
/// what is shown (2c-1 p.908); holding registers back (bit 0). With any of them a flip does not do what it says.
const SELF_REFRESH: [u32; 2] = [0x6_0800, 0x6_0900];
const COMPRESSION: u32 = 0x4_3208;
const HELD_BACK: u32 = 0x4_4500;

/// Used where the refresh cannot be measured.
const USUAL_REFRESH: u32 = 60_000;

/// The planes the firmware lit (21).
pub struct Planes {
    chip: Chip,
    width: u32,
    height: u32,
    refresh: u32,
    left: Left,
    /// The address last asked for.
    asked: AtomicU32,
    /// The cursor's, and whether its registers were written.
    cursor: AtomicU32,
    pointed: AtomicBool,
    /// Whether the blank is to be told, and whether the interrupts'
    /// registers were written.
    blanks: AtomicBool,
    told: AtomicBool,
    /// No engine turns the chip's interrupts on.
    alone: AtomicBool,
    reads_edid: AtomicBool,
}

/// What the firmware left in the registers this file writes.
struct Left {
    control: u32,
    stride: u32,
    address: u32,
    cursor: [u32; 3],
    held: u32,
    through: u32,
    display: u32,
    master: u32,
}

/// The registers of the lit pipe.
struct Chip {
    mmio: Arc<dyn Mmio>,
    /// How far the pipe's registers lie from pipe A's.
    pipe: u32,
    port: Option<Port>,
    /// The firmware left the cursor room.
    has_cursor: bool,
}

impl Chip {
    /// Every register this file ever writes, with its reason. Of the pipes
    /// and ports, only the lit one's.
    fn is_ours(&self, reg: u32) -> bool {
        let of_pipe = reg.wrapping_sub(self.pipe);
        // A flip.
        matches!(of_pipe, PLANE_CONTROL | PLANE_STRIDE | PLANE_ADDRESS)
            // The pointer.
            || self.has_cursor && matches!(of_pipe, CURSOR_CONTROL | CURSOR_ADDRESS | CURSOR_PLACE)
            // The vertical blank's interrupt.
            || matches!(reg.wrapping_sub(self.events()), EVENTS_HELD | EVENTS_SEEN | EVENTS_THROUGH)
            || matches!(reg, DISPLAY | MASTER)
            // EDID.
            || self.port.as_ref().is_some_and(|p| reg == port::POWER || p.is_ours(reg))
    }

    /// How far the pipe's events lie from pipe A's.
    fn events(&self) -> u32 {
        self.pipe / PIPE * EVENTS
    }

    fn write(&self, reg: u32, value: u32) {
        debug_assert!(self.is_ours(reg), "{reg:#x} is not the screen's to write");
        if self.is_ours(reg) {
            self.mmio.write(reg, value);
        }
    }

    fn read(&self, reg: u32) -> u32 {
        self.mmio.read(reg)
    }

    /// A register of the pipe, by pipe A's.
    fn of_pipe(&self, reg: u32) -> u32 {
        self.mmio.read(reg + self.pipe)
    }

    fn set_of_pipe(&self, reg: u32, value: u32) {
        self.write(reg + self.pipe, value);
    }

    /// The number of the frame that began last, and when, in microseconds.
    fn frame(&self) -> (u32, u32) {
        let mut number = self.of_pipe(FRAMES);
        loop {
            let time = self.of_pipe(FRAME_TIME);
            let again = self.of_pipe(FRAMES);
            if again == number {
                return (number, time);
            }
            number = again;
        }
    }

    /// The refresh in mHz, measured over a few frames.
    fn refresh(&self) -> Option<u32> {
        const COUNTED: u32 = 4;
        const LONGEST_US: u32 = 300_000;
        /// A clock that shows the same so often stands.
        const STANDS: u32 = 1000;
        let start = self.read(CLOCK);
        let before = self.frame();
        let mut first = None;
        let mut same = 0;
        loop {
            let passed = self.read(CLOCK).wrapping_sub(start);
            same += u32::from(passed == 0);
            if passed > LONGEST_US || same > STANDS {
                return None;
            }
            let (number, time) = self.frame();
            let Some((from, since)) = first else {
                first = (number != before.0).then_some((number, time));
                continue;
            };
            let frames = number.wrapping_sub(from);
            if frames >= COUNTED {
                let us = u64::from(time.wrapping_sub(since)).max(1);
                let refresh = (u64::from(frames) * 1_000_000_000 + us / 2) / us;
                return u32::try_from(refresh).ok().filter(|r| (20_000..=500_000).contains(r));
            }
        }
    }
}

impl Planes {
    /// The one pipe that is lit, showing one picture that fills it. Reads
    /// only.
    pub fn find(mmio: Arc<dyn Mmio>, _: Arc<GlobalTable>) -> Result<Planes, Error> {
        let pipes: Vec<u32> = (0..PIPES).map(|p| p * PIPE).filter(|p| mmio.read(LIT + p) & LIT_BOTH != 0).collect();
        // Two screens show one picture: a flip would change only one.
        let &[pipe] = &pipes[..] else { return Err(Error::Unsupported) };
        let mut chip = Chip { mmio, pipe, port: None, has_cursor: false };
        let (width, height) = known(&chip).ok_or(Error::Unsupported)?;
        chip.port = Port::fed_by(chip.of_pipe(FEEDS));
        chip.has_cursor = has_room_for_cursor(&chip);
        let left = Left {
            control: chip.of_pipe(PLANE_CONTROL),
            stride: chip.of_pipe(PLANE_STRIDE),
            address: chip.of_pipe(PLANE_ADDRESS),
            cursor: [CURSOR_CONTROL, CURSOR_PLACE, CURSOR_ADDRESS].map(|r| chip.of_pipe(r)),
            held: chip.read(EVENTS_HELD + chip.events()),
            through: chip.read(EVENTS_THROUGH + chip.events()),
            display: chip.read(DISPLAY),
            master: chip.read(MASTER),
        };
        let refresh = chip.refresh().unwrap_or(USUAL_REFRESH);
        Ok(Planes {
            asked: AtomicU32::new(left.address),
            cursor: AtomicU32::new(left.cursor[2]),
            pointed: AtomicBool::new(false),
            blanks: AtomicBool::new(false),
            told: AtomicBool::new(false),
            alone: AtomicBool::new(false),
            reads_edid: AtomicBool::new(false),
            chip,
            width,
            height,
            refresh,
            left,
        })
    }

    /// Width, height, refresh in mHz.
    pub fn mode(&self) -> (u32, u32, u32) {
        (self.width, self.height, self.refresh)
    }

    /// Where the firmware's picture lies in the global table, and its stride
    /// in bytes.
    pub fn firmware(&self) -> (u32, u32) {
        (self.left.address & !(PAGE - 1), (self.left.stride & 0x7FF) * STRIDE_UNIT)
    }

    /// The pages of the firmware's picture, from its entries in the global
    /// table; none if one of them names no page.
    pub fn firmware_pages(&self) -> Vec<u64> {
        let (address, stride) = self.firmware();
        let bytes = u64::from(stride) * u64::from(self.height);
        let (first, count) = (address / PAGE, bytes.div_ceil(PAGE.into()) as u32);
        let page = |at: u32| {
            let reg = GLOBAL_TABLE + (first + at) % GLOBAL_PAGES * 8;
            let entry = u64::from(self.chip.read(reg + 4)) << 32 | u64::from(self.chip.read(reg));
            // Bit 0: there is one (vol 6 p.24).
            (entry & 1 != 0).then_some(entry & 0x7F_FFFF_F000)
        };
        (0..count).map(page).collect::<Option<_>>().unwrap_or_default()
    }

    /// Whether a picture can be flipped to.
    pub fn takes(&self, address: u32, stride: u32, format: u32) -> bool {
        // DXGI's 87 and 88: blue lowest, with alpha or without. The plane
        // does not look at alpha.
        matches!(format, 87 | 88) && address % PAGE == 0 && stride % STRIDE_UNIT == 0 && stride / STRIDE_UNIT <= STRIDE_MOST && stride >= self.width * 4
    }

    /// Shows the picture at `address` from the next vertical blank. Nothing
    /// happens if the screen does not take it.
    pub fn flip(&self, address: u32, stride: u32, format: u32) {
        if self.takes(address, stride, format) {
            self.show(self.left.control & !(FORMAT | RED_LOWEST) | FORMAT_8888, stride / STRIDE_UNIT, address);
        }
    }

    /// Back to the firmware's picture, from the next vertical blank.
    pub fn unflip(&self) {
        self.show(self.left.control, self.left.stride, self.left.address);
    }

    /// The address comes last: it arms the others.
    fn show(&self, control: u32, stride: u32, address: u32) {
        self.asked.store(address, Ordering::Release);
        self.chip.set_of_pipe(PLANE_CONTROL, control);
        self.chip.set_of_pipe(PLANE_STRIDE, stride);
        self.chip.set_of_pipe(PLANE_ADDRESS, address);
    }

    /// Whether the last `flip` or `unflip` has happened.
    pub fn flipped(&self) -> bool {
        (self.chip.of_pipe(PLANE_LIVE) ^ self.asked.load(Ordering::Acquire)) & !(PAGE - 1) == 0
    }

    /// For a chip whose engine did not start: from now on the planes turn
    /// all its interrupts on and off, as `Xe` else does.
    pub fn alone(&self) {
        self.alone.store(true, Ordering::Release);
    }

    /// Whether each vertical blank makes an interrupt.
    pub fn vblank(&self, on: bool) {
        let events = self.chip.events();
        self.blanks.store(on, Ordering::Release);
        self.told.store(true, Ordering::Release);
        self.chip.write(EVENTS_THROUGH + events, 0);
        self.chip.write(EVENTS_HELD + events, if on { !BLANK } else { !0 });
        self.forget_events();
        if on {
            self.chip.write(EVENTS_THROUGH + events, BLANK);
        }
        self.chip.write(DISPLAY, if on { ON } else { 0 });
        if self.alone.load(Ordering::Acquire) {
            self.chip.write(MASTER, if on { MASTER_ON } else { 0 });
        }
    }

    /// Clears what the pipe has told; whether a blank was among it. (Each
    /// event may stand twice.)
    fn forget_events(&self) -> bool {
        let reg = EVENTS_SEEN + self.chip.events();
        let mut all = 0;
        for _ in 0..2 {
            let seen = self.chip.read(reg);
            if seen != 0 {
                self.chip.write(reg, seen);
            }
            all |= seen;
        }
        all & BLANK != 0
    }

    /// From the interrupt, before `Xe::interrupt`, which turns the chip's
    /// interrupts on again; true: a vertical blank.
    ///
    /// Events of the display that nobody here knows how to clear would come
    /// again for ever: then all of the display's stay off, and the blank is
    /// no longer told until `vblank` is called again.
    pub fn interrupt(&self) -> bool {
        let display = self.chip.read(DISPLAY);
        // (All ones: the chip has gone.)
        if display & ON == 0 || display == !0 {
            return false;
        }
        // In the manual's order (vol 12 p.199).
        self.chip.write(MASTER, MASTER_DISPLAY);
        self.told.store(true, Ordering::Release);
        self.chip.write(DISPLAY, 0);
        let blank = self.forget_events();
        let others = self.chip.read(DISPLAY) & !ON & !(1 << (DISPLAY_PIPES + self.chip.pipe / PIPE));
        let on = self.blanks.load(Ordering::Acquire);
        if on && others == 0 {
            self.chip.write(DISPLAY, ON);
        }
        if on && self.alone.load(Ordering::Acquire) {
            self.chip.write(MASTER, MASTER_ON);
        }
        blank && on
    }

    /// Whether the firmware left the cursor's plane room.
    pub fn has_cursor(&self) -> bool {
        self.chip.has_cursor
    }

    /// Shows the 64x64 premultiplied picture at `address`, mapped for the
    /// screen, or none.
    pub fn cursor(&self, address: Option<u32>) {
        if !self.chip.has_cursor || address.is_some_and(|a| a % PAGE != 0) {
            return;
        }
        self.pointed.store(true, Ordering::Release);
        let turns = self.left.cursor[0] & CURSOR_TURNS;
        self.chip.set_of_pipe(CURSOR_CONTROL, turns | if address.is_some() { CURSOR_64 } else { 0 });
        let address = address.unwrap_or(self.cursor.load(Ordering::Acquire));
        self.cursor.store(address, Ordering::Release);
        self.chip.set_of_pipe(CURSOR_ADDRESS, address);
    }

    /// Whether the cursor's picture is the one last asked for: another may
    /// be drawn into only then.
    pub fn cursor_changed(&self) -> bool {
        self.chip.of_pipe(CURSOR_LIVE) & !(PAGE - 1) == self.cursor.load(Ordering::Acquire) & !(PAGE - 1)
    }

    /// Puts the picture's upper left corner at (`x`, `y`). A pixel of it
    /// stays on the screen at least: the chip wants that.
    pub fn move_cursor(&self, x: i32, y: i32) {
        if !self.chip.has_cursor {
            return;
        }
        self.pointed.store(true, Ordering::Release);
        let place = |at: i32, size: u32| {
            let at = at.clamp(1 - CURSOR_SIDE, size as i32 - 1);
            u32::from(at < 0) << 15 | at.unsigned_abs()
        };
        self.chip.set_of_pipe(CURSOR_PLACE, place(y, self.height) << 16 | place(x, self.width));
        self.chip.set_of_pipe(CURSOR_ADDRESS, self.cursor.load(Ordering::Acquire));
    }

    /// The screen's EDID, if DisplayPort leads to it; `now` counts 100 ns.
    /// Takes milliseconds; None too while another call reads it.
    pub fn edid(&self, now: &dyn Fn() -> u64) -> Option<Vec<u8>> {
        let port = self.chip.port.as_ref()?;
        if self.reads_edid.swap(true, Ordering::AcqRel) {
            return None;
        }
        let edid = port.edid(&self.chip, now);
        self.reads_edid.store(false, Ordering::Release);
        edid
    }

    /// Everything as the firmware left it.
    pub fn restore(&self) {
        let events = self.chip.events();
        if self.told.swap(false, Ordering::AcqRel) {
            self.blanks.store(false, Ordering::Release);
            self.chip.write(DISPLAY, 0);
            self.chip.write(EVENTS_THROUGH + events, self.left.through);
            self.chip.write(EVENTS_HELD + events, self.left.held);
            self.forget_events();
            self.chip.write(DISPLAY, self.left.display & ON);
            if self.alone.load(Ordering::Acquire) {
                self.chip.write(MASTER, self.left.master & MASTER_ON);
            }
        }
        if self.pointed.swap(false, Ordering::AcqRel) {
            let [control, place, address] = self.left.cursor;
            self.cursor.store(address, Ordering::Release);
            self.chip.set_of_pipe(CURSOR_CONTROL, control);
            self.chip.set_of_pipe(CURSOR_PLACE, place);
            self.chip.set_of_pipe(CURSOR_ADDRESS, address);
        }
        self.unflip();
    }
}

impl Drop for Planes {
    fn drop(&mut self) {
        self.restore();
    }
}

/// The size of the lit pipe, if everything about it is as this file knows it.
fn known(chip: &Chip) -> Option<(u32, u32)> {
    let lit = chip.of_pipe(LIT);
    // (A chip that does not answer reads as ones.)
    let shows = lit & LIT_BOTH == LIT_BOTH && lit & LIT_INTERLACED == 0;
    let itself = SELF_REFRESH.iter().any(|r| chip.of_pipe(*r) & ON != 0);
    let global = chip.read(COMPRESSION) & ON == 0 && chip.read(HELD_BACK) & 1 == 0;
    let others = (1..PLANES).any(|n| chip.of_pipe(PLANE_CONTROL + n * PLANE) & ON != 0);
    if !shows || itself || !global || others {
        return None;
    }
    let control = chip.of_pipe(PLANE_CONTROL);
    let plain = control & (ON | FORMAT | UNKNOWN) == ON | FORMAT_8888 && chip.of_pipe(PLANE_COLOURS) & COLOURS_ALPHA == 0;
    // Width and height less one, each the other way round in the plane's.
    let (pipe, plane) = (chip.of_pipe(PIPE_SIZE), chip.of_pipe(PLANE_SIZE));
    let (width, height) = ((pipe >> 16 & 0x1FFF) + 1, (pipe & 0x1FFF) + 1);
    let fills = (plane & 0x1FFF, plane >> 16 & 0x1FFF) == (width - 1, height - 1) && chip.of_pipe(PLANE_PLACE) == 0 && chip.of_pipe(PLANE_START) == 0;
    let stride = (chip.of_pipe(PLANE_STRIDE) & 0x7FF) * STRIDE_UNIT;
    (plain && fills && stride >= width * 4 && width >= 320 && height >= 200).then_some((width, height))
}

/// Whether the firmware set up everything a cursor needs but the cursor: a
/// part of the display's buffer of its own and a watermark within it. Most
/// set up none, and the parts cannot be moved with the screen on.
fn has_room_for_cursor(chip: &Chip) -> bool {
    // First and last block.
    let part = |reg| {
        let v = chip.of_pipe(reg);
        (v & 0x7FF, v >> 16 & 0x7FF)
    };
    let ((first, last), plane) = (part(CURSOR_BUFFER), part(PLANE_BUFFER));
    let blocks = last.saturating_sub(first) + 1;
    let own = last > first && plane.1 > plane.0 && (last < plane.0 || first > plane.1);
    let marks = CURSOR_MARKS.map(|r| chip.of_pipe(r));
    // (A plane that is lit has a watermark; the model of the chip has none
    // at all, and then the cursor needs none.)
    let marked = marks[0] & 0x7FF <= blocks && (marks[0] & ON != 0 || chip.of_pipe(PLANE_MARK) & ON == 0);
    // A second watermark that is off must be like the first (vol 5).
    let second = marks[1] & ON != 0 || marks[1] == marks[0] & !ON;
    own && blocks >= CURSOR_BLOCKS && marked && second && chip.of_pipe(CURSOR_ROWS) & ON == 0
}

#[cfg(test)]
mod tests;
