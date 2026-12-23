//! Host tests: descriptors written for them from HID 1.11, whole, cut at
//! every byte and mutated; `get` and `set` against a reference that goes
//! bit by bit; every limit and every error.

use super::*;

/// The boot keyboard (HID 1.11, appendix B.1).
const KEYBOARD: &[u8] = &[
    0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, // Generic Desktop, Keyboard, application
    0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, // modifiers
    0x95, 0x01, 0x75, 0x08, 0x81, 0x01, // reserved byte
    0x95, 0x05, 0x75, 0x01, 0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x91, 0x02, 0x95, 0x01, 0x75, 0x03, 0x91, 0x01, // LEDs
    0x95, 0x06, 0x75, 0x08, 0x15, 0x00, 0x25, 0x65, 0x05, 0x07, 0x19, 0x00, 0x29, 0x65, 0x81, 0x00, 0xC0, // keys
];

const MOUSE: &[u8] = &[
    0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, // Mouse, Pointer
    0x05, 0x09, 0x19, 0x01, 0x29, 0x03, 0x15, 0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02, // three buttons
    0x95, 0x01, 0x75, 0x05, 0x81, 0x01, // padding
    0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x03, 0x81, 0x06, 0xC0, 0xC0, // X, Y, wheel
];

const TABLET: &[u8] = &[
    0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, //
    0x05, 0x09, 0x19, 0x01, 0x29, 0x05, 0x15, 0x00, 0x25, 0x01, 0x95, 0x05, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01, 0x75, 0x03, 0x81, 0x01, //
    0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x26, 0xFF, 0x7F, 0x46, 0xFF, 0x7F, 0x75, 0x10, 0x95, 0x02, 0x81, 0x02, // absolute X, Y
    0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x45, 0x00, 0x75, 0x08, 0x95, 0x01, 0x81, 0x06, 0xC0, 0xC0, // wheel
];

/// Input report 1, output report 5 and a feature under each ID.
const GAMEPAD: &[u8] = &[
    0x05, 0x01, 0x09, 0x05, 0xA1, 0x01, 0x85, 0x01, //
    0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x35, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x04, 0x81, 0x02, // X, Y, Z, Rz
    0x09, 0x39, 0x25, 0x07, 0x46, 0x3B, 0x01, 0x65, 0x14, 0x75, 0x04, 0x95, 0x01, 0x81, 0x42, 0x45, 0x00, 0x65, 0x00, // hat, 0 to 315 degrees
    0x05, 0x09, 0x19, 0x01, 0x29, 0x0D, 0x25, 0x01, 0x75, 0x01, 0x95, 0x0D, 0x81, 0x02, 0x75, 0x07, 0x95, 0x01, 0x81, 0x03, // buttons
    0x06, 0x00, 0xFF, 0x09, 0x22, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x02, 0xB1, 0x02, //
    0x85, 0x05, 0x09, 0x20, 0x95, 0x1F, 0x91, 0x02, 0x09, 0x21, 0x95, 0x04, 0xB1, 0x02, 0xC0,
];

/// Axes of 10 and 12 bits, none on a byte of its own.
const JOYSTICK: &[u8] = &[
    0x05, 0x01, 0x09, 0x04, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, //
    0x09, 0x30, 0x09, 0x31, 0x15, 0x00, 0x26, 0xFF, 0x03, 0x75, 0x0A, 0x95, 0x02, 0x81, 0x02, // X, Y: 0 to 1023
    0x09, 0x35, 0x16, 0x00, 0xF8, 0x26, 0xFF, 0x07, 0x75, 0x0C, 0x95, 0x01, 0x81, 0x02, // Rz: -2048 to 2047
    0x09, 0x36, 0x15, 0x00, 0x26, 0xFF, 0x0F, 0x81, 0x02, 0xC0, // slider: 0 to 4095
    0x05, 0x09, 0x19, 0x01, 0x29, 0x04, 0x25, 0x01, 0x75, 0x01, 0x95, 0x04, 0x81, 0x02, 0xC0,
];

const SIXTEEN: &[u8] = &[
    0x05, 0x01, 0x09, 0x04, 0xA1, 0x01, 0x16, 0x00, 0x80, 0x26, 0xFF, 0x7F, 0x75, 0x10, 0x95, 0x06, //
    0x09, 0x30, 0x09, 0x31, 0x09, 0x32, 0x09, 0x33, 0x09, 0x34, 0x09, 0x35, 0x81, 0x02, //
    0x05, 0x09, 0x19, 0x01, 0x29, 0x20, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x20, 0x81, 0x02, 0xC0,
];

/// One device that is two joysticks, reports 1 and 2.
const TWO_PADS: &[u8] = &[
    0x05, 0x01, 0x09, 0x04, 0xA1, 0x01, 0x85, 0x01, 0x09, 0x01, 0xA1, 0x00, //
    0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x02, 0x81, 0x02, 0xC0, //
    0x05, 0x09, 0x19, 0x01, 0x29, 0x08, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0xC0, //
    0x05, 0x01, 0x09, 0x04, 0xA1, 0x01, 0x85, 0x02, 0x09, 0x01, 0xA1, 0x00, //
    0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x02, 0x81, 0x02, 0xC0, //
    0x05, 0x09, 0x19, 0x01, 0x29, 0x08, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0xC0,
];

