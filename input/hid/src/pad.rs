//! Gamepads and joysticks as XInput shows them: [`Pad::new`] looks once for
//! the controls in a descriptor, [`Pad::read`] turns each input report into a
//! [`State`], [`Pad::rumble`] builds the output report of the pads whose
//! motors are known. Reading allocates nothing and takes a time bounded by
//! the report's length, so an interrupt may do it.
//!
//! * The pad is the first Game Pad or Joystick application collection with a
//!   button, an X or a Y, whatever is nested in it. Of its report IDs, the
//!   one with X and Y, then the most buttons, is read; the others are not.
//! * Which axes are the right stick and the triggers follows from which exist
//!   ([`LAYOUTS`]); what a button's number means, from that or the USB ID
//!   ([`KNOWN`]). Of two fields for the same axis, the first counts.
//! * Relative axes, and those whose range is empty, are as if not there.

use alloc::vec::Vec;

use crate::{CONSTANT, Descriptor, Field, Kind, VARIABLE};

#[cfg(test)]
#[path = "pad_tests.rs"]
mod tests;

/// XInput's state. Right and up are positive; a control the pad lacks is 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub left_x: i16,
    pub left_y: i16,
    pub right_x: i16,
    pub right_y: i16,
}

const UP: u32 = 1;
const DOWN: u32 = 2;
const LEFT: u32 = 4;
const RIGHT: u32 = 8;
const START: u32 = 0x10;
const BACK: u32 = 0x20;
const LS: u32 = 0x40;
const RS: u32 = 0x80;
const LB: u32 = 0x100;
const RB: u32 = 0x200;
const GUIDE: u32 = 0x400;
const A: u32 = 0x1000;
const B: u32 = 0x2000;
const X: u32 = 0x4000;
const Y: u32 = 0x8000;
/// The triggers' own buttons, above XInput's 16 bits: they count where the trigger has no axis.
const LT: u32 = 1 << 16;
const RT: u32 = 1 << 17;

/// What the buttons mean, from number 1 (0: nothing).
type Order = &'static [u32];
const USUAL: Order = &[X, A, B, Y, LB, RB, LT, RT, BACK, START, LS, RS, GUIDE];
const MODERN: Order = &[A, B, 0, X, Y, 0, LB, RB, LT, RT, BACK, START, GUIDE, LS, RS];
const STICK: Order = &[A, B, X, Y, LB, RB, BACK, START, LS, RS];
const OLD: Order = &[Y, B, A, X, LB, RB, LT, RT, BACK, START, LS, RS];

/// A hat's eight positions, clockwise from up.
const HAT: [u32; 8] = [UP, UP | RIGHT, RIGHT, DOWN | RIGHT, DOWN, DOWN | LEFT, LEFT, UP | LEFT];

const DESKTOP: u16 = 1;
const SIMULATION: u16 = 2;
const BUTTON: u16 = 9;
/// Generic Desktop's collections.
const JOYSTICK: u16 = 4;
const GAME_PAD: u16 = 5;
/// [`Collection::kind`](crate::Collection::kind)
const APPLICATION: u8 = 1;
/// [`Field::flags`]
const RELATIVE: u16 = 4;

/// Page and usage of each axis, by its number below.
const AXES: [(u16, u16); 9] = [
    (DESKTOP, 0x30),
    (DESKTOP, 0x31),
    (DESKTOP, 0x32),
    (DESKTOP, 0x33),
    (DESKTOP, 0x34),
    (DESKTOP, 0x35),
    (SIMULATION, 0xC5),
    (SIMULATION, 0xC4),
    (DESKTOP, 0x39),
];
const AX: usize = 0;
const AY: usize = 1;
const AZ: usize = 2;
const RX: usize = 3;
const RY: usize = 4;
const RZ: usize = 5;
const BRAKE: usize = 6;
const ACCELERATOR: usize = 7;
const AHAT: usize = 8;
/// No axis.
const NO: usize = 9;

/// Where the right stick and the triggers are.
struct Layout {
    needs: &'static [usize],
    /// X and Y.
    right: [usize; 2],
    /// Left and right.
    triggers: [usize; 2],
    /// One axis for both triggers: the left one above its centre, the right one below.
    both: usize,
    order: Order,
}

