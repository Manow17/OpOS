//! Host tests: pads of every layout, with every value of every control
//! checked by itself against the formula; then what is no pad, and hostile
//! descriptors and reports.

use super::*;
use crate::parse;

/// Generic Desktop, Game Pad, application.
const PAD: &[u8] = &[0x05, 0x01, 0x09, 0x05, 0xA1, 0x01];
const JOY: &[u8] = &[0x05, 0x01, 0x09, 0x04, 0xA1, 0x01];
const END: &[u8] = &[0xC0];
/// 0 to 7 with a null state, in 4 bits.
const HAT4: &[u8] = &[0x05, 0x01, 0x09, 0x39, 0x15, 0x00, 0x25, 0x07, 0x35, 0x00, 0x46, 0x3B, 0x01, 0x65, 0x14, 0x75, 0x04, 0x95, 0x01, 0x81, 0x42, 0x65, 0x00, 0x45, 0x00];
const PADDING4: &[u8] = &[0x75, 0x04, 0x95, 0x01, 0x81, 0x03];

/// Buttons 1 to `n`, a bit each, and `padding` bits.
fn buttons(n: u8, padding: u8) -> Vec<u8> {
    let mut d = vec![0x05, 0x09, 0x19, 0x01, 0x29, n, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, n, 0x81, 0x02];
    if padding != 0 {
        d.extend([0x75, padding, 0x95, 0x01, 0x81, 0x03]);
    }
    d
}

/// Axes of 8 bits, 0 to 255, on Generic Desktop.
fn bytes(usages: &[u8]) -> Vec<u8> {
    let mut d = vec![0x05, 0x01];
    d.extend(usages.iter().flat_map(|&u| [0x09, u]));
    d.extend([0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, usages.len() as u8, 0x81, 0x02]);
    d
}

/// Bits in a report, the ID's included: the first, and how many.
type Bits = (usize, usize);

/// A pad and where its controls are.
struct Model {
    name: &'static str,
    usb: (u16, u16),
    descriptor: Vec<u8>,
    id: u8,
    bytes: usize,
    order: Order,
    buttons: usize,
    hat: Bits,
    /// The value for up, and one for no direction.
    hat_values: (u32, u32),
    sticks: [Option<Bits>; 4],
    signed: bool,
    triggers: [Option<Bits>; 2],
}

