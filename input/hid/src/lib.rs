//! HID report descriptors (HID 1.11, section 6.2.2) and the values of the
//! reports they describe: the one place where a report's bits are read,
//! in the kernel (`drivers/usb/gamepad.rs`) and in `hid.dll`.
//!
//! A report is passed here as it travels: on a device whose descriptor has
//! report IDs its first byte is the ID, on one without there is no such
//! byte (Windows's HidP functions put a zero there; `hid.dll` takes it
//! off). [`Field::bit`] counts from after the ID's byte in both cases, so
//! only [`Field::get`], [`Field::set`] and [`Descriptor::report_bytes`]
//! need to know of it.
//!
//! [`parse`] comes with Phase 7 piece 9; until then it refuses every
//! descriptor, and whoever needs a [`Descriptor`] builds it by hand.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;

/// What a report descriptor says.
#[derive(Clone, Debug, Default)]
pub struct Descriptor {
    pub collections: Vec<Collection>,
    pub fields: Vec<Field>,
}

/// A collection: 0 physical, 1 application, 2 logical, ...
#[derive(Clone, Copy, Debug)]
pub struct Collection {
    pub kind: u8,
    pub page: u16,
    pub usage: u16,
    /// Its index in [`Descriptor::collections`]; None: a top-level one.
    pub parent: Option<u16>,
}

/// Which of a device's reports a field is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Input,
    Output,
    Feature,
}

/// One main item: `count` values of `bits` bits each, side by side.
#[derive(Clone, Debug)]
pub struct Field {
    pub kind: Kind,
    /// The report ID; 0: the device has none.
    pub id: u8,
    /// Where the first value starts, counted after the ID's byte.
    pub bit: u32,
    /// Bits of one value, 1 to 32.
    pub bits: u8,
    pub count: u16,
    /// As the item has them: 1 constant, 2 variable, 4 relative.
    pub flags: u16,
    pub page: u16,
    /// Variable: value `i` is `usages[min(i, last)]`. Array: value `v` is
    /// `usages[v - logical.0]`.
    pub usages: Vec<u16>,
    /// Its index in [`Descriptor::collections`].
    pub collection: u16,
    pub logical: (i32, i32),
    pub physical: (i32, i32),
    pub unit: u32,
    pub exponent: i8,
}

/// Why a descriptor was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// It cannot be read yet (piece 9 writes the parser).
    Unsupported,
}

/// Reads a report descriptor.
pub fn parse(_descriptor: &[u8]) -> Result<Descriptor, Error> {
    Err(Error::Unsupported)
}

impl Descriptor {
    /// Bytes of a report, with its ID's byte if it has one; 0 if there is
    /// no such report.
    pub fn report_bytes(&self, kind: Kind, id: u8) -> usize {
        let end = |f: &Field| u64::from(f.bit) + u64::from(f.bits) * u64::from(f.count);
        match self.fields.iter().filter(|f| f.kind == kind && f.id == id).map(end).max() {
            Some(bits) => bits.div_ceil(8) as usize + usize::from(id != 0),
            None => 0,
        }
    }
}

impl Field {
    /// Where value `i` starts in a report of `len` bytes, in bits from the
    /// report's first byte; None if there is no such value or the report
    /// ends before it does.
    fn place(&self, len: usize, i: u16) -> Option<u64> {
        if i >= self.count || !(1..=32).contains(&self.bits) {
            return None;
        }
        let id = if self.id != 0 { 8 } else { 0 };
        let at = id + u64::from(self.bit) + u64::from(self.bits) * u64::from(i);
        (at + u64::from(self.bits) <= len as u64 * 8).then_some(at)
    }

    /// Whether `report` is the one this field is in.
    fn mine(&self, report: &[u8]) -> bool {
        self.id == 0 || report.first() == Some(&self.id)
    }

    /// Value `i`, signed if the logical minimum is negative (else a value
    /// of 32 bits keeps its bits). None if the report is another's (its
    /// first byte is not this field's ID) or too short.
    pub fn get(&self, report: &[u8], i: u16) -> Option<i32> {
        let at = self.place(report.len(), i).filter(|_| self.mine(report))?;
        // At most 5 bytes hold a value.
        let first = (at / 8) as usize;
        let last = ((at + u64::from(self.bits) - 1) / 8) as usize;
        let raw = report[first..=last].iter().rev().fold(0u64, |v, &b| v << 8 | u64::from(b)) >> (at % 8);
        // The value's top bit to bit 31, and back with or without its sign.
        let spare = 32 - u32::from(self.bits);
        let top = (raw as u32) << spare;
        Some(if self.logical.0 < 0 { top as i32 >> spare } else { (top >> spare) as i32 })
    }