/// The first whose axes are all there is a game pad's.
const LAYOUTS: [Layout; 8] = [
    Layout { needs: &[BRAKE, ACCELERATOR, AZ, RZ], right: [AZ, RZ], triggers: [BRAKE, ACCELERATOR], both: NO, order: MODERN },
    Layout { needs: &[BRAKE, ACCELERATOR, RX, RY], right: [RX, RY], triggers: [BRAKE, ACCELERATOR], both: NO, order: MODERN },
    Layout { needs: &[BRAKE, ACCELERATOR], right: [NO, NO], triggers: [BRAKE, ACCELERATOR], both: NO, order: MODERN },
    Layout { needs: &[AZ, RZ, RX, RY], right: [AZ, RZ], triggers: [RX, RY], both: NO, order: USUAL },
    Layout { needs: &[AZ, RZ], right: [AZ, RZ], triggers: [NO, NO], both: NO, order: USUAL },
    Layout { needs: &[RX, RY, AZ], right: [RX, RY], triggers: [NO, NO], both: AZ, order: USUAL },
    Layout { needs: &[RX, RY], right: [RX, RY], triggers: [NO, NO], both: NO, order: USUAL },
    Layout { needs: &[], right: [NO, NO], triggers: [NO, NO], both: NO, order: USUAL },
];
/// A joystick's: its twist is the right stick's X.
const TWIST: Layout = Layout { needs: &[], right: [RZ, NO], triggers: [NO, NO], both: NO, order: STICK };

/// The longest output report [`Pad::rumble`] writes: a device whose report is
/// longer is not the pad it says it is, and has no motors here.
pub const MAX_OUTPUT: usize = 64;

/// An output report that sets two motors of 8 bits.
#[derive(Clone, Copy, Debug)]
struct Motors {
    id: u8,
    /// Byte 1: which of the report's parts count, only the motors.
    flags: u8,
    /// The bytes of the right, fast motor and of the left, slow one.
    high: usize,
    low: usize,
}

const DS4: Option<Motors> = Some(Motors { id: 5, flags: 1, high: 4, low: 5 });
const DUALSENSE: Option<Motors> = Some(Motors { id: 2, flags: 3, high: 3, low: 4 });

/// Pads known by USB vendor and product: game pads, even those that call themselves joysticks.
const KNOWN: [((u16, u16), Order, Option<Motors>); 9] = [
    ((0x0079, 0x0006), OLD, None),
    ((0x046D, 0xC216), USUAL, None), // Logitech F310, F510 and F710 in D mode
    ((0x046D, 0xC218), USUAL, None),
    ((0x046D, 0xC219), USUAL, None),
    ((0x054C, 0x05C4), USUAL, DS4), // DualShock 4, its second version, its dongle
    ((0x054C, 0x09CC), USUAL, DS4),
    ((0x054C, 0x0BA0), USUAL, DS4),
    ((0x054C, 0x0CE6), USUAL, DUALSENSE), // DualSense, DualSense Edge
    ((0x054C, 0x0DF2), USUAL, DUALSENSE),
];

/// A value: its field in [`Pad::fields`], its place in the field.
type Place = (u16, u16);

/// Where a pad's controls are in its report.
#[derive(Clone, Debug)]
pub struct Pad {
    /// Report ID, 0: none.
    id: u8,
    /// Of that report, with the ID.
    bytes: usize,
    longest: usize,
    joystick: bool,
    fields: Vec<Field>,
    /// X and Y of the left stick, then of the right one.
    sticks: [Option<Place>; 4],
    triggers: [Option<Place>; 2],
    both: Option<Place>,
    hat: Option<Place>,
    /// Buttons with a bit of their own, and what each means.
    switches: Vec<(Place, u32)>,
    /// The fields that list the buttons held.
    arrays: Vec<u16>,
    order: Order,
    /// And the bytes of their report.
    motors: Option<(Motors, usize)>,
}

/// `at` of `range` as a trigger, rounded to nearest: 8 bits a pad widened come back as they were.
fn trigger(at: i64, range: i64) -> u8 {
    ((at.clamp(0, range) * 255 + range / 2) / range) as u8
}

/// A logical value or limit: unsigned unless the minimum is negative.
fn wide(f: &Field, v: i32) -> i64 {
    if f.logical.0 < 0 { i64::from(v) } else { i64::from(v as u32) }
}