fn models() -> Vec<Model> {
    let four = |first: usize, bits: usize| [0, 1, 2, 3].map(|i| Some((first + i * bits, bits)));
    vec![
        Model {
            name: "hid",
            usb: (0x1209, 1),
            descriptor: [
                PAD,
                &buttons(13, 3),
                HAT4,
                PADDING4,
                &[0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x35, 0x16, 0x00, 0x80, 0x26, 0xFF, 0x7F, 0x75, 0x10, 0x95, 0x04, 0x81, 0x02],
                &bytes(&[0x33, 0x34]),
                END,
            ]
            .concat(),
            id: 0,
            bytes: 13,
            order: &[0x4000, 0x1000, 0x2000, 0x8000, 0x100, 0x200, 0, 0, 0x20, 0x10, 0x40, 0x80, 0x400],
            buttons: 0,
            hat: (16, 4),
            hat_values: (0, 8),
            sticks: four(24, 16),
            signed: true,
            triggers: [Some((88, 8)), Some((96, 8))],
        },
        Model {
            name: "modern",
            usb: (0x1209, 2),
            descriptor: [
                PAD,
                &[0x85, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x35],
                &[0x15, 0x00, 0x27, 0xFF, 0xFF, 0x00, 0x00, 0x75, 0x10, 0x95, 0x04, 0x81, 0x02],
                &[0x05, 0x02, 0x09, 0xC5, 0x15, 0x00, 0x26, 0xFF, 0x03, 0x75, 0x0A, 0x95, 0x01, 0x81, 0x02, 0x75, 0x06, 0x81, 0x03],
                &[0x09, 0xC4, 0x75, 0x0A, 0x81, 0x02, 0x75, 0x06, 0x81, 0x03],
                &[0x05, 0x01, 0x09, 0x39, 0x15, 0x01, 0x25, 0x08, 0x35, 0x00, 0x46, 0x3B, 0x01, 0x65, 0x14, 0x75, 0x04, 0x81, 0x42, 0x65, 0x00, 0x45, 0x00, 0x15, 0x00],
                PADDING4,
                &buttons(15, 1),
                END,
            ]
            .concat(),
            id: 1,
            bytes: 16,
            order: &[0x1000, 0x2000, 0, 0x4000, 0x8000, 0, 0x100, 0x200, 0, 0, 0x20, 0x10, 0x400, 0x40, 0x80],
            buttons: 112,
            hat: (104, 4),
            hat_values: (1, 0),
            sticks: four(8, 16),
            signed: false,
            triggers: [Some((72, 10)), Some((88, 10))],
        },
        Model {
            name: "stick",
            usb: (0x1209, 3),
            descriptor: [
                JOY,
                &[0x09, 0x01, 0xA1, 0x00, 0x09, 0x30, 0x09, 0x31, 0x15, 0x00, 0x26, 0xFF, 0x03, 0x75, 0x0A, 0x95, 0x02, 0x81, 0x02],
                HAT4,
                &bytes(&[0x35]),
                END,
                &[0x09, 0x36, 0x81, 0x02],
                &buttons(12, 4),
                END,
            ]
            .concat(),
            id: 0,
            bytes: 7,
            order: &[0x1000, 0x2000, 0x4000, 0x8000, 0x100, 0x200, 0x20, 0x10, 0x40, 0x80, 0, 0],
            buttons: 40,
            hat: (20, 4),
            hat_values: (0, 15),
            sticks: [Some((0, 10)), Some((10, 10)), Some((24, 8)), None],
            signed: false,
            triggers: [None, None],
        },
        Model {
            name: "old",
            usb: (0x0079, 6),
            // A pad, though it calls itself a joystick.
            descriptor: [JOY, &bytes(&[0x30, 0x31, 0x32, 0x35]), HAT4, PADDING4, &buttons(12, 4), END].concat(),
            id: 0,
            bytes: 7,
            order: &[0x8000, 0x2000, 0x1000, 0x4000, 0x100, 0x200, LT, RT, 0x20, 0x10, 0x40, 0x80],
            buttons: 40,
            hat: (32, 4),
            hat_values: (0, 15),
            sticks: four(0, 8),
            signed: false,
            triggers: [None, None],
        },
        Model {
            name: "ds4",
            usb: (0x054C, 0x05C4),
            descriptor: [
                PAD,
                &[0x85, 0x01],
                &bytes(&[0x30, 0x31, 0x32, 0x35]),
                HAT4,
                &buttons(14, 0),
                &[0x06, 0x00, 0xFF, 0x09, 0x20, 0x25, 0x3F, 0x75, 0x06, 0x95, 0x01, 0x81, 0x02],
                &bytes(&[0x33, 0x34]),
                &[0x06, 0x00, 0xFF, 0x09, 0x21, 0x95, 0x36, 0x81, 0x02, 0x85, 0x05, 0x09, 0x22, 0x95, 0x1F, 0x91, 0x02, 0x85, 0x02, 0x09, 0x24, 0x95, 0x24, 0xB1, 0x02],
                END,
            ]
            .concat(),
            id: 1,
            bytes: 64,
            order: &[0x4000, 0x1000, 0x2000, 0x8000, 0x100, 0x200, 0, 0, 0x20, 0x10, 0x40, 0x80, 0x400, 0],
            buttons: 44,
            hat: (40, 4),
            hat_values: (0, 8),
            sticks: four(8, 8),
            signed: false,
            triggers: [Some((64, 8)), Some((72, 8))],
        },
        Model {
            name: "dualsense",
            usb: (0x054C, 0x0CE6),
            descriptor: [
                PAD,
                &[0x85, 0x01],
                &bytes(&[0x30, 0x31, 0x32, 0x35, 0x33, 0x34]),
                &[0x06, 0x00, 0xFF, 0x09, 0x20, 0x95, 0x01, 0x81, 0x02],
                HAT4,
                &buttons(15, 0),
                &[0x06, 0x00, 0xFF, 0x09, 0x21, 0x95, 0x0D, 0x81, 0x02, 0x09, 0x22, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x34, 0x81, 0x02],
                &[0x85, 0x02, 0x09, 0x23, 0x95, 0x2F, 0x91, 0x02],
                END,
            ]
            .concat(),
            id: 1,
            bytes: 64,
            order: &[0x4000, 0x1000, 0x2000, 0x8000, 0x100, 0x200, 0, 0, 0x20, 0x10, 0x40, 0x80, 0x400, 0, 0],
            buttons: 68,
            hat: (64, 4),
            hat_values: (0, 8),
            sticks: four(8, 8),
            signed: false,
            triggers: [Some((40, 8)), Some((48, 8))],
        },
    ]
}

