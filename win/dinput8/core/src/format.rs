//! Data formats: which object of a device goes where in the program's
//! structure. The rules are Windows 11's, measured with
//! `win/tests/c/diformat.c`.

use crate::object::*;
use alloc::vec;
use alloc::vec::Vec;
use opos_com::Guid;

/// DIDF_*: whether relative axes are to be shown as positions.
pub const DIDF_ABSAXIS: u32 = 1;
pub const DIDF_RELAXIS: u32 = 2;

/// One DIOBJECTDATAFORMAT: what the program wants at `offset`.
#[derive(Clone, Copy)]
pub struct Wanted {
    pub guid: Option<Guid>,
    pub offset: u32,
    pub kind: u32,
    pub flags: u32,
}

/// An object's place in the program's structure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    /// Of the device's objects.
    pub object: usize,
    pub offset: u32,
}

/// A data format laid over a device's objects.
#[derive(Clone, Debug, PartialEq)]
pub struct Format {
    pub size: u32,
    pub slots: Vec<Slot>,
    /// Where the program wanted a POV the device does not have: it reads
    /// as centred.
    no_pov: Vec<u32>,
}

impl Format {
    /// None where Windows answers E_INVALIDARG.
    pub fn new(objects: &[Object], flags: u32, size: u32, wanted: &[Wanted]) -> Option<Format> {
        if !size.is_multiple_of(4) || flags & !(DIDF_ABSAXIS | DIDF_RELAXIS) != 0 || flags == DIDF_ABSAXIS | DIDF_RELAXIS {
            return None;
        }
        let mut format = Format { size, slots: Vec::new(), no_pov: Vec::new() };
        let mut taken = vec![false; objects.len()];
        for w in wanted {
            let bytes = if w.kind & (AXIS | POV) != 0 { 4 } else { 1 };
            if !w.offset.is_multiple_of(bytes) || w.offset.checked_add(bytes).is_none_or(|end| end > size) {
                return None;
            }
            // The first one that will do, even if a later wish needs it.
            match (0..objects.len()).find(|&i| !taken[i] && w.takes(&objects[i])) {
                Some(object) => {
                    taken[object] = true;
                    format.slots.push(Slot { object, offset: w.offset });
                }
                None if w.kind & OPTIONAL == 0 => return None,
                None if w.kind & POV != 0 => format.no_pov.push(w.offset),
                None => {}
            }
        }
        Some(format)
    }

    /// The object at exactly `offset`; of several there, the last.
    pub fn at(&self, offset: u32) -> Option<usize> {
        self.slots.iter().rev().find(|s| s.offset == offset).map(|s| s.object)
    }

    /// Where the program has put an object.
    pub fn offset(&self, object: usize) -> Option<u32> {
        self.slots.iter().find(|s| s.object == object).map(|s| s.offset)
    }

    /// Fills `out` (`size` bytes) with each object's `value` as the
    /// program sees it.
    pub fn write(&self, objects: &[Object], value: impl Fn(usize) -> u32, out: &mut [u8]) {
        out.fill(0);
        for &offset in &self.no_pov {
            out[offset as usize..][..4].fill(0xFF);
        }
        for s in &self.slots {
            let v = value(s.object).to_le_bytes();
            let bytes = if objects[s.object].is_button() { 1 } else { 4 };
            // A wish for "axis or button" may give a button four bytes
            // and an axis's place is always four: both were checked.
            if let Some(place) = out.get_mut(s.offset as usize..s.offset as usize + bytes) {
                place.copy_from_slice(&v[..bytes]);
            }
        }
    }
}

