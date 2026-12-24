//! The display engine as far as a driver uses it that keeps the mode it
//! found: the planes and the cursor of a lit pipe, what they show from one
//! vertical blank to the next, their interrupts, and the AUX channels.
//!
//! No clock is set here and no port trained. The manuals at hand name no
//! register of GMBUS, so there is none: writes to it are only kept.

mod channel;
mod sink;

use crate::memory::Memory;
use crate::regs::Registers;
use crate::{Breach, Log};
use alloc::vec::Vec;
use channel::Channel;

/// A pipe's registers begin 1000h after the last one's.
const PIPE: u32 = 0x1000;
const TIMINGS: u32 = 0x6_0000;
const V_TOTAL: u32 = 0x6_000C;
const SOURCE: u32 = 0x6_001C;
const FUNCTION: u32 = 0x6_0400;
const SCANLINE: u32 = 0x7_0000;
const TRANSCODER: u32 = 0x7_0008;
const FRAMES: u32 = 0x7_0040;
const FLIPS: u32 = 0x7_0044;
const CURSOR: u32 = 0x7_0080;
const CURSOR_LIVE: u32 = 0x7_00AC;
/// The first two watermarks: how full its share is kept.
const CURSOR_MARKS: [u32; 2] = [0x7_0140, 0x7_0144];
const CURSOR_ROOM: u32 = 0x7_017C;
/// Plane 1's; the others follow, 100h apart.
const PLANE: u32 = 0x7_0180;
const CONTROL: u32 = 0x4_4200;
/// Microseconds; any write begins at zero.
const CLOCK: u32 = 0x4_4070;

const ON: u32 = 1 << 31;
const ASYNCHRONOUS: u32 = 1 << 9;
/// Offsets in a plane: control, stride, position, size, offset, and the
/// address, whose write arms them all.
const PARTS: [u32; 6] = [0x00, 0x08, 0x0C, 0x10, 0x24, 0x1C];
const STRIDE: usize = 1;
const SIZE: usize = 3;
const SURFACE: usize = 5;
const LIVE: u32 = 0x2C;
const MARK: u32 = 0xC0;
const ROOM: u32 = 0xFC;

/// 60 pictures a second, in units of 100 ns.
const SECOND: u128 = 10_000_000;
const RATE: u128 = 60;

/// A plane, or the cursor: what it shows, and what it shows next.
#[derive(Clone, Default)]
struct Layer {
    live: [u32; 6],
    armed: Option<[u32; 6]>,
    /// A flip that does not wait for the blank, and when it was asked for.
    flying: Option<(u32, u64)>,
    flipped: bool,
}

#[derive(Clone, Default)]
struct Pipe {
    planes: [Layer; 7],
    cursor: Layer,
    /// Vertical blanks and flips counted.
    frames: u64,
    flips: u32,
}

/// One event's registers: status, mask, identity, enable.
#[derive(Clone)]
struct Events {
    mask: u32,
    identity: u32,
    /// An event that came while the last was not yet cleared.
    second: u32,
    enable: u32,
}

impl Events {
    const fn new() -> Events {
        Events { mask: !0, identity: 0, second: 0, enable: 0 }
    }
    fn raise(&mut self, bits: u32) {
        let bits = bits & !self.mask;
        self.second |= self.identity & bits;
        self.identity |= bits;
    }
    fn pending(&self) -> bool {
        self.identity & self.enable != 0
    }
    fn read(&self, offset: u32, status: u32) -> u32 {
        [status, self.mask, self.identity, self.enable][offset as usize / 4]
    }
    fn write(&mut self, offset: u32, value: u32) {
        match offset {
            4 => self.mask = value,
            8 => {
                self.identity &= !value | self.second;
                self.second &= !value;
            }
            12 => self.enable = value,
            _ => {}
        }
    }
}

/// What the planes and the cursor show.
#[derive(Clone, PartialEq, Debug)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Blue, green, red and nothing, a word each, rows from the top.
    pub pixels: Vec<u32>,
}

pub struct Display {
    pipes: [Pipe; 4],
    events: [Events; 4],
    ports: Events,
    on: bool,
    aux: [Channel; 9],
    /// The size a firmware lit on pipe A: the screen behind port A.
    lit: Option<(u32, u32)>,
    started: u64,
}

/// The event bits of a plane's flip and of its missing page.
fn flip_done(plane: usize) -> u32 {
    if plane < 4 { 1 << (3 + plane) } else { 1 << (16 + plane - 4) }
}
fn page_missing(plane: usize) -> u32 {
    if plane < 4 { 1 << (7 + plane) } else { 1 << (20 + plane - 4) }
}