fn put(report: &mut [u8], (first, bits): Bits, value: u32) {
    for i in 0..bits {
        let (byte, bit) = ((first + i) / 8, (first + i) % 8);
        report[byte] = report[byte] & !(1 << bit) | ((value >> i & 1) as u8) << bit;
    }
}

impl Model {
    fn pad(&self) -> Pad {
        Pad::new(self.usb.0, self.usb.1, &parse(&self.descriptor).unwrap()).expect(self.name)
    }

    /// Nothing held, every axis 0.
    fn idle(&self) -> Vec<u8> {
        let mut r = vec![0; self.bytes];
        r[0] = self.id;
        put(&mut r, self.hat, self.hat_values.1);
        r
    }
}

fn pad(descriptor: &[&[u8]]) -> Option<Pad> {
    Pad::new(0x1209, 0xFFFF, &parse(&descriptor.concat()).unwrap())
}

/// A state's sticks, X and Y in turn.
fn sticks(s: &mut State) -> [&mut i16; 4] {
    [&mut s.left_x, &mut s.left_y, &mut s.right_x, &mut s.right_y]
}

struct Rng(u64);

impl Rng {
    /// xorshift64*.
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        ((self.next() >> 32) % n as u64) as usize
    }
}

#[test]
fn every_button() {
    for m in models() {
        let (p, idle) = (m.pad(), m.idle());
        let base = p.read(&idle).unwrap();
        assert_eq!((base.buttons, base.left_trigger, base.right_trigger), (0, 0, 0), "{}", m.name);
        assert_eq!(p.report_bytes(), m.bytes, "{}", m.name);
        let mut all = 0;
        for (i, &b) in m.order.iter().enumerate() {
            let mut r = idle.clone();
            put(&mut r, (m.buttons + i, 1), 1);
            let full = |bit| if b == bit { 255 } else { 0 };
            assert_eq!(p.read(&r), Some(State { buttons: b as u16, left_trigger: full(LT), right_trigger: full(RT), ..base }), "{} button {}", m.name, i + 1);
            all |= b as u16;
        }
        let mut r = idle.clone();
        put(&mut r, (m.buttons, m.order.len()), u32::MAX);
        assert_eq!(p.read(&r).unwrap().buttons, all, "{}", m.name);
    }
}

#[test]
fn every_hat_value() {
    const CLOCKWISE: [u16; 8] = [1, 9, 8, 10, 2, 6, 4, 5];
    for m in models() {
        let p = m.pad();
        for v in 0..16 {
            let mut r = m.idle();
            put(&mut r, m.hat, v);
            let want = v.checked_sub(m.hat_values.0).and_then(|i| CLOCKWISE.get(i as usize)).copied().unwrap_or(0);
            assert_eq!(p.read(&r).unwrap().buttons, want, "{} hat {v}", m.name);
        }
    }
}

