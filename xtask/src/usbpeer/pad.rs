//! HID gamepads and joysticks: descriptors written for these tests, each
//! with another way to lay a pad out, and their reports from [`State`].

use super::State;
use super::device::{Describe, Model, Packet};

/// The pads, by the name in `padN:plug:<name>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An unknown pad of the most common sort: 13 buttons (X, A, B, Y, the
    /// shoulders, the triggers, back, start, the sticks, guide), a hat,
    /// signed 16-bit sticks on X, Y, Z and Rz, 8-bit triggers on Rx and Ry,
    /// no report ID.
    Hid,
    /// An unknown pad of the newer sort: report 1, unsigned 16-bit sticks,
    /// 10-bit triggers as Brake and Accelerator, a hat that counts from 1,
    /// 15 buttons with gaps (A, B, -, X, Y, -, the shoulders, the triggers,
    /// back, start, guide, the sticks).
    Modern,
    /// A joystick: 10-bit X and Y, a twist (Rz), a throttle (Slider), a hat,
    /// 12 buttons.
    Stick,
    /// A cheap pad (0079:0006) whose first four buttons are Y, B, A, X.
    Old,
    /// A DualShock 4 (054c:05c4): report 1 of 64 bytes, rumble in output
    /// report 5. Report 2, as long, says nothing of its controls and comes
    /// only as `padN:raw`.
    Ds4,
    /// A DualSense (054c:0ce6): report 1 of 64 bytes, rumble in output
    /// report 2.
    DualSense,
    /// `Hid` as report 1 of an interface that has a mouse too: report 2 is
    /// its buttons (left, right, middle), X and Y, a byte each, and comes
    /// only as `padN:raw`.
    WithMouse,
    /// A pad whose report descriptor is cut short in the middle of an item.
    Bad,
}

pub const KINDS: [(&str, Kind); 8] = [
    ("hid", Kind::Hid),
    ("modern", Kind::Modern),
    ("stick", Kind::Stick),
    ("old", Kind::Old),
    ("ds4", Kind::Ds4),
    ("dualsense", Kind::DualSense),
    ("withmouse", Kind::WithMouse),
    ("bad", Kind::Bad),
];

pub fn model(name: &str) -> Option<Box<dyn Model>> {
    let kind = KINDS.iter().find(|k| k.0 == name)?.1;
    Some(Box::new(Pad { kind, motors: (0, 0) }))
}

pub struct Pad {
    kind: Kind,
    motors: (u8, u8),
}

/// Generic Desktop, Game Pad (0x05) or Joystick (0x04), Application.
const PAD: [u8; 6] = [0x05, 0x01, 0x09, 0x05, 0xA1, 0x01];
/// A mouse in report 2: three buttons, 5 bits of padding, relative X and Y.
const MOUSE: &[u8] = &[
    0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x85, 0x02, 0x05, 0x09, 0x19, 0x01, 0x29, 0x03, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x03, 0x81, 0x02, //
    0x75, 0x05, 0x95, 0x01, 0x81, 0x03, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x02, 0x81, 0x06, 0xC0,
];
/// A hat over 0-7 (up is 0, clockwise) with a null state, then 4 bits of
/// padding.
const HAT: &[u8] = &[
    0x05, 0x01, 0x09, 0x39, 0x15, 0x00, 0x25, 0x07, 0x35, 0x00, 0x46, 0x3B, 0x01, 0x65, 0x14, 0x75, 0x04, 0x95, 0x01, 0x81, 0x42, //
    0x65, 0x00, 0x45, 0x00, 0x75, 0x04, 0x95, 0x01, 0x81, 0x03,
];
/// X, Y, Z, Rz of 8 bits, 0-255.
const STICKS8: &[u8] = &[0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x35, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x04, 0x81, 0x02];

/// Buttons 1 to `n`, a bit each, and `padding` bits after them.
fn buttons(n: u8, padding: u8) -> Vec<u8> {
    let mut d = vec![0x05, 0x09, 0x19, 0x01, 0x29, n, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, n, 0x81, 0x02];
    if padding != 0 {
        d.extend([0x75, padding, 0x95, 0x01, 0x81, 0x03]);
    }
    d
}

