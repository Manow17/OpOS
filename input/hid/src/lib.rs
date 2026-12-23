//! `opos-hid`: HID report descriptors, written from the USB Device Class
//! Definition for HID 1.11, section 6.2.2 (nothing taken from another
//! implementation). [`parse`] lists a device's collections and the fields
//! of its reports; [`Field::get`] and [`Field::set`] read and write their
//! values. Used by the kernel's drivers and by hid.dll. No `unsafe`, no
//! floating point.
//!
//! A descriptor is hostile input: nothing recurses, time and memory are
//! bounded by its length and the `MAX_` limits, and what contradicts itself
//! is an [`Error`]. What only leaves something out is accepted:
//!
//! * Collections still open at the end are closed by it: every field is
//!   complete without them. (A driver that got fewer bytes than the device
//!   announced has to notice that itself.)
//! * Reserved items and long items are skipped; designators and strings are
//!   ignored; so is a Usage Minimum without its Maximum, or the reverse.
//! * An item of no values (Report Size or Count 0) makes no field.
//!
//! How the rest is read:
//!
//! * A usage of 1 or 2 bytes is on the page in force at the main item
//!   (6.2.2.8); one of 4 bytes carries its own. A [`Field`] has one page:
//!   an item of variables becomes one field per run of usages on a page. An
//!   array keeps its first usage's page, and usages on other pages become 0
//!   (undefined), so that the others keep their places.
//! * Of a delimited set of usages, the first is taken: the one preferred.
//! * Every field has its report's ID or none has one (6.2.2.7: an ID
//!   anywhere puts one before every report), so a field outside any ID in a
//!   device that uses them is an error: no report could carry it.
//! * A value wider than 32 bits, which 8.4 forbids but padding and vendor
//!   data have, becomes 32-bit pieces and a narrower last one, all under
//!   its item's first usage.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;

pub mod pad;
#[cfg(test)]
mod tests;

/// The longest descriptor (wDescriptorLength is 16 bits).
pub const MAX_DESCRIPTOR: usize = 65_535;
/// The longest report, without its ID's byte.
pub const MAX_REPORT_BITS: u32 = 65_536 * 8;
pub const MAX_COLLECTIONS: usize = 1024;
pub const MAX_FIELDS: usize = 4096;
/// Usages kept in all: room for a whole page in one array, and as many again.
pub const MAX_USAGES: usize = 1 << 17;
/// Push items open at once.
pub const MAX_PUSHED: usize = 64;

/// [`Field::flags`]: padding, or a value that never changes.
pub const CONSTANT: u16 = 1;
/// [`Field::flags`]: each value is one control's; else an array, whose values say which controls are on.
pub const VARIABLE: u16 = 2;

/// Why a descriptor was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// It ends inside an item.
    Truncated,
    /// Longer than any descriptor may be.
    TooLong,
    /// A report beyond [`MAX_REPORT_BITS`], or more than 65,535 values in one item.
    ReportTooLong,
    /// More collections, fields, usages or Push items than the limits.
    TooMany,
    /// End Collection with none open.
    NotOpen,
    /// A field outside every collection.
    NoCollection,
    /// Pop with nothing pushed.
    BadPop,
    /// Report ID 0, or one above 255.
    BadReportId,
    /// A field without a report ID in a device that uses them.
    NoReportId,
    /// Usage Minimum above Usage Maximum, or on another page.
    BadUsageRange,
    /// A delimited set opened twice, closed twice or open at a main item.
    BadDelimiter,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Descriptor {
    /// In the order they open: a parent comes before its children.
    pub collections: Vec<Collection>,
    /// In the descriptor's order; those of one report follow each other without gaps.
    pub fields: Vec<Field>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Collection {
    /// 0 physical, 1 application, 2 logical, 3 report, 4 named array, 5 usage switch, 6 usage modifier.
    pub kind: u8,
    pub page: u16,
    /// 0 if the descriptor gives none.
    pub usage: u16,
    pub parent: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Input,
    Output,
    Feature,
}

/// Values of one size, one after another in a report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub kind: Kind,
    /// Report ID, 0: the device has none.
    pub id: u8,
    /// Of the first value, after the ID's byte.
    pub bit: u32,
    /// Of one value, 1 to 32.
    pub bits: u8,
    pub count: u16,
    /// As the item has them (9 bits): 1 constant, 2 variable, 4 relative, 0x40 null state.
    pub flags: u16,
    pub page: u16,
    /// Variable: value `i` is `usages[min(i, last)]` ([`Field::usage`]).
    /// Array: a value `v` is `usages[v - logical.0]` ([`Field::array_usage`]).
    /// Empty if the item has none, as padding.
    pub usages: Vec<u16>,
    pub collection: u16,
    /// Minimum and maximum. A maximum written as if unsigned (`25 FF` for
    /// 255) is read so when it would be below a minimum of 0 or more; one of
    /// 32 bits wraps, as the values do. A maximum below the minimum any
    /// other way is left as it is.
    pub logical: (i32, i32),
    /// As written; 0 and 0 mean the same as `logical` (6.2.2.7).
    pub physical: (i32, i32),
    pub unit: u32,
    /// Power of ten of the unit, from either form: the 4-bit code (0xF: -1) or a signed number.
    pub exponent: i8,
}