#[test]
fn every_value_of_every_axis() {
    for m in models() {
        let (p, idle) = (m.pad(), m.idle());
        let base = p.read(&idle).unwrap();
        for (i, at) in m.sticks.iter().enumerate() {
            let Some(at) = *at else {
                assert_eq!(*sticks(&mut base.clone())[i], 0, "{} stick {i}", m.name);
                continue;
            };
            let (mut r, most) = (idle.clone(), (1i64 << at.1) - 1);
            for v in 0..=most {
                put(&mut r, at, v as u32);
                let x = if m.signed { v as u16 as i16 } else { (v * 65535 / most - 32768) as i16 };
                let mut want = base;
                *sticks(&mut want)[i] = if i % 2 == 1 { !x } else { x };
                assert_eq!(p.read(&r), Some(want), "{} stick {i} at {v}", m.name);
            }
        }
        for (i, at) in m.triggers.iter().enumerate().filter_map(|(i, at)| Some((i, (*at)?))) {
            let (mut r, most) = (idle.clone(), (1u32 << at.1) - 1);
            for v in 0..=most {
                put(&mut r, at, v);
                let x = ((v * 255 + most / 2) / most) as u8;
                let want = if i == 0 { State { left_trigger: x, ..base } } else { State { right_trigger: x, ..base } };
                assert_eq!(p.read(&r), Some(want), "{} trigger {i} at {v}", m.name);
            }
        }
    }
}

#[test]
fn directions_and_ends() {
    let m = &models()[1];
    let mut r = m.idle();
    let p = m.pad();
    let s = p.read(&r).unwrap();
    assert_eq!((s.left_x, s.left_y, s.right_x, s.right_y), (-32768, 32767, -32768, 32767)); // left and up
    r[1..13].fill(0xFF);
    assert_eq!(p.read(&r), Some(State { buttons: 0, left_trigger: 255, right_trigger: 255, left_x: 32767, left_y: -32768, right_x: 32767, right_y: -32768 }));
}

#[test]
fn widened_triggers_come_back() {
    let m = &models()[1];
    let (p, mut r) = (m.pad(), m.idle());
    for t in 0..=255u8 {
        let wide = u32::from(t) << 2 | u32::from(t) >> 6;
        put(&mut r, (72, 10), wide);
        put(&mut r, (88, 10), wide);
        let s = p.read(&r).unwrap();
        assert_eq!((s.left_trigger, s.right_trigger), (t, t));
    }
}

#[test]
fn joysticks_and_threads() {
    fn shared<T: Send + Sync>(_: &T) {}
    for m in models() {
        shared(&m.pad());
        assert_eq!(m.pad().is_joystick(), matches!(m.name, "stick" | "old"), "{}", m.name);
    }
}

#[test]
fn odd_ranges() {
    // X -127 to 127, Y 0 to 0xFFFFFFFF, Rz 5 to 5 (nothing), a relative Z.
    let p = pad(&[
        PAD,
        &[0x09, 0x30, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x01, 0x81, 0x02],
        &[0x09, 0x31, 0x15, 0x00, 0x27, 0xFF, 0xFF, 0xFF, 0xFF, 0x75, 0x20, 0x81, 0x02],
        &[0x09, 0x35, 0x15, 0x05, 0x25, 0x05, 0x75, 0x08, 0x81, 0x02, 0x09, 0x32, 0x15, 0x81, 0x25, 0x7F, 0x81, 0x06],
        &buttons(8, 0),
        END,
    ])
    .unwrap();
    let read = |x: i8, y: u32| {
        let y = y.to_le_bytes();
        let s = p.read(&[x as u8, y[0], y[1], y[2], y[3], 99, 99, 0]).unwrap();
        assert_eq!((s.right_x, s.right_y, s.left_trigger), (0, 0, 0));
        (s.left_x, s.left_y)
    };
    assert_eq!(read(-127, 0), (-32768, 32767));
    assert_eq!(read(127, u32::MAX), (32767, -32768));
    assert_eq!(read(0, 0x8000_0000), (-1, 0));
    assert_eq!(read(-128, 0x7FFF_FFFF), (-32768, 0)); // the null value: clamped
}