/// Bytes of a pixel, if the format is one of colours in one plane.
fn depth(control: u32) -> Option<u32> {
    match control >> 23 & 0x1F {
        0b00100 | 0b01000 | 0b10100 => Some(4),
        0b01100 => Some(8),
        0b11000 => Some(1),
        0b11100 => Some(2),
        _ => None,
    }
}

/// Bytes across and rows of a tile; 64 bytes of a row for linear memory.
fn tile(control: u32) -> Option<(u32, u32)> {
    match control >> 10 & 7 {
        0 => Some((64, 1)),
        1 => Some((512, 8)),
        4 => Some((128, 32)),
        _ => None,
    }
}

/// Where a pixel's bytes lie from the surface's address on.
fn place(control: u32, stride: u32, x: u32, y: u32) -> u64 {
    let (across, rows) = tile(control).unwrap_or((64, 1));
    let (stride, x, y) = ((stride & 0x7FF) as u64 * across as u64, x as u64, y as u64);
    let (across, rows) = (across as u64, rows as u64);
    match rows {
        1 => y * stride + x,
        // Rows inside the tile.
        8 => y / rows * rows * stride + x / across * 4096 + y % rows * across + x % across,
        // Columns of 16 bytes.
        _ => y / rows * rows * stride + x / across * 4096 + x % across / 16 * 512 + y % rows * 16 + x % 16,
    }
}

/// Lines and columns of a square cursor, if the mode is one of 32 bits with
/// alpha; `None` for the other modes there are.
fn cursor_size(control: u32) -> Option<u32> {
    match control & 0x3F {
        0x22 => Some(128),
        0x23 => Some(256),
        0x27 => Some(64),
        _ => None,
    }
}

/// A sign and a magnitude.
fn signed(half: u32) -> i32 {
    let size = (half & 0x1FFF) as i32;
    if half & 0x8000 != 0 { -size } else { size }
}

fn breach(name: &'static str, place: &'static str, rule: &'static str, reg: u32, value: u32) -> Breach {
    Breach { name, place, rule, address: reg as u64, value: value as u64 }
}

impl Display {
    pub fn new() -> Display {
        Display {
            pipes: Default::default(),
            events: [const { Events::new() }; 4],
            ports: Events::new(),
            on: false,
            aux: Default::default(),
            lit: None,
            started: 0,
        }
    }

    /// As a firmware leaves it: a picture of `width` by `height` from
    /// address 0 of the global table, on plane 1 of pipe A and port A.
    pub fn light(&mut self, regs: &mut Registers, width: u32, height: u32) {
        let (across, down) = sink::totals(width, height);
        let half = |high: u32, low: u32| (high - 1) << 16 | (low - 1);
        for (reg, value) in [
            (TIMINGS, half(across, width)),
            (V_TOTAL, half(down, height)),
            (SOURCE, half(width, height)),
            // Port A, DisplayPort.
            (FUNCTION, ON | 1 << 27 | 2 << 24),
            (TRANSCODER, ON | 1 << 30),
            (PLANE, ON | 0b01000 << 23),
            (PLANE + PARTS[STRIDE], width.div_ceil(16)),
            (PLANE + PARTS[SIZE], half(height, width)),
            // The display's buffer: 32 blocks for the cursor, the first
            // half for the plane.
            (CURSOR_ROOM, 0x1F << 16),
            (PLANE + ROOM, 0x3FF << 16 | 0x20),
            // 160 blocks and 2 lines, as before an OS (12:302); one that is
            // off is like the first (Rocket Lake's volume 5).
            (PLANE + MARK, ON | 2 << 14 | 160),
            (CURSOR_MARKS[0], ON | 8),
            (CURSOR_MARKS[1], 8),
        ] {
            regs.set(reg, value);
        }
        self.lit = Some((width, height));
        self.settle(regs);
    }

    /// Everything shown is what the registers say.
    pub fn settle(&mut self, regs: &Registers) {
        for (p, pipe) in self.pipes.iter_mut().enumerate() {
            let base = p as u32 * PIPE;
            for (n, plane) in pipe.planes.iter_mut().enumerate() {
                plane.live = PARTS.map(|part| regs.get(base + PLANE + n as u32 * 0x100 + part));
            }
            pipe.cursor.live = cursor(regs, base);
        }
    }