impl Descriptor {
    /// Bytes of a report, with its ID's byte if it has one; 0 if there is no such report.
    pub fn report_bytes(&self, kind: Kind, id: u8) -> usize {
        let ends = self.fields.iter().filter(|f| f.kind == kind && f.id == id).map(|f| u64::from(f.bit) + u64::from(f.bits) * u64::from(f.count));
        ends.max().map_or(0, |bits| bits.div_ceil(8) as usize + usize::from(id != 0))
    }
}

impl Field {
    /// Value `i`, signed if the logical minimum is negative (else a 32-bit
    /// value above `i32::MAX` wraps). `report` starts with its ID's byte if
    /// it has one; None if that is another report's, if `i` is not below
    /// `count` or if the report ends before the value does.
    pub fn get(&self, report: &[u8], i: u16) -> Option<i32> {
        let (first, last, shift) = self.place(report, i)?;
        let raw = report[first..=last].iter().rev().fold(0u64, |v, &b| v << 8 | u64::from(b)) >> shift;
        let unused = 64 - u32::from(self.bits);
        Some(if self.logical.0 < 0 { ((raw << unused) as i64 >> unused) as i32 } else { (raw << unused >> unused) as i32 })
    }

    /// Writes value `i` and no other bit. `report` must already start with
    /// its ID's byte if it has one. False, with nothing written, where
    /// [`Field::get`] would give None or if the value does not fit in `bits`
    /// (one outside `logical` may: that is a null value).
    pub fn set(&self, report: &mut [u8], i: u16, value: i32) -> bool {
        let Some((first, last, shift)) = self.place(report, i) else { return false };
        let mask = u64::MAX >> (64 - u32::from(self.bits));
        let (v, half) = (i64::from(value), 1i64 << (self.bits - 1));
        let fits = if self.logical.0 < 0 { (-half..half).contains(&v) } else { self.bits == 32 || (0..2 * half).contains(&v) };
        if fits {
            let (mask, v) = (mask << shift, (v as u64 & mask) << shift);
            for (k, b) in report[first..=last].iter_mut().enumerate() {
                *b = *b & !((mask >> (8 * k)) as u8) | (v >> (8 * k)) as u8;
            }
        }
        fits
    }

    /// The usage of value `i` of a variable field.
    pub fn usage(&self, i: u16) -> Option<u16> {
        self.usages.get(usize::from(i)).or(self.usages.last()).copied().filter(|_| i < self.count)
    }

    /// The usage an array's value stands for; None for one outside `logical` (no control) or without a usage.
    pub fn array_usage(&self, value: i32) -> Option<u16> {
        let i = i64::from(value) - i64::from(self.logical.0);
        self.usages.get(usize::try_from(i).ok()?).copied().filter(|_| value <= self.logical.1)
    }

    /// The first and last byte of value `i` in `report`, and its lowest bit in the first.
    fn place(&self, report: &[u8], i: u16) -> Option<(usize, usize, u32)> {
        if i >= self.count || !(1..=32).contains(&self.bits) || (self.id != 0 && report.first() != Some(&self.id)) {
            return None;
        }
        let bit = u64::from(self.bit) + u64::from(i) * u64::from(self.bits) + if self.id != 0 { 8 } else { 0 };
        let last = (bit + u64::from(self.bits) - 1) / 8;
        (last < report.len() as u64).then_some(((bit / 8) as usize, last as usize, (bit % 8) as u32))
    }
}