#[test]
fn layouts() {
    let read = |axes: &[&[u8]], report: &[u8]| {
        let s = pad(&[&[PAD], axes, &[&buttons(8, 0), END]].concat()).unwrap().read(report).unwrap();
        (s.right_x, s.right_y, s.left_trigger, s.right_trigger)
    };
    let (lo, hi) = (-32768, 32767);
    // Only Z and Rz: the triggers are buttons 7 and 8.
    assert_eq!(read(&[&bytes(&[0x30, 0x31, 0x32, 0x35])], &[0, 0, 0, 255, 0x40]), (lo, lo, 255, 0));
    // Only Rx and Ry; with Rz but no Z too.
    assert_eq!(read(&[&bytes(&[0x30, 0x31, 0x33, 0x34])], &[0, 0, 255, 0, 0x80]), (hi, hi, 0, 255));
    assert_eq!(read(&[&bytes(&[0x33, 0x34, 0x35])], &[255, 0, 77, 0x80]), (hi, hi, 0, 255));
    // One axis of a pair is no pair.
    assert_eq!(read(&[&bytes(&[0x30, 0x31, 0x32, 0x33])], &[0, 0, 255, 255, 0]), (0, 0, 0, 0));
    // Brake (left) and Accelerator win over Rx and Ry, and over the buttons (9 and 10 in that order).
    let pedals: &[u8] = &[0x05, 0x02, 0x09, 0xC4, 0x09, 0xC5, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x02, 0x81, 0x02];
    assert_eq!(read(&[pedals, &bytes(&[0x33, 0x34, 0x32, 0x35])], &[7, 9, 1, 2, 255, 0, 0]), (hi, hi, 9, 7));
    assert_eq!(read(&[pedals, &bytes(&[0x33, 0x34])], &[7, 9, 255, 0, 0]), (hi, hi, 9, 7));
    assert_eq!(read(&[pedals], &[255, 0, 0]), (0, 0, 0, 255));
    // The first of two X counts.
    let p = pad(&[PAD, &bytes(&[0x30, 0x30, 0x31]), END]).unwrap();
    assert_eq!(p.read(&[0, 255, 0]).unwrap().left_x, lo);
}

#[test]
fn one_axis_for_both_triggers() {
    // 8 bits: 127 and 128 are the centre.
    let p = pad(&[PAD, &bytes(&[0x30, 0x31, 0x33, 0x34, 0x32]), &buttons(10, 6), END]).unwrap();
    for v in 0..=255u8 {
        // Buttons 7 and 8 are held, and do not count.
        let s = p.read(&[0, 0, 255, 0, v, 0xC0, 0]).unwrap();
        let (left, right) = (i32::from(v) - 128, 127 - i32::from(v));
        let want = |x: i32| ((x.max(0) * 255 + 63) / 127) as u8;
        assert_eq!((s.right_x, s.right_y, s.left_trigger, s.right_trigger, s.buttons), (32767, 32767, want(left), want(right), 0), "{v}");
    }
    // 16 bits, and a range with a middle: 0 to 2.
    let z = |max: &[u8], bits: u8| pad(&[PAD, &bytes(&[0x33, 0x34]), &[0x09, 0x32], max, &[0x75, bits, 0x95, 1, 0x81, 2], &buttons(8, 0), END]).unwrap();
    let p = z(&[0x27, 0xFF, 0xFF, 0, 0], 16);
    for (v, want) in [(0u16, (0, 255)), (0x7FFF, (0, 0)), (0x8000, (0, 0)), (0xFFFF, (255, 0)), (0xC000, (128, 0)), (0x3FFF, (0, 128))] {
        let s = p.read(&[0, 0, v as u8, (v >> 8) as u8, 0]).unwrap();
        assert_eq!((s.left_trigger, s.right_trigger), want, "{v:#x}");
    }
    let p = z(&[0x25, 2], 8);
    let read = |v| p.read(&[0, 0, v, 0]).map(|s| (s.left_trigger, s.right_trigger)).unwrap();
    assert_eq!([0, 1, 2, 3].map(read), [(0, 255), (0, 0), (255, 0), (255, 0)]);
    let p = z(&[0x25, 1], 8);
    assert_eq!(p.read(&[0, 0, 1, 0]).unwrap().left_trigger, 0);
}