    /// Lines passed since time began, and lines of a picture; `None` where
    /// the pipe is off.
    fn beam(regs: &Registers, pipe: usize, now: u64) -> Option<(u64, u64, u64)> {
        let base = pipe as u32 * PIPE;
        if regs.get(base + TRANSCODER) & ON == 0 {
            return None;
        }
        let v = regs.get(base + V_TOTAL);
        let (total, active) = ((v >> 16 & 0x1FFF) as u64 + 1, (v & 0x1FFF) as u64 + 1);
        (total > active).then(|| ((now as u128 * RATE * total as u128 / SECOND) as u64, total, active))
    }

    /// Lets the beam get to where it is at `now`.
    pub fn tick(&mut self, now: u64, regs: &Registers, memory: &Memory, log: &mut Log) {
        for p in 0..4 {
            let Some((lines, total, active)) = Self::beam(regs, p, now) else { continue };
            let pipe = &mut self.pipes[p];
            let mut events = 0;
            for (n, plane) in pipe.planes.iter_mut().enumerate() {
                if let Some((surface, at)) = plane.flying {
                    if now > at {
                        plane.live[SURFACE] = surface;
                        plane.flying = None;
                        events |= flip_done(n);
                    }
                }
            }
            let frames = (lines + total - active) / total;
            if frames != pipe.frames {
                pipe.frames = frames;
                // The blank as the pipe and as the transcoder have it, and
                // the sync within.
                events |= 1 | 1 << 1 | 1 << 19;
                for (n, plane) in pipe.planes.iter_mut().enumerate() {
                    if let Some(next) = plane.armed.take() {
                        plane.live = next;
                        if core::mem::take(&mut plane.flipped) {
                            events |= flip_done(n);
                        }
                    }
                    if let Some(at) = missing(plane, memory) {
                        events |= page_missing(n);
                        log.note(Breach { name: "Plane", place: "2c1:362", rule: "a plane reads a page that is not there", address: at, value: n as u64 + 1 });
                    }
                }
                if let Some(next) = pipe.cursor.armed.take() {
                    pipe.cursor.live = next;
                }
                let base = pipe.cursor.live[SURFACE] as u64;
                let size = cursor_size(pipe.cursor.live[0]).unwrap_or(0) as u64;
                if let Some(at) = (base..base + size * size * 4).step_by(4096).find(|at| !present(memory, *at)) {
                    events |= 1 << 11;
                    log.note(Breach { name: "Cursor", place: "2c1:362", rule: "the cursor reads a page that is not there", address: at, value: 0 });
                }
            }
            self.events[p].raise(events);
        }
    }

    /// Whether the display asks for the processor.
    pub fn pending(&self) -> bool {
        self.on && self.sources() != 0
    }
    fn sources(&self) -> u32 {
        let pipes = self.events.iter().enumerate().fold(0, |all, (p, e)| all | u32::from(e.pending()) << (16 + p));
        pipes | u32::from(self.ports.pending()) << 20
    }

    pub fn read(&mut self, reg: u32, now: u64, regs: &Registers) -> Option<u32> {
        if let Some(i) = channel::find(reg) {
            return Some(self.aux[i].read(reg & 0xFF));
        }
        let p = (reg >> 12 & 3) as usize;
        Some(match reg {
            CLOCK => (now.saturating_sub(self.started) / 10) as u32,
            CONTROL => u32::from(self.on) << 31 | self.sources(),
            0x4_4400..=0x4_443F => {
                let p = (reg >> 4 & 3) as usize;
                let blank = Self::beam(regs, p, now).is_some_and(|(lines, total, active)| lines % total >= active);
                self.events[p].read(reg & 0xF, if blank { 1 | 1 << 19 } else { 0 })
            }
            0x4_4440..=0x4_444F => self.ports.read(reg & 0xF, 0),
            channel::POWER | channel::POWER_2 => regs.get(reg) | (regs.get(channel::POWER) | regs.get(channel::POWER_2)) >> 1 & 0x1555_5555,
            0x7_0000..=0x7_3FFF => match reg - p as u32 * PIPE {
                SCANLINE => Self::beam(regs, p, now).map_or(0, |(lines, total, _)| (lines % total) as u32),
                FRAMES => self.pipes[p].frames as u32,
                FLIPS => self.pipes[p].flips,
                CURSOR_LIVE => self.pipes[p].cursor.live[SURFACE],
                own => match plane(own) {
                    Some((n, LIVE)) => self.pipes[p].planes[n].live[SURFACE],
                    _ => regs.get(reg),
                },
            },
            _ => return None,
        })
    }