    /// Writes value `i` and leaves the other bits alone. False, with
    /// nothing written, where [`get`](Field::get) gives None (the ID's byte
    /// is the caller's to write first) and for a value that `bits` bits
    /// cannot hold.
    pub fn set(&self, report: &mut [u8], i: u16, value: i32) -> bool {
        let Some(at) = self.place(report.len(), i).filter(|_| self.mine(report)) else {
            return false;
        };
        let spare = 32 - u32::from(self.bits);
        let fits = if self.logical.0 < 0 { value << spare >> spare == value } else { (value as u32) << spare >> spare == value as u32 };
        if !fits {
            return false;
        }
        for k in 0..u64::from(self.bits) {
            let (byte, mask) = (((at + k) / 8) as usize, 1u8 << ((at + k) % 8));
            if value >> k & 1 != 0 {
                report[byte] |= mask;
            } else {
                report[byte] &= !mask;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn field(id: u8, bit: u32, bits: u8, count: u16, min: i32) -> Field {
        Field { kind: Kind::Input, id, bit, bits, count, flags: 2, page: 1, usages: vec![0x30], collection: 0, logical: (min, 0), physical: (0, 0), unit: 0, exponent: 0 }
    }

    #[test]
    fn values_across_bytes() {
        // Two values of 12 bits after a nibble: 0xABC and 0x123.
        let f = field(0, 4, 12, 2, 0);
        let r = [0xC5, 0xAB, 0x23, 0xF1];
        assert_eq!((f.get(&r, 0), f.get(&r, 1), f.get(&r, 2)), (Some(0xABC), Some(0x123), None));
        assert_eq!(f.get(&r[..3], 1), None);
        // 32 bits that begin inside a byte.
        let f = field(0, 3, 32, 1, 0);
        let r = (0xDEAD_BEEFu64 << 3).to_le_bytes();
        assert_eq!(f.get(&r[..5], 0), Some(0xDEAD_BEEFu32 as i32));
        assert_eq!(f.get(&r[..4], 0), None);
    }

    #[test]
    fn signs() {
        let r = [0xFF, 0x80, 0x7F];
        let f = |min| field(0, 0, 8, 3, min);
        assert_eq!([0, 1, 2].map(|i| f(-128).get(&r, i).unwrap()), [-1, -128, 127]);
        assert_eq!([0, 1, 2].map(|i| f(0).get(&r, i).unwrap()), [255, 128, 127]);
    }

    #[test]
    fn report_ids() {
        let f = field(3, 0, 8, 1, 0);
        assert_eq!(f.get(&[3, 9], 0), Some(9));
        assert_eq!(f.get(&[2, 9], 0), None);
        assert_eq!(f.get(&[3], 0), None);
        let d = Descriptor { collections: vec![], fields: vec![field(3, 0, 1, 11, 0), field(3, 16, 8, 2, 0), field(0, 0, 1, 3, 0)] };
        assert_eq!(d.report_bytes(Kind::Input, 3), 5);
        assert_eq!(d.report_bytes(Kind::Input, 0), 1);
        assert_eq!(d.report_bytes(Kind::Output, 3), 0);
    }

    #[test]
    fn set_is_get_backwards() {
        for (id, bit, bits, min) in [(0, 5, 10, -512), (7, 1, 1, 0), (0, 7, 32, -1), (7, 3, 32, 0), (0, 0, 16, -32768)] {
            let f = field(id, bit, bits, 3, min);
            for fill in [0u8, 0xFF] {
                let mut r = [fill; 16];
                r[0] = if id != 0 { id } else { fill };
                let before = r;
                let old = f.get(&r, 1).unwrap();
                let new = if min < 0 { -1 - old } else { old ^ 1 };
                assert!(f.set(&mut r, 1, new));
                assert_eq!(f.get(&r, 1), Some(new));
                assert_eq!((f.get(&r, 0), f.get(&r, 2)), (f.get(&before, 0), f.get(&before, 2)));
                // Nothing beside it changed.
                assert!(f.set(&mut r, 1, old));
                assert_eq!(r, before);
            }
        }
    }

    #[test]
    fn set_refuses() {
        let mut r = [1u8, 0];
        assert!(!field(2, 0, 8, 1, 0).set(&mut r, 0, 1)); // another report
        assert!(!field(0, 0, 8, 2, 0).set(&mut r, 2, 1)); // no such value
        assert!(!field(0, 12, 8, 1, 0).set(&mut r, 0, 1)); // past the end
        assert!(!field(0, 0, 8, 1, 0).set(&mut r, 0, 256));
        assert!(!field(0, 0, 8, 1, 0).set(&mut r, 0, -1));
        assert!(!field(0, 0, 8, 1, -128).set(&mut r, 0, 128));
        assert_eq!(r, [1, 0]);
    }
}