#[test]
fn hats_of_four_and_direction_buttons() {
    let p = pad(&[PAD, &bytes(&[0x30, 0x31]), &[0x09, 0x39, 0x25, 3, 0x75, 8, 0x95, 1, 0x81, 0x42], END]).unwrap();
    let read = |v| p.read(&[0, 0, v]).unwrap().buttons;
    assert_eq!([0, 1, 2, 3, 4, 7, 8, 255].map(read), [1, 8, 2, 4, 0, 0, 0, 0]);
    // Up, down, right, left, then System Main Menu, a bit each.
    let p = pad(&[PAD, &[0x19, 0x90, 0x29, 0x93, 0x09, 0x85, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 5, 0x81, 2, 0x75, 3, 0x95, 1, 0x81, 3], END]).unwrap();
    let read = |v| p.read(&[v]).unwrap().buttons;
    assert_eq!([0, 1, 2, 4, 8, 16, 0xE5].map(read), [0, 1, 2, 8, 4, 0x400, 9]);
}

#[test]
fn buttons_in_arrays() {
    // Three of buttons 1 to 13 at once, a byte each.
    let p = pad(&[PAD, &[0x05, 9, 0x19, 1, 0x29, 13, 0x15, 1, 0x25, 13, 0x75, 8, 0x95, 3, 0x81, 0], END]).unwrap();
    let order: [u16; 13] = [0x4000, 0x1000, 0x2000, 0x8000, 0x100, 0x200, 0, 0, 0x20, 0x10, 0x40, 0x80, 0x400];
    for v in 0..=255u8 {
        let s = p.read(&[0, v, 0]).unwrap();
        let want = usize::from(v).checked_sub(1).and_then(|i| order.get(i)).copied().unwrap_or(0);
        assert_eq!((s.buttons, s.left_trigger, s.right_trigger), (want, if v == 7 { 255 } else { 0 }, if v == 8 { 255 } else { 0 }), "{v}");
    }
    assert_eq!(p.read(&[1, 13, 2]).unwrap().buttons, 0x5400);
    assert_eq!(p.read(&[1, 13]), None);
}

#[test]
fn which_collection_and_report() {
    let two = |n: u8| [PAD, &[0x85, n], &bytes(&[0x30, 0x31]), &buttons(8, 0), END].concat();
    // Two pads: the first, whose reports are the only ones read. The longest is any's.
    let p = pad(&[&two(3), &two(4)]).unwrap();
    assert_eq!(p.read(&[3, 255, 0, 2]), Some(State { buttons: 0x1000, left_x: 32767, left_y: 32767, ..State::default() }));
    assert_eq!(p.read(&[4, 255, 0, 2]), None);
    let p = pad(&[&two(3), PAD, &[0x85, 4], &bytes(&[0x30; 9]), END]).unwrap();
    assert_eq!((p.id, p.report_bytes()), (3, 10));
    // One with nothing of a pad is passed over, a mouse and a keypad beside it too.
    let mouse: &[u8] = &[0x05, 1, 0x09, 2, 0xA1, 1, 0x85, 1];
    let nothing = [PAD, &[0x85, 9], &bytes(&[0x36, 0x37]), END].concat();
    let p = pad(&[mouse, &bytes(&[0x30, 0x31]), END, &nothing, &two(7)]).unwrap();
    assert_eq!(p.id, 7);
    // Of a pad's reports: the one with X and Y, not that with more buttons.
    let p = pad(&[PAD, &[0x85, 1], &buttons(32, 0), &[0x85, 2], &bytes(&[0x30, 0x31]), &buttons(8, 0), END]).unwrap();
    assert_eq!((p.id, p.read(&[1, 0, 0, 0, 0]), p.report_bytes()), (2, None, 5));
    // Neither has them: the one with the most buttons.
    let p = pad(&[PAD, &[0x85, 1], &buttons(8, 0), &[0x85, 2], &buttons(16, 0), END]).unwrap();
    assert_eq!(p.id, 2);
    // Controls nested in other collections, even applications.
    let p = pad(&[PAD, &[0xA1, 0, 0xA1, 2], &bytes(&[0x30, 0x31]), END, END, PAD, &buttons(8, 0), END, END]).unwrap();
    assert_eq!(p.read(&[0, 255, 1]), Some(State { buttons: 0x4000, left_x: -32768, left_y: -32768, ..State::default() }));
}