/// The state global items set, and Push and Pop save (6.2.2.7).
#[derive(Clone, Copy, Default)]
struct Globals {
    page: u16,
    logical_min: i32,
    /// Signed, and with zeros above the item's bytes.
    logical_max: (i32, u32),
    physical: (i32, i32),
    unit: u32,
    exponent: i8,
    size: u32,
    count: u32,
    id: u8,
}

/// The state local items set, for the next main item only (6.2.2.8).
#[derive(Default)]
struct Locals {
    usages: Vec<Usages>,
    min: Option<Usages>,
    max: Option<Usages>,
    /// In a delimited set: whether its first usage was seen.
    set: Option<bool>,
}

/// A usage or a range of them, both ends included.
#[derive(Clone, Copy)]
struct Usages {
    /// None: the page in force at the main item.
    page: Option<u16>,
    min: u16,
    max: u16,
}

#[derive(Default)]
struct Parser {
    out: Descriptor,
    globals: Globals,
    pushed: Vec<Globals>,
    locals: Locals,
    /// The innermost open collection.
    open: Option<u16>,
    /// The length so far of each report, in bits: by kind, then ID.
    lengths: Vec<u32>,
    usages: usize,
    /// A Report ID item was seen.
    ids: bool,
}

/// Reads a report descriptor.
pub fn parse(descriptor: &[u8]) -> Result<Descriptor, Error> {
    if descriptor.len() > MAX_DESCRIPTOR {
        return Err(Error::TooLong);
    }
    let mut p = Parser { lengths: vec![0; 3 * 256], ..Parser::default() };
    let mut rest = descriptor;
    while let Some((&prefix, after)) = rest.split_first() {
        if prefix == 0xFE {
            // A long item: its data's size, its tag, its data (6.2.2.3).
            let size = usize::from(*after.first().ok_or(Error::Truncated)?);
            rest = after.get(2 + size..).ok_or(Error::Truncated)?;
            continue;
        }
        let (data, next) = after.split_at_checked([0, 1, 2, 4][usize::from(prefix & 3)]).ok_or(Error::Truncated)?;
        let value = data.iter().rev().fold(0, |v, &b| v << 8 | u32::from(b));
        match prefix >> 2 & 3 {
            0 => p.main(prefix >> 4, value)?,
            1 => p.global(prefix >> 4, value, data.len())?,
            2 => p.local(prefix >> 4, value, data.len())?,
            _ => {}
        }
        rest = next;
    }
    if p.ids && p.out.fields.iter().any(|f| f.id == 0) {
        return Err(Error::NoReportId);
    }
    Ok(p.out)
}

/// An item's data as a signed number of its size.
fn signed(value: u32, size: usize) -> i32 {
    match size {
        1 => i32::from(value as i8),
        2 => i32::from(value as i16),
        _ => value as i32,
    }
}