/// The axis of a usage in a field that can hold one.
fn axis(f: &Field, usage: u16) -> Option<usize> {
    let fit = f.flags & (VARIABLE | RELATIVE) == VARIABLE && wide(f, f.logical.0) < wide(f, f.logical.1);
    AXES.iter().position(|&a| fit && a == (f.page, usage))
}

/// What a button means.
fn switch(order: Order, page: u16, usage: u16) -> u32 {
    match (page, usage) {
        (BUTTON, 1..) => order.get(usize::from(usage) - 1).copied().unwrap_or(0),
        (DESKTOP, 0x90) => UP,
        (DESKTOP, 0x91) => DOWN,
        (DESKTOP, 0x92) => RIGHT,
        (DESKTOP, 0x93) => LEFT,
        (DESKTOP, 0x85) => GUIDE, // System Main Menu
        _ => 0,
    }
}

/// A button's part of [`score`]: more than all other axes', less than X's or Y's.
const ONE_BUTTON: u64 = 1 << 20;

/// How much of a pad a field is; 0: nothing.
fn score(f: &Field) -> u64 {
    let one = |&u: &u16| match (axis(f, u), f.page, u) {
        (Some(AX | AY), ..) => 1 << 40,
        (None, BUTTON, 1..) | (None, DESKTOP, 0x90..=0x93) => ONE_BUTTON,
        (Some(_), ..) | (None, DESKTOP, 0x85) => 1,
        _ => 0,
    };
    f.usages.iter().map(one).sum()
}

impl Pad {
    /// None: not a game pad or joystick we can use.
    pub fn new(vendor: u16, product: u16, d: &Descriptor) -> Option<Pad> {
        // The outermost pad around each collection, itself included.
        let mut pads: Vec<Option<usize>> = Vec::with_capacity(d.collections.len());
        for (i, c) in d.collections.iter().enumerate() {
            let outer = c.parent.and_then(|p| *pads.get(usize::from(p))?);
            let pad = c.kind == APPLICATION && c.page == DESKTOP && matches!(c.usage, JOYSTICK | GAME_PAD);
            pads.push(outer.or(pad.then_some(i)));
        }
        let pad_of = |f: &Field| pads.get(usize::from(f.collection)).copied().flatten();
        let inputs = || d.fields.iter().filter(|f| f.kind == Kind::Input && f.flags & CONSTANT == 0);
        let first = inputs().find(|f| pad_of(f).is_some() && score(f) >= ONE_BUTTON)?;
        let pad = pad_of(first)?;

        let mut scores = [0; 256];
        let mut id = first.id;
        inputs().filter(|f| pad_of(f) == Some(pad)).for_each(|f| scores[usize::from(f.id)] += score(f));
        for f in inputs().filter(|f| scores[usize::from(f.id)] > 0) {
            if scores[usize::from(f.id)] > scores[usize::from(id)] {
                id = f.id;
            }
        }
        let fields: Vec<Field> = inputs().filter(|f| f.id == id && pad_of(f) == Some(pad) && score(f) > 0).cloned().collect();

        // Values past a field's last usage repeat it, so the usages are enough.
        let values = || (0u16..).zip(&fields).filter(|(_, f)| f.flags & VARIABLE != 0).flat_map(|(k, f)| (0..f.count).zip(&f.usages).map(move |(i, &u)| ((k, i), f, u)));
        let mut axes: [Option<Place>; NO + 1] = [None; NO + 1];
        for (place, f, usage) in values() {
            if let Some(a) = axis(f, usage) {
                axes[a].get_or_insert(place);
            }
        }
        let joystick = d.collections[pad].usage == JOYSTICK;
        let known = KNOWN.iter().find(|k| k.0 == (vendor, product));
        let layout = if known.is_none() && joystick { &TWIST } else { LAYOUTS.iter().find(|l| l.needs.iter().all(|&a| axes[a].is_some()))? };
        let order = known.map_or(layout.order, |k| k.1);
        let switches = values().map(|(place, f, usage)| (place, switch(order, f.page, usage))).filter(|s| s.1 != 0).collect();
        let arrays = (0u16..).zip(&fields).filter(|(_, f)| f.flags & VARIABLE == 0).map(|(k, _)| k).collect();
        let motors = known.and_then(|k| k.2).map(|m| (m, d.report_bytes(Kind::Output, m.id))).filter(|&(m, bytes)| bytes > m.high.max(m.low) && bytes <= MAX_OUTPUT);
        Some(Pad {
            id,
            bytes: d.report_bytes(Kind::Input, id),
            longest: (0..=255).map(|id| d.report_bytes(Kind::Input, id)).max()?,
            joystick,
            sticks: [AX, AY, layout.right[0], layout.right[1]].map(|a| axes[a]),
            triggers: layout.triggers.map(|a| axes[a]),
            both: axes[layout.both],
            hat: axes[AHAT],
            switches,
            arrays,
            order,
            motors,
            fields,
        })
    }