#[test]
fn no_pads() {
    let keyboard: &[u8] = &[0x05, 1, 0x09, 6, 0xA1, 1, 0x05, 7, 0x19, 0, 0x29, 0x65, 0x15, 0, 0x25, 0x65, 0x75, 8, 0x95, 6, 0x81, 0, 0xC0];
    let mouse: &[u8] = &[0x05, 1, 0x09, 2, 0xA1, 1, 0x09, 1, 0xA1, 0];
    let vendor: &[u8] = &[0x06, 0, 0xFF, 0x09, 0x30, 0x09, 0x31, 0x15, 0, 0x26, 0xFF, 0, 0x75, 8, 0x95, 2, 0x81, 2];
    assert!(pad(&[]).is_none());
    assert!(pad(&[keyboard]).is_none());
    assert!(pad(&[mouse, &buttons(3, 5), &bytes(&[0x30, 0x31]), END, END]).is_none());
    assert!(pad(&[PAD, vendor, END]).is_none());
    assert!(pad(&[PAD, END]).is_none());
    // Neither buttons nor X and Y.
    assert!(pad(&[PAD, &bytes(&[0x32, 0x35, 0x33, 0x34]), HAT4, PADDING4, END]).is_none());
    // Constant buttons, output ones; a physical collection; Multi-axis.
    assert!(pad(&[PAD, &[0x05, 9, 0x19, 1, 0x29, 8, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 3, 0x19, 1, 0x29, 8, 0x91, 2], END]).is_none());
    assert!(pad(&[&[0x05, 1, 0x09, 5, 0xA1, 0], &buttons(8, 0), END]).is_none());
    assert!(pad(&[&[0x05, 1, 0x09, 8, 0xA1, 1], &buttons(8, 0), END]).is_none());
    // Vendor fields beside the pad's change nothing.
    let p = pad(&[PAD, vendor, &bytes(&[0x30, 0x31]), vendor, &buttons(8, 0), vendor, END]).unwrap();
    assert_eq!(p.read(&[9, 9, 0, 255, 9, 9, 2, 9, 9]), Some(State { buttons: 0x1000, left_x: -32768, left_y: -32768, ..State::default() }));
}

#[test]
fn reports_that_do_not_count() {
    for m in models() {
        let (p, r) = (m.pad(), m.idle());
        for n in 0..r.len() {
            assert_eq!(p.read(&r[..n]), None, "{} cut to {n}", m.name);
        }
        let longer = [&r[..], &[0xFF; 5]].concat();
        assert_eq!(p.read(&longer), p.read(&r), "{}", m.name);
        for id in (0..=255).filter(|&id| m.id != 0 && id != m.id) {
            let mut r = r.clone();
            r[0] = id;
            assert_eq!(p.read(&r), None, "{} report {id}", m.name);
        }
    }
}

#[test]
fn motors() {
    let models = models();
    let (ds4, dualsense) = (&models[4].descriptor, &models[5].descriptor);
    let new = |vendor, product, d: &[u8]| Pad::new(vendor, product, &parse(d).unwrap()).unwrap();
    let known = [(0x05C4, ds4, 32), (0x09CC, ds4, 32), (0x0BA0, ds4, 32), (0x0CE6, dualsense, 48), (0x0DF2, dualsense, 48)];
    for (product, d, length) in known {
        let p = new(0x054C, product, d);
        assert!(p.can_rumble());
        for (low, high, want) in [(0, 0, (0, 0)), (0xFFFF, 0x4040, (255, 0x40)), (1, 0x00FF, (1, 1)), (0x0100, 0x01FF, (1, 1)), (0x0200, 0xFEFF, (2, 0xFE))] {
            let mut out = [0xAA; 64];
            assert_eq!(p.rumble(low, high, &mut out), Some(length));
            let mut report = vec![0; length];
            if length == 32 {
                (report[0], report[1], report[4], report[5]) = (5, 1, want.1, want.0);
            } else {
                (report[0], report[1], report[3], report[4]) = (2, 3, want.1, want.0);
            }
            assert_eq!(out[..length], report);
            assert!(out[length..].iter().all(|&b| b == 0xAA));
            let mut short = vec![0xAA; length - 1];
            assert_eq!(p.rumble(low, high, &mut short), None);
            assert!(short.iter().all(|&b| b == 0xAA));
        }
    }
    // Unknown pads, known ones without that report, and one whose report is too short.
    for m in &models[..4] {
        assert!(!m.pad().can_rumble() && m.pad().rumble(1, 1, &mut [0; 64]).is_none(), "{}", m.name);
    }
    assert!(!new(0x1209, 1, ds4).can_rumble() && !new(0x054C, 0x05C4, dualsense).can_rumble());
    for (count, can) in [(4, false), (5, true)] {
        let d = [PAD, &[0x85, 1], &buttons(8, 0), &[0x85, 5, 0x09, 0x22, 0x75, 8, 0x95, count, 0x91, 2], END].concat();
        let p = new(0x054C, 0x05C4, &d);
        assert_eq!((p.can_rumble(), p.rumble(0, 0, &mut [0; 64])), (can, can.then_some(6)));
    }
}