impl Wanted {
    fn takes(&self, o: &Object) -> bool {
        let any = self.kind & INSTANCE == INSTANCE;
        let aspect = self.flags & DOI_ASPECTMASK;
        // Force feedback, vendor-defined and output objects only if asked
        // for as such: the device's must have all these bits.
        let attributes = self.kind & (FFACTUATOR | FFEFFECTTRIGGER | VENDORDEFINED | ALIAS | OUTPUT);
        self.kind & o.kind & 0xFF != 0
            && (any || self.kind & INSTANCE == o.kind & INSTANCE)
            && self.guid.is_none_or(|g| g == o.guid)
            && (aspect == 0 || aspect == DOI_ASPECTPOSITION)
            && attributes & !o.kind == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{keyboard, mouse};

    const ANY: u32 = INSTANCE;

    fn wanted(guid: Option<Guid>, offset: u32, kind: u32) -> Wanted {
        Wanted { guid, offset, kind, flags: 0 }
    }
    fn mouse_format() -> Vec<Wanted> {
        let mut w = vec![wanted(Some(GUID_X), 0, ANY | AXIS), wanted(Some(GUID_Y), 4, ANY | AXIS), wanted(Some(GUID_Z), 8, OPTIONAL | ANY | AXIS)];
        w.extend((0..4).map(|n| wanted(None, 12 + n, ANY | BUTTON | if n < 2 { 0 } else { OPTIONAL })));
        w
    }

    #[test]
    fn a_mouse_state() {
        let objects = mouse::objects();
        let f = Format::new(&objects, DIDF_RELAXIS, 16, &mouse_format()).unwrap();
        assert_eq!(f.slots.iter().map(|s| s.object).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5, 6]);
        let mut out = [0xAA; 16];
        f.write(&objects, |i| [5, -3i32 as u32, 120, 0x80, 0, 0, 0x80][i], &mut out);
        assert_eq!(out[..12], [5, 0, 0, 0, 0xFD, 0xFF, 0xFF, 0xFF, 120, 0, 0, 0]);
        assert_eq!(out[12..], [0x80, 0, 0, 0x80]);
        assert_eq!((f.at(4), f.at(5), f.offset(3)), (Some(1), None, Some(12)));
        // The keyboard has no axes.
        assert_eq!(Format::new(&keyboard::objects(), DIDF_RELAXIS, 16, &mouse_format()), None);
    }

    #[test]
    fn the_first_that_fits_is_taken() {
        let objects = mouse::objects();
        let any_axis = |at| wanted(None, at, ANY | AXIS);
        let x = |at| wanted(Some(GUID_X), at, ANY | AXIS);
        assert!(Format::new(&objects, 0, 8, &[any_axis(0), x(4)]).is_none());
        let f = Format::new(&objects, 0, 8, &[x(0), any_axis(4)]).unwrap();
        assert_eq!((f.at(0), f.at(4)), (Some(0), Some(1)));
    }

    #[test]
    fn places_are_checked_before_objects() {
        let objects = mouse::objects();
        let new = |flags, size, w| Format::new(&objects, flags, size, &[w]);
        assert!(new(0, 4, wanted(None, 4, OPTIONAL | ANY | BUTTON)).is_none());
        assert!(new(0, 8, wanted(None, 6, OPTIONAL | ANY | AXIS)).is_none());
        assert!(new(0, 8, wanted(None, u32::MAX - 3, OPTIONAL | ANY | AXIS)).is_none());
        assert!(new(3, 4, wanted(None, 0, ANY | AXIS)).is_none());
        assert!(new(0, 6, wanted(None, 0, ANY | AXIS)).is_none());
        // Absolute axes are none of a mouse's, whatever the format says.
        assert!(new(DIDF_ABSAXIS, 4, wanted(None, 0, ANY | ABSAXIS)).is_none());
        assert!(new(DIDF_ABSAXIS, 4, wanted(None, 0, ANY | RELAXIS)).is_some());
    }

    #[test]
    fn a_missing_pov_is_centred() {
        let f = Format::new(&mouse::objects(), 0, 8, &[wanted(None, 4, OPTIONAL | ANY | POV)]).unwrap();
        let mut out = [1; 8];
        f.write(&mouse::objects(), |_| 0, &mut out);
        assert_eq!(out, [0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF]);
    }
}