fn report_descriptor(kind: Kind) -> Vec<u8> {
    let b = |n, p| buttons(n, p);
    match kind {
        Kind::Hid => [
            &PAD[..],
            &b(13, 3),
            HAT,
            &[0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x35, 0x16, 0x00, 0x80, 0x26, 0xFF, 0x7F, 0x75, 0x10, 0x95, 0x04, 0x81, 0x02], // X Y Z Rz
            &[0x09, 0x33, 0x09, 0x34, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x02, 0x81, 0x02, 0xC0], // Rx Ry
        ]
        .concat(),
        Kind::Modern => [
            &PAD[..],
            &[0x85, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x35], // report 1: X Y Z Rz
            &[0x15, 0x00, 0x27, 0xFF, 0xFF, 0x00, 0x00, 0x75, 0x10, 0x95, 0x04, 0x81, 0x02],
            &[0x05, 0x02, 0x09, 0xC5, 0x15, 0x00, 0x26, 0xFF, 0x03, 0x75, 0x0A, 0x95, 0x01, 0x81, 0x02, 0x75, 0x06, 0x81, 0x03], // Brake
            &[0x09, 0xC4, 0x75, 0x0A, 0x81, 0x02, 0x75, 0x06, 0x81, 0x03], // Accelerator
            &[0x05, 0x01, 0x09, 0x39, 0x15, 0x01, 0x25, 0x08, 0x35, 0x00, 0x46, 0x3B, 0x01, 0x65, 0x14, 0x75, 0x04, 0x81, 0x42], // hat
            &[0x65, 0x00, 0x45, 0x00, 0x15, 0x00, 0x75, 0x04, 0x81, 0x03],
            &b(15, 1),
            &[0xC0],
        ]
        .concat(),
        Kind::Stick => [
            &[0x05, 0x01, 0x09, 0x04, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00][..], // Joystick, Pointer
            &[0x09, 0x30, 0x09, 0x31, 0x15, 0x00, 0x26, 0xFF, 0x03, 0x75, 0x0A, 0x95, 0x02, 0x81, 0x02], // X Y
            &[0x09, 0x39, 0x25, 0x07, 0x75, 0x04, 0x95, 0x01, 0x81, 0x42], // hat
            &[0x09, 0x35, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x81, 0x02, 0xC0], // Rz
            &[0x09, 0x36, 0x81, 0x02], // Slider
            &b(12, 4),
            &[0xC0],
        ]
        .concat(),
        Kind::Old => [&PAD[..], STICKS8, HAT, &b(12, 4), &[0xC0]].concat(),
        Kind::Ds4 => [
            &PAD[..],
            &[0x85, 0x01],
            STICKS8,
            &HAT[..21],
            &[0x65, 0x00, 0x45, 0x00],
            &b(14, 0),
            &[0x06, 0x00, 0xFF, 0x09, 0x20, 0x25, 0x3F, 0x75, 0x06, 0x95, 0x01, 0x81, 0x02], // a counter
            &[0x05, 0x01, 0x09, 0x33, 0x09, 0x34, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x02, 0x81, 0x02], // Rx Ry
            &[0x06, 0x00, 0xFF, 0x09, 0x21, 0x95, 0x36, 0x81, 0x02], // sensors
            &[0x85, 0x05, 0x09, 0x22, 0x95, 0x1F, 0x91, 0x02], // output report 5
            &[0x85, 0x02, 0x09, 0x24, 0x95, 0x3F, 0x81, 0x02, 0xC0], // report 2
        ]
        .concat(),
        Kind::DualSense => [
            &PAD[..],
            &[0x85, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x35, 0x09, 0x33, 0x09, 0x34], // X Y Z Rz Rx Ry
            &[0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x06, 0x81, 0x02],
            &[0x06, 0x00, 0xFF, 0x09, 0x20, 0x95, 0x01, 0x81, 0x02], // a counter
            &HAT[..21],
            &[0x65, 0x00, 0x45, 0x00],
            &b(15, 0),
            &[0x06, 0x00, 0xFF, 0x09, 0x21, 0x95, 0x0D, 0x81, 0x02], // 13 bits
            &[0x09, 0x22, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x34, 0x81, 0x02], // sensors
            &[0x85, 0x02, 0x09, 0x23, 0x95, 0x2F, 0x91, 0x02, 0xC0], // output report 2
        ]
        .concat(),
        Kind::WithMouse => [MOUSE, &PAD, &[0x85, 0x01], &report_descriptor(Kind::Hid)[PAD.len()..]].concat(),
        Kind::Bad => {
            let mut d = report_descriptor(Kind::Hid);
            d.truncate(d.len() - 9);
            d.push(0x26);
            d
        }
    }
}