impl Parser {
    fn main(&mut self, tag: u8, value: u32) -> Result<(), Error> {
        let locals = core::mem::take(&mut self.locals);
        if locals.set.is_some() {
            return Err(Error::BadDelimiter);
        }
        match tag {
            0x8 => self.fields(Kind::Input, value, &locals.usages),
            0x9 => self.fields(Kind::Output, value, &locals.usages),
            0xB => self.fields(Kind::Feature, value, &locals.usages),
            0xA => {
                if self.out.collections.len() == MAX_COLLECTIONS {
                    return Err(Error::TooMany);
                }
                let (page, usage) = locals.usages.first().map_or((None, 0), |u| (u.page, u.min));
                let parent = self.open.replace(self.out.collections.len() as u16);
                self.out.collections.push(Collection { kind: value as u8, page: page.unwrap_or(self.globals.page), usage, parent });
                Ok(())
            }
            0xC => {
                self.open = self.out.collections[usize::from(self.open.ok_or(Error::NotOpen)?)].parent;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn global(&mut self, tag: u8, value: u32, size: usize) -> Result<(), Error> {
        let g = &mut self.globals;
        match tag {
            0x0 => g.page = value as u16,
            0x1 => g.logical_min = signed(value, size),
            0x2 => g.logical_max = (signed(value, size), value),
            0x3 => g.physical.0 = signed(value, size),
            0x4 => g.physical.1 = signed(value, size),
            0x5 => g.exponent = if value < 16 { (value as i8) << 4 >> 4 } else { signed(value, size).clamp(-128, 127) as i8 },
            0x6 => g.unit = value,
            0x7 => g.size = value,
            0x8 => {
                g.id = u8::try_from(value).ok().filter(|&id| id != 0).ok_or(Error::BadReportId)?;
                self.ids = true;
            }
            0x9 => g.count = value,
            0xA if self.pushed.len() == MAX_PUSHED => return Err(Error::TooMany),
            0xA => self.pushed.push(*g),
            0xB => *g = self.pushed.pop().ok_or(Error::BadPop)?,
            _ => {}
        }
        Ok(())
    }

    fn local(&mut self, tag: u8, value: u32, size: usize) -> Result<(), Error> {
        let l = &mut self.locals;
        let usage = Usages { page: (size == 4).then_some((value >> 16) as u16), min: value as u16, max: value as u16 };
        let mut add = None;
        match tag {
            0x0 => add = Some(usage),
            0x1 => l.min = Some(usage),
            0x2 => l.max = Some(usage),
            0xA => match (value, l.set) {
                (1, None) => l.set = Some(false),
                (0, Some(_)) => l.set = None,
                _ => return Err(Error::BadDelimiter),
            },
            _ => {}
        }
        if let (Some(a), Some(b)) = (l.min, l.max) {
            let page = a.page.or(b.page);
            if a.min > b.max || b.page.is_some_and(|p| Some(p) != page) {
                return Err(Error::BadUsageRange);
            }
            (l.min, l.max) = (None, None);
            add = Some(Usages { page, min: a.min, max: b.max });
        }
        if let Some(u) = add && l.set != Some(true) {
            l.usages.push(u);
            l.set = l.set.map(|_| true);
        }
        Ok(())
    }

    /// An Input, Output or Feature item: its fields.
    fn fields(&mut self, kind: Kind, flags: u32, usages: &[Usages]) -> Result<(), Error> {
        let g = self.globals;
        let (size, count) = (g.size, g.count);
        if size == 0 || count == 0 {
            return Ok(());
        }
        let collection = self.open.ok_or(Error::NoCollection)?;
        let length = &mut self.lengths[kind as usize * 256 + usize::from(g.id)];
        let mut bit = *length;
        let total = u64::from(size) * u64::from(count);
        if total > u64::from(MAX_REPORT_BITS - bit) || (size <= 32 && count > 0xFFFF) {
            return Err(Error::ReportTooLong);
        }
        let total = total as u32;
        *length += total;

        // Fields as (bits, values): a value wider than 32 bits is cut up.
        let pieces = if size > 32 { [(32, total / 32), (total % 32, 1)] } else { [(size, count), (0, 0)] };
        let pieces = pieces.into_iter().filter(|p| p.0 != 0);

        // The usages that values can have, no more; each piece keeps them.
        let variable = flags as u16 & VARIABLE != 0;
        let most = if size > 32 { 1 } else if variable { count as usize } else { usize::MAX };
        let kept = usages.iter().map(|u| usize::from(u.max - u.min) + 1).sum::<usize>().min(most);
        self.usages += kept * pieces.clone().count();
        if self.usages > MAX_USAGES {
            return Err(Error::TooMany);
        }
        let mut all = Vec::with_capacity(kept);
        all.extend(usages.iter().flat_map(|u| (u.min..=u.max).map(|x| (u.page.unwrap_or(g.page), x))).take(kept));

        let (min, (max, unsigned)) = (g.logical_min, g.logical_max);
        let logical = (min, if min >= 0 && max < min { unsigned as i32 } else { max });
        for (bits, mut left) in pieces {
            let mut rest = &all[..];
            while left != 0 {
                let page = rest.first().map_or(g.page, |u| u.0);
                let run = if variable { rest.iter().take_while(|u| u.0 == page).count() } else { rest.len() };
                let (these, others) = rest.split_at(run);
                let count = if others.is_empty() { left } else { run as u32 };
                if self.out.fields.len() == MAX_FIELDS {
                    return Err(Error::TooMany);
                }
                self.out.fields.push(Field {
                    kind,
                    id: g.id,
                    bit,
                    bits: bits as u8,
                    count: count as u16,
                    flags: flags as u16 & 0x1FF,
                    page,
                    usages: these.iter().map(|u| if u.0 == page { u.1 } else { 0 }).collect(),
                    collection,
                    logical,
                    physical: g.physical,
                    unit: g.unit,
                    exponent: g.exponent,
                });
                bit += count * bits;
                left -= count;
                rest = others;
            }
        }
        Ok(())
    }
}