    pub fn write(&mut self, reg: u32, value: u32, now: u64, regs: &mut Registers, log: &mut Log) -> bool {
        if let Some(i) = channel::find(reg) {
            let powered = (regs.get(channel::POWER) | regs.get(channel::POWER_2)) >> (2 * i + 1) & 1 != 0;
            let screen = self.lit.filter(|_| i == 0);
            if self.aux[i].write(reg, value, powered, screen, log) {
                self.ports.raise(channel::done(i));
            }
            return true;
        }
        let p = (reg >> 12 & 3) as usize;
        let base = p as u32 * PIPE;
        match reg {
            CLOCK => self.started = now,
            CONTROL => self.on = value & ON != 0,
            0x4_4400..=0x4_443F => self.events[(reg >> 4 & 3) as usize].write(reg & 0xF, value),
            0x4_4440..=0x4_444F => self.ports.write(reg & 0xF, value),
            0x6_0000..=0x6_3FFF => {
                let own = reg - base;
                let fixed = match own {
                    TIMINGS..=0x6_0014 => true,
                    FUNCTION => (value ^ regs.get(reg)) & 0x7F00_0000 != 0,
                    _ => false,
                };
                if fixed && regs.get(base + TRANSCODER) & ON != 0 && regs.get(reg) != value {
                    log.note(breach("Transcoder", "2c2:1397", "timings and the port are not changed while the transcoder runs", reg, value));
                }
                regs.set(reg, value);
            }
            0x7_0000..=0x7_3FFF => {
                let own = reg - base;
                if matches!(own, SCANLINE | FRAMES | FLIPS | CURSOR_LIVE) || plane(own).is_some_and(|(_, part)| part == LIVE) {
                    return true;
                }
                regs.set(reg, value);
                let lit = regs.get(base + TRANSCODER) & ON != 0;
                if (CURSOR..CURSOR + 12).contains(&own) {
                    self.cursor(p, own - CURSOR, lit, regs, log);
                } else if let Some((n, part)) = plane(own) {
                    if PARTS.contains(&part) {
                        self.plane(p, n, part, lit, now, regs, log);
                    }
                }
            }
            _ => return false,
        }
        true
    }

    /// A plane's register was written.
    fn plane(&mut self, p: usize, n: usize, part: u32, lit: bool, now: u64, regs: &Registers, log: &mut Log) {
        let base = p as u32 * PIPE;
        let next = PARTS.map(|part| regs.get(base + PLANE + n as u32 * 0x100 + part));
        let flip = part == PARTS[SURFACE];
        let layer = &mut self.pipes[p].planes[n];
        if flip {
            check_plane(&next, base, n, regs, log);
        }
        if !lit {
            // Nothing to wait for.
            layer.live = next;
        } else if flip && next[0] & ASYNCHRONOUS != 0 && layer.live[0] & ON != 0 {
            let reg = base + PLANE + n as u32 * 0x100 + part;
            if layer.flying.is_some() {
                log.note(breach("PLANE_SURF", "2c2:752", "each flip at once waits for the last one's end", reg, next[SURFACE]));
            }
            if (next[0] ^ layer.live[0]) & !ASYNCHRONOUS != 0 || next[1..SURFACE] != layer.live[1..SURFACE] {
                log.note(breach("PLANE_SURF", "2c2:751", "a flip at once changes the address only", reg, next[SURFACE]));
            }
            layer.flying = Some((next[SURFACE], now));
        } else if flip || layer.live[0] & ON == 0 {
            if layer.live[0] & ON == 0 && next[0] & ON == 0 {
                layer.live = next;
            } else {
                layer.armed = Some(next);
                layer.flipped |= flip;
            }
        }
        if flip {
            if n == 0 {
                self.pipes[p].flips = self.pipes[p].flips.wrapping_add(1);
            }
            if !lit || self.pipes[p].planes[n].live[0] & ON == 0 && next[0] & ON == 0 {
                self.events[p].raise(flip_done(n));
            }
        }
    }

    fn cursor(&mut self, p: usize, part: u32, lit: bool, regs: &Registers, log: &mut Log) {
        let base = p as u32 * PIPE;
        let next = cursor(regs, base);
        let layer = &mut self.pipes[p].cursor;
        let arms = part == 4;
        if arms {
            check_cursor(&next, base, regs, log);
        }
        if !lit {
            layer.live = next;
        } else if arms || layer.live[0] & 0x3F == 0 {
            layer.armed = Some(next);
        }
    }