/// Packs values into a report, least significant bit first.
struct Bits(Vec<u8>, usize);

impl Bits {
    fn put(&mut self, value: u32, bits: usize) -> &mut Self {
        for i in 0..bits {
            if self.1 % 8 == 0 {
                self.0.push(0);
            }
            *self.0.last_mut().unwrap() |= ((value >> i & 1) as u8) << (self.1 % 8);
            self.1 += 1;
        }
        self
    }
}

/// The hat's value for the directions held, from `first` clockwise from
/// up, or `none`.
fn hat(buttons: u16, first: u32, none: u32) -> u32 {
    match buttons & 0xF {
        0b0001 => first,
        0b1001 => first + 1,
        0b1000 => first + 2,
        0b1010 => first + 3,
        0b0010 => first + 4,
        0b0110 => first + 5,
        0b0100 => first + 6,
        0b0101 => first + 7,
        _ => none,
    }
}

/// XInput's bits of the buttons a report numbers from 1 (0: none there; the
/// triggers' own buttons are [`LT`] and [`RT`]).
type Order = &'static [u32];
const LT: u32 = 1 << 16;
const RT: u32 = 1 << 17;
const A: u32 = 0x1000;
const B: u32 = 0x2000;
const X: u32 = 0x4000;
const Y: u32 = 0x8000;
const LB: u32 = 0x0100;
const RB: u32 = 0x0200;
const BACK: u32 = 0x0020;
const START: u32 = 0x0010;
const LS: u32 = 0x0040;
const RS: u32 = 0x0080;
const GUIDE: u32 = 0x0400;

fn order(kind: Kind) -> Order {
    match kind {
        Kind::Hid | Kind::WithMouse | Kind::Bad | Kind::Ds4 | Kind::DualSense => &[X, A, B, Y, LB, RB, LT, RT, BACK, START, LS, RS, GUIDE],
        Kind::Modern => &[A, B, 0, X, Y, 0, LB, RB, LT, RT, BACK, START, GUIDE, LS, RS],
        Kind::Stick => &[A, B, X, Y, LB, RB, BACK, START, LS, RS],
        Kind::Old => &[Y, B, A, X, LB, RB, LT, RT, BACK, START, LS, RS],
    }
}

fn button_bits(kind: Kind, s: &State) -> u32 {
    let held = u32::from(s.buttons) | if s.left_trigger != 0 { LT } else { 0 } | if s.right_trigger != 0 { RT } else { 0 };
    order(kind).iter().enumerate().filter(|(_, b)| held & **b != 0).map(|(i, _)| 1 << i).sum()
}