/// Consumer control, an array over 0 to 0x3FF, and one over 0 to 0xFFF of 12 bits.
const CONSUMER: &[u8] = &[
    0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x03, 0x15, 0x00, 0x26, 0xFF, 0x03, 0x19, 0x00, 0x2A, 0xFF, 0x03, 0x75, 0x10, 0x95, 0x02, 0x81, 0x00, //
    0x85, 0x04, 0x26, 0xFF, 0x0F, 0x19, 0x00, 0x2A, 0xFF, 0x0F, 0x75, 0x0C, 0x95, 0x03, 0x81, 0x00, 0xC0,
];

/// Buttons between a Push and a Pop, then axes with the globals from before.
const PUSH_POP: &[u8] = &[
    0x05, 0x01, 0x09, 0x04, 0xA1, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x02, 0xA4, //
    0x05, 0x09, 0x19, 0x01, 0x29, 0x04, 0x25, 0x01, 0x75, 0x01, 0x95, 0x04, 0x81, 0x02, 0x81, 0x03, 0xB4, //
    0x09, 0x30, 0x09, 0x31, 0x81, 0x02, 0xC0,
];

/// Delimited sets of alternatives: of the collection's usage, of two axes, of the buttons' range.
const DELIMITERS: &[u8] = &[
    0x05, 0x01, 0xA9, 0x01, 0x09, 0x04, 0x09, 0x05, 0xA9, 0x00, 0xA1, 0x01, //
    0xA9, 0x01, 0x09, 0x30, 0x09, 0x33, 0xA9, 0x00, 0xA9, 0x01, 0x09, 0x31, 0x09, 0x34, 0xA9, 0x00, //
    0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x02, 0x81, 0x02, //
    0x05, 0x09, 0xA9, 0x01, 0x19, 0x01, 0x29, 0x08, 0x19, 0x11, 0x29, 0x18, 0xA9, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0xC0,
];

/// Usages of four bytes: one item with axes on two pages, and a range.
const EXTENDED: &[u8] = &[
    0x0B, 0x05, 0x00, 0x01, 0x00, 0xA1, 0x01, 0x0B, 0x30, 0x00, 0x01, 0x00, 0x0B, 0x31, 0x00, 0x01, 0x00, //
    0x0B, 0xC4, 0x00, 0x02, 0x00, 0x0B, 0xC5, 0x00, 0x02, 0x00, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x06, 0x81, 0x02, //
    0x1B, 0x01, 0x00, 0x09, 0x00, 0x2B, 0x08, 0x00, 0x09, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0xC0,
];

const ALL: [&[u8]; 11] = [KEYBOARD, MOUSE, TABLET, GAMEPAD, JOYSTICK, SIXTEEN, TWO_PADS, CONSUMER, PUSH_POP, DELIMITERS, EXTENDED];

/// xorshift64*.
struct Rng(u64);