#[test]
fn random_reports_and_mutants() {
    let mut rng = Rng(0x7A2D);
    let random = |p: &Pad, rng: &mut Rng| {
        let mut r: Vec<u8> = (0..rng.below(p.bytes.min(200) + 20)).map(|_| rng.next() as u8).collect();
        if let Some(first) = r.first_mut().filter(|_| p.id != 0 && rng.below(8) != 0) {
            *first = p.id;
        }
        let ours = p.id == 0 || r.first() == Some(&p.id);
        assert_eq!(p.read(&r).is_some(), r.len() >= p.bytes && ours);
        r.resize(p.bytes, 0xFF);
        p.read(&r);
        p.rumble(rng.next() as u16, rng.next() as u16, &mut r);
    };
    let (mut parsed, mut pads) = (0, 0);
    for m in models() {
        let p = m.pad();
        (0..2000).for_each(|_| random(&p, &mut rng));
        for n in 0..m.descriptor.len() {
            if let Some(p) = parse(&m.descriptor[..n]).ok().and_then(|d| Pad::new(m.usb.0, m.usb.1, &d)) {
                random(&p, &mut rng);
            }
        }
        for _ in 0..20_000 {
            let mut d = m.descriptor.clone();
            for _ in 0..1 + rng.below(4) {
                let at = rng.below(d.len());
                match rng.below(4) {
                    0 => d[at] = rng.next() as u8,
                    1 => d[at] ^= 1 << rng.below(8),
                    2 => _ = d.remove(at),
                    _ => d.insert(at, rng.next() as u8),
                }
            }
            let Ok(d) = parse(&d) else { continue };
            parsed += 1;
            if let Some(p) = Pad::new(m.usb.0, m.usb.1, &d) {
                pads += 1;
                assert!(p.bytes > 0 && p.report_bytes() >= p.bytes);
                (0..3).for_each(|_| random(&p, &mut rng));
            }
        }
    }
    assert!(parsed > 30_000 && pads > 20_000, "{parsed} parsed, {pads} pads");
}

#[test]
fn largest_descriptors() {
    // Pads nested 1000 deep with no control, around fields of 65,536 usages; then as many buttons and arrays as fit.
    let deep = [PAD, &[0x05, 1, 0x09, 5, 0xA1, 1].repeat(1000), &[0x06, 0, 0xFF, 0x75, 1, 0x95, 1, 0x1A, 0, 0, 0x2A, 0xFF, 0xFF, 0x81, 0]].concat();
    assert!(pad(&[&deep]).is_none());
    let p = pad(&[PAD, &[0x05, 9, 0x25, 1, 0x75, 1, 0x96, 0xFF, 0xFF, 0x1A, 0, 0, 0x2A, 0xFF, 0xFF, 0x81, 2, 0x19, 1, 0x29, 9, 0x81, 0]]).unwrap();
    assert_eq!((p.bytes, p.switches.len()), (16384, 13));
    assert_eq!(p.read(&vec![0; p.bytes]).unwrap().buttons, 0x4000); // the array's zeros are its first button
}