/// The report of `s` (HID's Y axes grow downwards). `Bad` has `Hid`'s.
pub fn encode(kind: Kind, s: &State) -> Vec<u8> {
    let mut r = Bits(Vec::new(), 0);
    let b = button_bits(kind, s);
    let axes = [s.left_x, !s.left_y, s.right_x, !s.right_y];
    let unsigned = |v: i16| (i32::from(v) + 32768) as u32;
    let sticks8 = |r: &mut Bits| axes.iter().for_each(|&v| _ = r.put(unsigned(v) >> 8, 8));
    let (lt, rt) = (u32::from(s.left_trigger), u32::from(s.right_trigger));
    match kind {
        Kind::Hid | Kind::WithMouse | Kind::Bad => {
            if kind == Kind::WithMouse {
                r.put(1, 8);
            }
            r.put(b, 16).put(hat(s.buttons, 0, 8), 8);
            axes.iter().for_each(|&v| _ = r.put(u32::from(v as u16), 16));
            r.put(lt, 8).put(rt, 8);
        }
        Kind::Modern => {
            r.put(1, 8);
            axes.iter().for_each(|&v| _ = r.put(unsigned(v), 16));
            // 255 becomes 1023.
            r.put(lt << 2 | lt >> 6, 16).put(rt << 2 | rt >> 6, 16).put(hat(s.buttons, 1, 0), 8).put(b, 16);
        }
        Kind::Stick => {
            r.put(unsigned(axes[0]) >> 6, 10).put(unsigned(axes[1]) >> 6, 10).put(hat(s.buttons, 0, 15), 4);
            r.put(unsigned(axes[2]) >> 8, 8).put(rt, 8).put(b, 16);
        }
        Kind::Old => {
            sticks8(&mut r);
            r.put(hat(s.buttons, 0, 15), 8).put(b, 16);
        }
        Kind::Ds4 => {
            r.put(1, 8);
            sticks8(&mut r);
            r.put(hat(s.buttons, 0, 8), 4).put(b, 14).put(0, 6).put(lt, 8).put(rt, 8);
            r.0.resize(64, 0);
        }
        Kind::DualSense => {
            r.put(1, 8);
            sticks8(&mut r);
            r.put(lt, 8).put(rt, 8).put(0, 8).put(hat(s.buttons, 0, 8), 4).put(b, 15);
            r.0.resize(64, 0);
        }
    }
    r.0
}

impl Model for Pad {
    fn describe(&self) -> Describe {
        let (vendor, product, name): (u16, u16, _) = match self.kind {
            Kind::Hid => (0x1209, 1, "Harness pad"),
            Kind::Modern => (0x1209, 2, "Harness modern pad"),
            Kind::Stick => (0x1209, 3, "Harness joystick"),
            Kind::Bad => (0x1209, 4, "Harness bad pad"),
            Kind::WithMouse => (0x1209, 5, "Harness pad and mouse"),
            Kind::Old => (0x0079, 6, "Harness old pad"),
            Kind::Ds4 => (0x054C, 0x05C4, "Harness DS4"),
            Kind::DualSense => (0x054C, 0x0CE6, "Harness DualSense"),
        };
        let report = report_descriptor(self.kind);
        let (v, p, l) = (vendor.to_le_bytes(), product.to_le_bytes(), (report.len() as u16).to_le_bytes());
        // USB 2.0, EP0 of 64 bytes, device 1.00, strings 1 and 2, one
        // configuration: one HID interface, polled every millisecond.
        let device = [18, 1, 0, 2, 0, 0, 0, 64, v[0], v[1], p[0], p[1], 0, 1, 1, 2, 0, 1];
        let motors = matches!(self.kind, Kind::Ds4 | Kind::DualSense);
        let total = 9 + 9 + 9 + 7 + if motors { 7 } else { 0 };
        let mut configuration = vec![9, 2, total, 0, 1, 1, 0, 0x80, 50];
        configuration.extend([9, 4, 0, 0, if motors { 2 } else { 1 }, 3, 0, 0, 0]);
        configuration.extend([9, 0x21, 0x11, 1, 0, 1, 0x22, l[0], l[1]]);
        configuration.extend([7, 5, 0x81, 3, 64, 0, 1]);
        if motors {
            configuration.extend([7, 5, 0x02, 3, 64, 0, 1]);
        }
        Describe { device, configuration, strings: vec!["OpOS Test", name], report }
    }

    fn report(&mut self, state: &State) -> Vec<Packet> {
        vec![Packet { endpoint: 0x81, data: encode(self.kind, state) }]
    }

    fn output(&mut self, _endpoint: u8, data: &[u8]) -> Vec<Packet> {
        // The right, fast motor comes first in both; each report has a flag
        // that says its motor values count.
        match (self.kind, data) {
            (Kind::Ds4, [5, flags, _, _, high, low, ..]) if flags & 1 != 0 && data.len() == 32 => self.motors = (*low, *high),
            (Kind::DualSense, [2, flags, _, high, low, ..]) if flags & 3 == 3 && data.len() == 48 => self.motors = (*low, *high),
            _ => {}
        }
        Vec::new()
    }