impl Rng {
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

/// `items` inside an application collection on the Generic Desktop page.
fn inside(items: &[u8]) -> Result<Descriptor, Error> {
    parse(&[&[0x05, 0x01, 0x09, 0x04, 0xA1, 0x01], items, &[0xC0]].concat())
}

/// The one field of `items`.
fn only(items: &[u8]) -> Field {
    let d = inside(items).unwrap();
    assert_eq!(d.fields.len(), 1);
    d.fields[0].clone()
}

/// Each field's kind, ID, first bit, size, count, page and collection.
fn layout(d: &Descriptor) -> Vec<(Kind, u8, u32, u8, u16, u16, u16)> {
    d.fields.iter().map(|f| (f.kind, f.id, f.bit, f.bits, f.count, f.page, f.collection)).collect()
}

/// Where value `i` starts in a report, in bits.
fn start(f: &Field, i: u16) -> usize {
    f.bit as usize + usize::from(i) * usize::from(f.bits) + if f.id != 0 { 8 } else { 0 }
}

/// The reference for `get`: bit by bit.
fn slow_get(f: &Field, report: &[u8], i: u16) -> i32 {
    let at = start(f, i);
    let mut v = 0i64;
    for k in 0..usize::from(f.bits) {
        let on = i64::from(report[(at + k) / 8] >> ((at + k) % 8) & 1);
        v += if k + 1 == usize::from(f.bits) && f.logical.0 < 0 { -(on << k) } else { on << k };
    }
    v as i32
}

/// The reference for `set`.
fn slow_set(f: &Field, report: &mut [u8], i: u16, value: i32) {
    let at = start(f, i);
    for k in 0..usize::from(f.bits) {
        let (byte, bit) = ((at + k) / 8, (at + k) % 8);
        report[byte] = report[byte] & !(1 << bit) | ((value >> k & 1) as u8) << bit;
    }
}

/// What holds of every descriptor accepted, whatever its bytes were.
fn check(d: &Descriptor, r: &mut Rng) {
    assert!(d.collections.len() <= MAX_COLLECTIONS && d.fields.len() <= MAX_FIELDS);
    assert!(d.fields.iter().map(|f| f.usages.len()).sum::<usize>() <= MAX_USAGES);
    assert!(d.collections.iter().enumerate().all(|(i, c)| c.parent.is_none_or(|p| usize::from(p) < i)));
    assert!(d.fields.iter().all(|f| f.id == 0) || d.fields.iter().all(|f| f.id != 0));
    let mut ends = vec![0u32; 3 * 256];
    for f in &d.fields {
        let end = &mut ends[f.kind as usize * 256 + usize::from(f.id)];
        assert_eq!(f.bit, *end, "a report's fields follow each other");
        *end += u32::from(f.bits) * u32::from(f.count);
        assert!(*end <= MAX_REPORT_BITS && (1..=32).contains(&f.bits) && f.count != 0 && f.flags <= 0x1FF);
        assert!(f.flags & VARIABLE == 0 || f.usages.len() <= usize::from(f.count));
        assert!(usize::from(f.collection) < d.collections.len());
    }
    // Values of some fields: of all in most descriptors, of a few where there are many or reports are long.
    let longest = ends.iter().max().map_or(0, |&b| b as usize / 8);
    for _ in 0..d.fields.len().min(if longest > 1024 { 2 } else { 24 }) {
        let f = &d.fields[r.below(d.fields.len())];
        let bytes = d.report_bytes(f.kind, f.id);
        assert_eq!(bytes, ends[f.kind as usize * 256 + usize::from(f.id)].div_ceil(8) as usize + usize::from(f.id != 0));
        let mut report: Vec<u8> = (0..bytes).map(|_| r.next() as u8).collect();
        if f.id != 0 {
            report[0] = f.id;
        }
        assert_eq!(f.get(&report, f.count), None);
        assert_eq!(f.usage(f.count), None);
        for i in [0, r.below(usize::from(f.count)) as u16, f.count - 1] {
            assert_eq!(f.get(&report, i), Some(slow_get(f, &report, i)));
            // Any value of the field's size, taken from random bits.
            let value = slow_get(&Field { bit: 0, id: 0, ..f.clone() }, &r.next().to_le_bytes(), 0);
            let mut expected = report.clone();
            slow_set(f, &mut expected, i, value);
            assert!(f.set(&mut report, i, value));
            assert!(report == expected, "only the value's own bits change");
            assert_eq!(f.get(&report, i), Some(value));
        }
    }
}

#[test]
fn boot_keyboard() {
    let d = parse(KEYBOARD).unwrap();
    assert_eq!(d.collections, [Collection { kind: 1, page: 1, usage: 6, parent: None }]);
    use Kind::{Input, Output};
    assert_eq!(
        layout(&d),
        [(Input, 0, 0, 1, 8, 7, 0), (Input, 0, 8, 8, 1, 7, 0), (Output, 0, 0, 1, 5, 8, 0), (Output, 0, 5, 3, 1, 8, 0), (Input, 0, 16, 8, 6, 7, 0)]
    );
    assert_eq!((d.report_bytes(Input, 0), d.report_bytes(Output, 0), d.report_bytes(Kind::Feature, 0), d.report_bytes(Input, 1)), (8, 1, 0, 0));
    let (modifiers, padding, keys) = (&d.fields[0], &d.fields[1], &d.fields[4]);
    assert_eq!((modifiers.usage(0), modifiers.usage(7), modifiers.usage(8)), (Some(0xE0), Some(0xE7), None));
    assert!(padding.flags == CONSTANT && padding.usages.is_empty() && padding.usage(0).is_none());
    // Right Alt, A and Delete.
    let report = [0x40, 0, 0x04, 0x4C, 0, 0, 0, 0];
    assert_eq!((0..8).map(|i| modifiers.get(&report, i).unwrap()).collect::<Vec<_>>(), [0, 0, 0, 0, 0, 0, 1, 0]);
    let on: Vec<_> = (0..6).filter_map(|i| keys.array_usage(keys.get(&report, i)?)).filter(|&u| u != 0).collect();
    assert_eq!(on, [0x04, 0x4C]);
    assert_eq!((keys.array_usage(0x65), keys.array_usage(0x66), keys.array_usage(-1)), (Some(0x65), None, None));
}

#[test]
fn mouse_and_tablet() {
    let d = parse(MOUSE).unwrap();
    assert_eq!(d.collections[1], Collection { kind: 0, page: 1, usage: 1, parent: Some(0) });
    let axes = &d.fields[2];
    assert_eq!((axes.bit, axes.flags, axes.logical, &axes.usages[..], axes.collection), (8, 6, (-127, 127), &[0x30, 0x31, 0x38][..], 1));
    let report = [0b101, 0xFF, 0x7F, 0x81];
    assert_eq!([0, 1, 2].map(|i| axes.get(&report, i).unwrap()), [-1, 127, -127]);
    assert_eq!([0, 1, 2].map(|i| d.fields[0].get(&report, i).unwrap()), [1, 0, 1]);
    assert_eq!(d.report_bytes(Kind::Input, 0), 4);

    let d = parse(TABLET).unwrap();
    let (xy, wheel) = (&d.fields[2], &d.fields[3]);
    assert_eq!((xy.bit, xy.bits, xy.logical, xy.physical), (8, 16, (0, 0x7FFF), (0, 0x7FFF)));
    assert_eq!((wheel.bit, wheel.logical, wheel.physical), (40, (-127, 127), (0, 0)));
    let report = [0, 0x34, 0x12, 0xFF, 0x7F, 0xFE];
    assert_eq!((xy.get(&report, 0), xy.get(&report, 1), wheel.get(&report, 0)), (Some(0x1234), Some(0x7FFF), Some(-2)));
}

#[test]
fn gamepad() {
    let d = parse(GAMEPAD).unwrap();
    use Kind::{Feature, Input, Output};
    assert_eq!(
        layout(&d),
        [
            (Input, 1, 0, 8, 4, 1, 0),
            (Input, 1, 32, 4, 1, 1, 0),
            (Input, 1, 36, 1, 13, 9, 0),
            (Input, 1, 49, 7, 1, 9, 0),
            (Feature, 1, 0, 8, 2, 0xFF00, 0),
            (Output, 5, 0, 8, 31, 0xFF00, 0),
            (Feature, 5, 0, 8, 4, 0xFF00, 0),
        ]
    );
    let sizes = [(Input, 1), (Output, 5), (Feature, 1), (Feature, 5), (Input, 5), (Input, 0)].map(|(k, id)| d.report_bytes(k, id));
    assert_eq!(sizes, [8, 32, 3, 5, 0, 0]);
    let (axes, hat, buttons) = (&d.fields[0], &d.fields[1], &d.fields[2]);
    assert_eq!((hat.flags, hat.logical, hat.physical, hat.unit), (0x42, (0, 7), (0, 315), 0x14));
    assert_eq!((buttons.physical, buttons.unit, &buttons.usages[..]), ((0, 0), 0, &(1..=13).collect::<Vec<u16>>()[..]));
    // Buttons 1 and 13, the hat centered (its null state).
    let mut report = [1, 0x80, 0x7F, 0, 0xFF, 0x18, 0x00, 0x01];
    assert_eq!([0, 1, 2, 3].map(|i| axes.get(&report, i).unwrap()), [128, 127, 0, 255]);
    assert_eq!(hat.get(&report, 0), Some(8));
    assert_eq!((0..13).filter(|&i| buttons.get(&report, i) == Some(1)).collect::<Vec<_>>(), [0, 12]);
    assert!(hat.set(&mut report, 0, 3) && !hat.set(&mut report, 0, 16) && !hat.set(&mut report, 0, -1));
    assert_eq!(report[5], 0x13);
    // Another report's ID, and one cut short.
    report[0] = 5;
    assert!(axes.get(&report, 0).is_none() && !axes.set(&mut report, 0, 0));
    assert!(axes.get(&[1, 9], 0) == Some(9) && axes.get(&[1, 9], 1).is_none() && axes.get(&[], 0).is_none());
}

#[test]
fn joysticks() {
    let d = parse(JOYSTICK).unwrap();
    assert_eq!(d.fields.iter().map(|f| (f.bit, f.bits, f.count, f.collection)).collect::<Vec<_>>(), [(0, 10, 2, 1), (20, 12, 1, 1), (32, 12, 1, 1), (44, 1, 4, 0)]);
    assert_eq!(d.report_bytes(Kind::Input, 0), 6);
    // X 0x2A5, Y 0x15A, Rz -2, slider 0xABC, button 4: written low bits first.
    let packed = (0x2A5u64 | 0x15A << 10 | 0xFFE << 20 | 0xABC << 32 | 8 << 44).to_le_bytes();
    let v = |f: usize, i| d.fields[f].get(&packed[..6], i).unwrap();
    assert_eq!([v(0, 0), v(0, 1), v(1, 0), v(2, 0), v(3, 2), v(3, 3)], [0x2A5, 0x15A, -2, 0xABC, 0, 1]);
    let mut report = [0; 6];
    assert!(d.fields[0].set(&mut report, 0, 0x2A5) && d.fields[0].set(&mut report, 1, 0x15A) && d.fields[1].set(&mut report, 0, -2));
    assert!(d.fields[2].set(&mut report, 0, 0xABC) && d.fields[3].set(&mut report, 3, 1));
    assert_eq!(report, packed[..6]);
    assert!(!d.fields[1].set(&mut report, 0, 2048) && !d.fields[1].set(&mut report, 0, -2049) && !d.fields[0].set(&mut report, 0, 1024));
    assert_eq!(report, packed[..6]);

    let d = parse(SIXTEEN).unwrap();
    let axes = &d.fields[0];
    assert_eq!((axes.logical, axes.count, axes.usage(5), d.report_bytes(Kind::Input, 0)), ((-32768, 32767), 6, Some(0x35), 16));
    let mut report = [0; 16];
    for (i, v) in [-32768, 32767, -1, 0, 1, -12345].into_iter().enumerate() {
        assert!(axes.set(&mut report, i as u16, v));
        assert_eq!(axes.get(&report, i as u16), Some(v));
    }
    assert_eq!(report[..6], [0, 0x80, 0xFF, 0x7F, 0xFF, 0xFF]);

    let d = parse(TWO_PADS).unwrap();
    assert_eq!(d.collections.iter().map(|c| (c.kind, c.usage, c.parent)).collect::<Vec<_>>(), [(1, 4, None), (0, 1, Some(0)), (1, 4, None), (0, 1, Some(2))]);
    assert_eq!(d.fields.iter().map(|f| (f.id, f.bit, f.collection)).collect::<Vec<_>>(), [(1, 0, 1), (1, 16, 0), (2, 0, 3), (2, 16, 2)]);
    assert_eq!((d.report_bytes(Kind::Input, 1), d.report_bytes(Kind::Input, 2)), (4, 4));
}

#[test]
fn arrays() {
    let d = parse(CONSUMER).unwrap();
    assert_eq!(d.fields.iter().map(|f| (f.id, f.usages.len(), f.logical)).collect::<Vec<_>>(), [(3, 0x400, (0, 0x3FF)), (4, 0x1000, (0, 0xFFF))]);
    // Volume up and mute.
    let report = [3, 0xE9, 0x00, 0xE2, 0x00];
    assert_eq!([0, 1].map(|i| d.fields[0].array_usage(d.fields[0].get(&report, i).unwrap())), [Some(0xE9), Some(0xE2)]);
    // Values from 1; a usage on another page keeps its place as 0.
    let f = only(&[0x15, 0x01, 0x25, 0x04, 0x75, 0x03, 0x95, 0x01, 0x09, 0x30, 0x0B, 0xE9, 0, 0x0C, 0, 0x09, 0x31, 0x81, 0x00]);
    assert_eq!((f.page, &f.usages[..]), (1, &[0x30, 0, 0x31][..]));
    assert_eq!([0, 1, 2, 3, 4, 5].map(|v| f.array_usage(v)), [None, Some(0x30), Some(0), Some(0x31), None, None]);
}

#[test]
fn push_and_pop() {
    let d = parse(PUSH_POP).unwrap();
    assert_eq!(layout(&d), [(Kind::Input, 0, 0, 1, 4, 9, 0), (Kind::Input, 0, 4, 1, 4, 9, 0), (Kind::Input, 0, 8, 8, 2, 1, 0)]);
    assert_eq!((d.fields[0].logical, d.fields[2].logical), ((0, 1), (0, 255)));
    assert_eq!(inside(&[0xB4]), Err(Error::BadPop));
    assert!(inside(&[0xA4; MAX_PUSHED]).is_ok());
    assert_eq!(inside(&[0xA4; MAX_PUSHED + 1]), Err(Error::TooMany));
    // Locals are not saved and Push does not reset them; every main item does.
    let d = inside(&[0x75, 8, 0x95, 1, 0x09, 0x30, 0xA4, 0x81, 2, 0xB4, 0x81, 2]).unwrap();
    assert_eq!(d.fields.iter().map(|f| f.usages.len()).collect::<Vec<_>>(), [1, 0]);
}

#[test]
fn delimited_sets() {
    let d = parse(DELIMITERS).unwrap();
    assert_eq!(d.collections[0].usage, 4);
    assert_eq!(d.fields[0].usages, [0x30, 0x31]);
    assert_eq!(d.fields[1].usages, [1, 2, 3, 4, 5, 6, 7, 8]);
    for bad in [&[0xA9, 1, 0xA9, 1][..], &[0xA9, 0], &[0xA9, 2], &[0xA9, 1, 0x09, 0x30, 0x81, 2], &[0xA9, 1, 0xA1, 0], &[0xA9, 1]] {
        assert_eq!(inside(bad), Err(Error::BadDelimiter));
    }
}

#[test]
fn extended_usages() {
    let d = parse(EXTENDED).unwrap();
    assert_eq!(d.collections[0], Collection { kind: 1, page: 1, usage: 5, parent: None });
    assert_eq!(layout(&d), [(Kind::Input, 0, 0, 8, 2, 1, 0), (Kind::Input, 0, 16, 8, 4, 2, 0), (Kind::Input, 0, 48, 1, 8, 9, 0)]);
    // The last usage stands for the values left.
    assert_eq!([0, 1, 2, 3, 4].map(|i| d.fields[1].usage(i)), [Some(0xC4), Some(0xC5), Some(0xC5), Some(0xC5), None]);
    assert_eq!(d.fields[2].usages, [1, 2, 3, 4, 5, 6, 7, 8]);
    // A short usage is on the page in force at the main item, not where it stands.
    let f = only(&[0x09, 0x30, 0x05, 0x02, 0x75, 8, 0x95, 1, 0x81, 2]);
    assert_eq!((f.page, &f.usages[..]), (2, &[0x30][..]));
    // More usages than values: only as many are kept, and pages past them split nothing.
    let f = only(&[0x09, 0x30, 0x0B, 1, 0, 9, 0, 0x75, 8, 0x95, 1, 0x81, 2]);
    assert_eq!((f.page, &f.usages[..], f.count), (1, &[0x30][..], 1));
}

#[test]
fn usage_ranges() {
    let f = |items: &[u8]| inside(&[items, &[0x75, 1, 0x95, 4, 0x81, 2]].concat()).map(|d| d.fields[0].usages.clone());
    assert_eq!(f(&[0x29, 0x03, 0x19, 0x02]), Ok(vec![2, 3]));
    assert_eq!(f(&[0x09, 0x30, 0x19, 0x01, 0x29, 0x02]), Ok(vec![0x30, 1, 2]));
    assert_eq!(f(&[0x19, 0x01]), Ok(vec![]));
    assert_eq!(f(&[0x1A, 0xFE, 0xFF, 0x2A, 0xFF, 0xFF]), Ok(vec![0xFFFE, 0xFFFF]));
    assert_eq!(f(&[0x19, 0x02, 0x29, 0x01]), Err(Error::BadUsageRange));
    assert_eq!(f(&[0x1B, 1, 0, 9, 0, 0x2B, 2, 0, 8, 0]), Err(Error::BadUsageRange));
}

#[test]
fn numbers() {
    let logical = |items: &[u8]| only(&[items, &[0x75, 8, 0x95, 1, 0x81, 2]].concat()).logical;
    assert_eq!(logical(&[0x15, 0, 0x25, 0xFF]), (0, 255));
    assert_eq!(logical(&[0x15, 0, 0x26, 0xFF, 0xFF]), (0, 65535));
    assert_eq!(logical(&[0x15, 0, 0x27, 0xFF, 0xFF, 0xFF, 0xFF]), (0, -1));
    assert_eq!(logical(&[0x25, 0xFF, 0x15, 1]), (1, 255));
    assert_eq!(logical(&[0x15, 0x80, 0x25, 0xFF]), (-128, -1));
    assert_eq!(logical(&[0x16, 0, 0x80, 0x26, 0xFF, 0x7F]), (-32768, 32767));
    assert_eq!(logical(&[0x14, 0x24]), (0, 0));
    assert_eq!(logical(&[0x15, 5, 0x25, 3]), (5, 3));

    let exponent = |items: &[u8]| only(&[items, &[0x75, 8, 0x95, 1, 0x81, 2]].concat()).exponent;
    let cases: [(&[u8], i8); 8] =
        [(&[0x55, 0x0F], -1), (&[0x55, 0x08], -8), (&[0x55, 0x07], 7), (&[0x55, 0xFF], -1), (&[0x55, 0xFD], -3), (&[0x56, 0xFE, 0xFF], -2), (&[0x54], 0), (&[0x56, 0xFF, 0x7F], 127)];
    for (items, e) in cases {
        assert_eq!(exponent(items), e, "{items:x?}");
    }
    // Nine bits of flags, from an item of two bytes; none from an empty one.
    assert_eq!(only(&[0x75, 8, 0x95, 1, 0x82, 0x02, 0xFF]).flags, 0x102);
    assert_eq!(only(&[0x75, 8, 0x95, 1, 0x80]).flags, 0);
}

#[test]
fn wide_and_empty_values() {
    // 100 bits of padding, then a vendor value of 64 bits, twice.
    let d = inside(&[0x75, 100, 0x95, 1, 0x81, 1, 0x09, 0x20, 0x09, 0x21, 0x75, 64, 0x95, 2, 0x81, 2]).unwrap();
    assert_eq!(d.fields.iter().map(|f| (f.bit, f.bits, f.count, f.usages.len())).collect::<Vec<_>>(), [(0, 32, 3, 0), (96, 4, 1, 0), (100, 32, 4, 1)]);
    assert_eq!(d.report_bytes(Kind::Input, 0), 29);
    // Size or count 0 makes nothing, but still ends the locals' life.
    let d = inside(&[0x09, 0x30, 0x81, 2, 0x75, 8, 0x81, 2, 0x95, 1, 0x81, 2]).unwrap();
    assert!(d.fields.len() == 1 && d.fields[0].usages.is_empty());
}

#[test]
fn report_ids() {
    let one = [0x75, 8, 0x95, 1, 0x81, 2];
    assert_eq!(inside(&[0x85, 0]), Err(Error::BadReportId));
    assert_eq!(inside(&[0x86, 0, 1]), Err(Error::BadReportId));
    assert_eq!(inside(&[&one[..], &[0x85, 1], &one].concat()), Err(Error::NoReportId));
    // A Pop back to before the first ID.
    assert_eq!(inside(&[&[0xA4, 0x85, 1, 0xB4][..], &one].concat()), Err(Error::NoReportId));
    // Back to an earlier ID: its report goes on.
    let d = inside(&[&[0x85, 1][..], &one, &[0x85, 255], &one, &[0x85, 1], &one].concat()).unwrap();
    assert_eq!(d.fields.iter().map(|f| (f.id, f.bit)).collect::<Vec<_>>(), [(1, 0), (255, 0), (1, 8)]);
    assert_eq!((d.report_bytes(Kind::Input, 1), d.report_bytes(Kind::Input, 255)), (3, 2));
}

#[test]
fn structure() {
    assert_eq!(parse(&[]), Ok(Descriptor::default()));
    assert_eq!(parse(&[0xC0]), Err(Error::NotOpen));
    assert_eq!(parse(&[0xA1, 1, 0xC0, 0xC0]), Err(Error::NotOpen));
    assert_eq!(parse(&[0x75, 8, 0x95, 1, 0x81, 2]), Err(Error::NoCollection));
    assert_eq!(parse(&KEYBOARD[..KEYBOARD.len() - 1]), parse(KEYBOARD));
    // Long and reserved items, designators and strings change nothing.
    let mut noisy = vec![0xFE, 3, 0xF0, 1, 2, 3, 0xFE, 0, 0];
    noisy.extend_from_slice(&KEYBOARD[..6]);
    noisy.extend_from_slice(&[0x39, 1, 0x79, 2, 0x4A, 1, 1, 0x0C, 0xF5, 9, 0xC4, 0x00]);
    noisy.extend_from_slice(&KEYBOARD[6..]);
    assert_eq!(parse(&noisy), parse(KEYBOARD));
    for cut in [&[0xFE][..], &[0xFE, 0], &[0xFE, 1, 0], &[0x05], &[0x06, 0], &[0x07, 0, 0, 0]] {
        assert_eq!(parse(cut), Err(Error::Truncated));
    }
}

#[test]
fn limits() {
    let mut r = Rng(1);
    let mut ok = |d: Result<Descriptor, Error>| check(&d.unwrap(), &mut r);
    assert_eq!(parse(&vec![0; MAX_DESCRIPTOR + 1]), Err(Error::TooLong));
    ok(parse(&vec![0; MAX_DESCRIPTOR]));
    ok(parse(&vec![0xA0; MAX_COLLECTIONS]));
    assert_eq!(parse(&vec![0xA0; MAX_COLLECTIONS + 1]), Err(Error::TooMany));
    let fields = |n| inside(&[&[0x75, 1, 0x95, 1][..], &vec![0x80; n]].concat());
    ok(fields(MAX_FIELDS));
    assert_eq!(fields(MAX_FIELDS + 1), Err(Error::TooMany));
    // A page of usages in an array, twice; a range for a few variables costs only those.
    let page = [0x1A, 0, 0, 0x2A, 0xFF, 0xFF, 0x81, 0];
    let arrays = |n| inside(&[&[0x75, 16, 0x95, 1][..], &page.repeat(n)].concat());
    ok(arrays(2));
    assert_eq!(arrays(3), Err(Error::TooMany));
    // (Both pieces of a value of 40 bits keep its usage: with a page twice, less one, two are too many.)
    let wide = |n: usize| {
        let mut d = vec![0x05, 0x01, 0xA1, 0x01, 0x75, 0x01, 0x95, 0x01];
        d.extend([0x1A, 0, 0, 0x2A, 0xFF, 0xFF, 0x81, 0x00, 0x1A, 0, 0, 0x2A, 0xFE, 0xFF, 0x81, 0x00, 0x75, 40]);
        d.extend([0x09, 0x30, 0x81, 0x02].repeat(n));
        parse(&d).map(|d| check(&d, &mut Rng(1)))
    };
    assert_eq!((wide(0), wide(1)), (Ok(()), Err(Error::TooMany)));
    ok(inside(&[&[0x75, 1, 0x95, 4][..], &[0x1A, 0, 0, 0x2A, 0xFF, 0xFF, 0x81, 2].repeat(1000)].concat()));
    // Reports: exactly the limit, a bit more, sizes and counts that overflow 32 bits.
    ok(inside(&[0x75, 32, 0x96, 0, 0x40, 0x81, 1]));
    assert_eq!(inside(&[0x75, 32, 0x96, 0, 0x40, 0x81, 1, 0x75, 1, 0x95, 1, 0x81, 1]), Err(Error::ReportTooLong));
    ok(inside(&[0x77, 0, 0, 8, 0, 0x95, 1, 0x81, 1]));
    ok(inside(&[0x75, 1, 0x96, 0xFF, 0xFF, 0x81, 1]));
    assert_eq!(inside(&[0x75, 1, 0x97, 0, 0, 1, 0, 0x81, 1]), Err(Error::ReportTooLong));
    assert_eq!(inside(&[0x77, 0xFF, 0xFF, 0xFF, 0xFF, 0x97, 0xFF, 0xFF, 0xFF, 0xFF, 0x81, 1]), Err(Error::ReportTooLong));
}

#[test]
fn get_and_set_against_the_reference() {
    let mut r = Rng(0x0405);
    for (bits, bit) in (1..=32).flat_map(|bits| (0..=16).map(move |bit| (bits, bit))) {
        for (id, min) in [(0, 0), (0, -1), (7, 0), (7, -1)] {
            let f = Field { id, bit, bits, count: 3, logical: (min, 0), ..only(&[0x75, 8, 0x95, 1, 0x81, 2]) };
            let end = start(&f, 3).div_ceil(8);
            for _ in 0..8 {
                let mut report: Vec<u8> = (0..end + 1).map(|_| r.next() as u8).collect();
                report[0] = if id != 0 { id } else { report[0] };
                for i in 0..3 {
                    assert_eq!(f.get(&report, i), Some(slow_get(&f, &report, i)));
                    let value = (r.next() as i32) >> r.below(32);
                    let (low, high) = if min < 0 { (-1i64 << (bits - 1), (1i64 << (bits - 1)) - 1) } else { (0, (1i64 << bits) - 1) };
                    let fits = (low..=high).contains(&i64::from(value)) || (min == 0 && bits == 32);
                    let mut expected = report.clone();
                    if fits {
                        slow_set(&f, &mut expected, i, value);
                    }
                    assert_eq!(f.set(&mut report, i, value), fits);
                    assert_eq!(report, expected);
                    assert!(!fits || f.get(&report, i) == Some(value));
                }
                // The last value needs the last byte it reaches; there is no fourth.
                assert!(f.get(&report[..end], 2).is_some() && f.get(&report[..end - 1], 2).is_none() && f.get(&report, 3).is_none());
                assert!(!f.set(&mut report[..end - 1], 2, 0) && !f.set(&mut report, 3, 0));
            }
        }
    }
    // Fields made by hand, out of any range: refused, nothing overflows.
    let f = only(&[0x75, 8, 0x95, 1, 0x81, 2]);
    for (bit, bits) in [(0, 0), (0, 33), (0, 255), (u32::MAX, 32)] {
        let f = Field { bit, bits, count: 0xFFFF, id: 1, ..f.clone() };
        assert!(f.get(&[1; 64], 0xFFFE).is_none() && !f.set(&mut [1; 64], 0xFFFE, 0));
    }
}

#[test]
fn every_truncation() {
    let mut r = Rng(0x7C);
    for whole in ALL {
        check(&parse(whole).unwrap(), &mut r);
        let mut boundary = 0;
        for end in 0..whole.len() {
            if end > boundary {
                boundary += 1 + [0, 1, 2, 4][usize::from(whole[boundary] & 3)];
            }
            match parse(&whole[..end]) {
                Ok(d) => {
                    assert_eq!(end, boundary);
                    check(&d, &mut r);
                }
                Err(e) => assert!(e == Error::Truncated && end != boundary, "{e:?} at {end}"),
            }
        }
    }
}

#[test]
fn mutants() {
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let mut accepted = 0;
    let mut errors = std::collections::HashSet::new();
    for _ in 0..300_000 {
        let mut d = ALL[r.below(ALL.len())].to_vec();
        for _ in 0..1 + r.below(4) {
            let at = r.below(d.len());
            match r.below(8) {
                0 => d[at] ^= 1 << r.below(8),
                1 => d[at] = r.next() as u8,
                2 => d[at] = [0, 1, 0x7F, 0x80, 0xFF, 0x20, 0x21, 0xFE][r.below(8)],
                3 => d.insert(at, r.next() as u8),
                4 if d.len() > 1 => drop(d.remove(at)),
                5 => {
                    // A piece of it again, or of another descriptor.
                    let from = if r.below(2) == 0 { d.clone() } else { ALL[r.below(ALL.len())].to_vec() };
                    let a = r.below(from.len());
                    let b = a + 1 + r.below(from.len() - a);
                    d.splice(at..at, from[a..b].iter().copied());
                }
                6 => {
                    // A whole item, with data at an edge.
                    let prefix = [0x05, 0x15, 0x26, 0x75, 0x76, 0x95, 0x96, 0x85, 0x09, 0x1A, 0x2A, 0x81, 0x91, 0xB1, 0xA1, 0xC0, 0xA4, 0xB4, 0xA9][r.below(19)];
                    let data = [0u16, 1, 2, 8, 33, 0xFF, 0x7FFF, 0xFFFF][r.below(8)].to_le_bytes();
                    d.splice(at..at, [&[prefix], &data[..usize::from(prefix & 3)]].concat());
                }
                _ => d.truncate(at + 1),
            }
        }
        match parse(&d) {
            Ok(d) => {
                accepted += 1;
                check(&d, &mut r);
            }
            Err(e) => drop(errors.insert(format!("{e:?}"))),
        }
    }
    // The mutants reach both sides: enough descriptors that parse, and most of the errors.
    assert!(accepted > 50_000 && errors.len() >= 8, "{accepted} accepted, {errors:?}");
}