    /// None: a report of another ID, or one shorter than the descriptor says.
    pub fn read(&self, report: &[u8]) -> Option<State> {
        if report.len() < self.bytes || (self.id != 0 && report.first() != Some(&self.id)) {
            return None;
        }
        let mut held = 0;
        for &((field, i), meaning) in &self.switches {
            if self.fields[usize::from(field)].get(report, i)? != 0 {
                held |= meaning;
            }
        }
        for f in self.arrays.iter().map(|&k| &self.fields[usize::from(k)]) {
            for i in 0..f.count {
                held |= f.array_usage(f.get(report, i)?).map_or(0, |u| switch(self.order, f.page, u));
            }
        }
        if let Some((at, range)) = self.axis(report, self.hat) {
            // A hat of four positions has every other one.
            held |= usize::try_from(if range == 3 { at * 2 } else { at }).ok().and_then(|p| HAT.get(p)).copied().unwrap_or(0);
        }

        let stick = |i: usize| self.axis(report, self.sticks[i]).map_or(0, |(at, range)| (at.clamp(0, range) * 65535 / range - 32768) as i16);
        // HID's Y grows downwards; an absent one stays 0.
        let flipped = |i: usize| if self.sticks[i].is_some() { !stick(i) } else { 0 };
        let mut triggers = [LT, RT].map(|t| if held & t != 0 { 255 } else { 0 });
        for (value, &place) in triggers.iter_mut().zip(&self.triggers) {
            if let Some((at, range)) = self.axis(report, place) {
                *value = trigger(at, range);
            }
        }
        if let Some((at, range)) = self.axis(report, self.both) {
            // A range without a middle value has two that are the centre.
            let half = (range / 2).max(1);
            triggers = [at - (range + 1) / 2, range / 2 - at].map(|v| trigger(v, half));
        }
        Some(State {
            buttons: held as u16,
            left_trigger: triggers[0],
            right_trigger: triggers[1],
            left_x: stick(0),
            left_y: flipped(1),
            right_x: stick(2),
            right_y: flipped(3),
        })
    }

    /// Whether the device calls itself a joystick, not a game pad.
    pub fn is_joystick(&self) -> bool {
        self.joystick
    }

    /// Bytes of the longest input report in the whole descriptor, with its ID.
    pub fn report_bytes(&self) -> usize {
        self.longest
    }

    /// Writes the output report that sets the slow (left) and the fast (right) motor; its length.
    /// None: no motors known, or `out` is shorter than the report.
    pub fn rumble(&self, low: u16, high: u16, out: &mut [u8]) -> Option<usize> {
        let (m, bytes) = self.motors?;
        let out = out.get_mut(..bytes)?;
        // The weakest rumble is still one.
        let short = |v: u16| ((v >> 8) as u8).max(u8::from(v != 0));
        out.fill(0);
        (out[0], out[1], out[m.high], out[m.low]) = (m.id, m.flags, short(high), short(low));
        Some(bytes)
    }

    pub fn can_rumble(&self) -> bool {
        self.motors.is_some()
    }

    /// An axis's value above its minimum (beyond the range if it is a null value) and its range, above 0.
    fn axis(&self, report: &[u8], place: Option<Place>) -> Option<(i64, i64)> {
        let (field, i) = place?;
        let f = &self.fields[usize::from(field)];
        let min = wide(f, f.logical.0);
        Some((wide(f, f.get(report, i)?) - min, wide(f, f.logical.1) - min))
    }
}