    fn rumble(&self) -> Option<(u16, u16)> {
        let wide = |v: u8| u16::from(v) * 257;
        matches!(self.kind, Kind::Ds4 | Kind::DualSense).then(|| (wide(self.motors.0), wide(self.motors.1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bits of the input report with the controls (1, or the one without an
    /// ID) in a descriptor: sizes times counts.
    fn input_bits(d: &[u8]) -> usize {
        let (mut o, mut id, mut size, mut count, mut bits) = (0, 0, 0, 0, 0);
        while o < d.len() {
            let n = [0, 1, 2, 4][usize::from(d[o] & 3)];
            let v = d[o + 1..o + 1 + n].iter().rev().fold(0, |v, b| v << 8 | usize::from(*b));
            match d[o] & 0xFC {
                0x74 => size = v,
                0x94 => count = v,
                0x84 => {
                    id = v;
                    bits = if v == 1 { 8 } else { bits };
                }
                0x80 if id < 2 => bits += size * count,
                _ => {}
            }
            o += 1 + n;
        }
        bits
    }

    #[test]
    fn reports_are_as_long_as_their_descriptors_say() {
        for (name, kind) in KINDS.into_iter().filter(|k| k.1 != Kind::Bad) {
            let d = model(name).unwrap().describe();
            assert_eq!(input_bits(&d.report), encode(kind, &State::default()).len() * 8, "{name}");
            assert_eq!(usize::from(d.configuration[2]), d.configuration.len(), "{name}");
        }
        assert!(model("gamecube").is_none());
    }

    #[test]
    fn reports_hold_the_state() {
        let s = State { buttons: 0x1009, left_trigger: 255, right_trigger: 1, left_x: -32768, left_y: 32767, right_x: 0, right_y: -1 };
        // A is button 2, the triggers 7 and 8; the hat is up and right.
        assert_eq!(encode(Kind::Hid, &s), [0xC2, 0, 1, 0, 0x80, 0, 0x80, 0, 0, 0, 0, 255, 1]);
        assert_eq!(encode(Kind::Modern, &s), [1, 0, 0, 0, 0, 0, 0x80, 0, 0x80, 0xFF, 3, 4, 0, 2, 0x01, 0x03]);
        assert_eq!(encode(Kind::Stick, &s), [0, 0, 0x10, 0x80, 1, 1, 0]);
        assert_eq!(encode(Kind::Old, &s), [0, 0, 0x80, 0x80, 1, 0xC4, 0]);
        let d = encode(Kind::Ds4, &s);
        assert_eq!((d.len(), &d[..10]), (64, &[1, 0, 0, 0x80, 0x80, 0x21, 0x0C, 0, 255, 1][..]));
        let d = encode(Kind::DualSense, &s);
        assert_eq!((d.len(), &d[..11]), (64, &[1, 0, 0, 0x80, 0x80, 255, 1, 0, 0x21, 0x0C, 0][..]));
        let hats: Vec<u32> = [1, 9, 8, 10, 2, 6, 4, 5, 0, 3, 12].iter().map(|&b| hat(b, 0, 8)).collect();
        assert_eq!(hats, [0, 1, 2, 3, 4, 5, 6, 7, 8, 8, 8]);
    }

    #[test]
    fn motors_follow_the_output_reports() {
        let mut p = model("ds4").unwrap();
        let mut out = vec![0; 32];
        out[..6].copy_from_slice(&[5, 1, 0, 0, 0x40, 0xFF]);
        p.output(2, &out);
        assert_eq!(p.rumble(), Some((0xFFFF, 0x4040)));
        out[1] = 2; // only the light
        out[4] = 0;
        p.output(2, &out);
        assert_eq!(p.rumble(), Some((0xFFFF, 0x4040)));
        assert_eq!(model("hid").unwrap().rumble(), None);
    }
}