    /// What pipe A shows now, for formats of 32 bits.
    pub fn picture(&self, regs: &Registers, memory: &Memory) -> Option<Picture> {
        if regs.get(TRANSCODER) & ON == 0 {
            return None;
        }
        let size = regs.get(SOURCE);
        let (width, height) = ((size >> 16 & 0x1FFF) + 1, (size & 0x1FFF) + 1);
        let mut pixels = alloc::vec![0; (width * height) as usize];
        let word = |at: u64| {
            let entry = memory.global_entry((at >> 12) as u32 & 0xF_FFFF);
            if entry & 1 != 0 { memory.word((entry & 0x3FFF_FFFF_F000) | at & 0xFFC) } else { 0 }
        };
        for plane in &self.pipes[0].planes {
            let [control, stride, position, size, offset, surface] = plane.live;
            if control & ON == 0 || depth(control) != Some(4) {
                continue;
            }
            for y in 0..(size >> 16 & 0x1FFF) + 1 {
                for x in 0..(size & 0x1FFF) + 1 {
                    let (to_x, to_y) = (x + (position & 0x1FFF), y + (position >> 16 & 0x1FFF));
                    if to_x < width && to_y < height {
                        let from = place(control, stride, (x + (offset & 0x1FFF)) * 4, y + (offset >> 16 & 0x1FFF));
                        let mut pixel = word((surface & !0xFFF) as u64 + from);
                        if control & 1 << 20 != 0 {
                            pixel = pixel & 0xFF00 | pixel >> 16 & 0xFF | (pixel & 0xFF) << 16;
                        }
                        pixels[(to_y * width + to_x) as usize] = pixel & 0xFF_FFFF;
                    }
                }
            }
        }
        let [control, _, position, .., surface] = self.pipes[0].cursor.live;
        let side = cursor_size(control).unwrap_or(0);
        let (left, top) = (signed(position), signed(position >> 16));
        for i in 0..side * side {
            let (x, y) = (left + (i % side) as i32, top + (i / side) as i32);
            if x >= 0 && y >= 0 && (x as u32) < width && (y as u32) < height {
                let over = word((surface & !0xFFF) as u64 + i as u64 * 4);
                let under = &mut pixels[(y as u32 * width + x as u32) as usize];
                // The cursor's colours are multiplied by its alpha already.
                let keep = 255 - (over >> 24);
                *under = [0, 8, 16].iter().fold(0, |all, s| {
                    let channel = (over >> s & 0xFF) + ((*under >> s & 0xFF) * keep + 127) / 255;
                    all | channel.min(255) << s
                });
            }
        }
        Some(Picture { width, height, pixels })
    }
}

/// The plane an offset of pipe A belongs to, and the offset in it.
fn plane(own: u32) -> Option<(usize, u32)> {
    let from = own.checked_sub(PLANE)?;
    (from < 0x700).then_some((from as usize >> 8, from & 0xFF))
}

/// The cursor in a plane's order: control, position, address.
fn cursor(regs: &Registers, base: u32) -> [u32; 6] {
    let [control, address, position] = [0, 4, 8].map(|part| regs.get(base + CURSOR + part));
    [control, 0, position, 0, 0, address]
}

fn present(memory: &Memory, at: u64) -> bool {
    memory.global_entry((at >> 12) as u32 & 0xF_FFFF) & 1 != 0
}

/// The first page a plane that is on reads and does not find.
fn missing(plane: &Layer, memory: &Memory) -> Option<u64> {
    let [control, stride, _, size, _, surface] = plane.live;
    if control & ON == 0 {
        return None;
    }
    let (across, rows) = tile(control)?;
    let lines = ((size >> 16 & 0x1FFF) + 1).next_multiple_of(rows) as u64;
    let bytes = lines * (stride & 0x7FF) as u64 * across as u64;
    let from = (surface & !0xFFF) as u64;
    (from..from + bytes).step_by(4096).find(|at| !present(memory, *at))
}

/// Whether a watermark is on, and within a share of the display's buffer.
fn marks(value: u32, (from, to): (u32, u32)) -> bool {
    value & ON != 0 && (1..=(to + 1).saturating_sub(from)).contains(&(value & 0x7FF))
}

/// The first and last block of the display's buffer.
fn room(value: u32) -> (u32, u32) {
    (value & 0x7FF, value >> 16 & 0x7FF)
}

fn check_plane(next: &[u32; 6], base: u32, n: usize, regs: &Registers, log: &mut Log) {
    let [control, stride, position, size, _, surface] = *next;
    let reg = base + PLANE + n as u32 * 0x100;
    let mut need = |kept: bool, name, place, rule, part: usize| {
        if !kept {
            log.note(breach(name, place, rule, reg + PARTS[part], next[part]));
        }
    };
    need(surface & 0xFF7 == 0, "PLANE_SURF", "2c2:842", "a surface begins on a page", SURFACE);
    if control & ON == 0 {
        return;
    }
    let Some((across, _)) = tile(control) else {
        return need(false, "PLANE_CTL", "2c2:751", "this kind of tiles is reserved", 0);
    };
    need(control & 1 << 5 == 0 && control & 1 << 2 == 0, "PLANE_CTL", "2c2:753", "a reserved bit is set", 0);
    need(stride >> 11 == 0 && stride != 0, "PLANE_STRIDE", "2c2:835", "the stride is reserved or nothing", STRIDE);
    if let Some(bytes) = depth(control) {
        // At most 8K pixels.
        need((stride & 0x7FF) * across <= 8192 * bytes, "PLANE_STRIDE", "2c2:835", "the stride is more than 8K pixels", STRIDE);
    }
    let source = regs.get(base + SOURCE);
    let fits = |high: u32| {
        let half = |v: u32| if high != 0 { v >> 16 & 0x1FFF } else { v & 0x1FFF };
        // The source has its width above, the plane its height.
        half(position) + half(size) <= if high != 0 { source & 0x1FFF } else { source >> 16 & 0x1FFF }
    };
    need(fits(0) && fits(1), "PLANE_SIZE", "2c2:830", "the plane lies inside the pipe's picture", SIZE);
    let mine = room(regs.get(reg + ROOM));
    need(mine.1 >= mine.0 + 7, "PLANE_BUF_CFG", "12:297", "a plane has at least 8 blocks of the display's buffer", 0);
    need(marks(regs.get(reg + MARK), mine), "PLANE_WM", "12:423", "a plane that is on has a watermark within its share", 0);
    let mut others = (0..7).filter(|i| *i != n as u32).map(|i| (regs.get(base + PLANE + i * 0x100) & ON != 0, regs.get(base + PLANE + i * 0x100 + ROOM)));
    let apart = |other: (u32, u32)| other.1 < mine.0 || mine.1 < other.0;
    need(others.all(|(on, other)| !on || apart(room(other))), "PLANE_BUF_CFG", "12:297", "the shares of planes do not overlap", 0);
}

fn check_cursor(next: &[u32; 6], base: u32, regs: &Registers, log: &mut Log) {
    let [control, _, position, .., address] = *next;
    let mut need = |kept: bool, name, place, rule, part: u32, value: u32| {
        if !kept {
            log.note(breach(name, place, rule, base + CURSOR + part, value));
        }
    };
    need(address & 0xFFF == 0, "CUR_BASE", "2c1:303", "the cursor begins on a page", 4, address);
    let mode = control & 0x3F;
    if mode == 0 {
        return;
    }
    need(matches!(mode, 2..=7 | 0x22..=0x27), "CUR_CTL", "2c1:313", "this mode is reserved", 0, control);
    let side = match mode & 7 {
        2 | 5 if mode != 5 => 128,
        3 | 6 if mode != 6 => 256,
        _ => 64,
    };
    let source = regs.get(base + SOURCE);
    let (width, height) = ((source >> 16 & 0x1FFF) as i32 + 1, (source & 0x1FFF) as i32 + 1);
    let (x, y) = (signed(position), signed(position >> 16));
    need(position & 0x6000_6000 == 0, "CUR_POS", "2c1:320", "a reserved bit is set", 8, position);
    need(x + side > 0 && y + side > 0 && x < width && y < height, "CUR_POS", "2c1:319", "one pixel of the cursor is on the picture", 8, position);
    let (from, to) = room(regs.get(base + CURSOR_ROOM));
    need(to >= from + 7, "CUR_BUF_CFG", "12:297", "the cursor has at least 8 blocks of the display's buffer", 0, control);
    let [first, second] = CURSOR_MARKS.map(|reg| regs.get(base + reg));
    need(marks(first, (from, to)), "CUR_WM", "12:423", "a cursor that is on has a watermark within its share", 0, control);
    need(second & ON != 0 || second == first & !ON, "CUR_WM", "Rocket Lake 5", "a second watermark that is off is like the first", 0, control);
}
