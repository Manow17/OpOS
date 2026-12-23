//! What a report says and how to say it: usages, values and data.
//!
//! All of them check in the same order: the report's type, its length (that
//! of the collection's longest report of the type, no other), whether there
//! are such reports; then the controls asked for. A report whose first byte
//! is 0 fits every report ID, and a function that writes puts the ID of the
//! first control it finds there; a control that is only in reports of other
//! IDs gives INCOMPATIBLE_REPORT_ID, one that is nowhere USAGE_NOT_FOUND.
//!
//! In and out lengths are the callers' own variables, as on Windows: what
//! they hold after an error is part of the answer.

use crate::Status;
use crate::caps::{in_collection, report_type};
use crate::preparsed::{Cap, Preparsed};
use alloc::vec::Vec;
use opos_hid::{Field, Kind};

/// Where to look for a control: ReportType, UsagePage, LinkCollection.
#[derive(Clone, Copy)]
pub struct Place {
    pub kind: u32,
    pub page: u16,
    /// 0 any, 0xFFFF the top-level collection itself.
    pub collection: u16,
}

/// USAGE_AND_PAGE.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct UsageAndPage {
    pub usage: u16,
    pub page: u16,
}

/// HIDP_DATA; a button's On is `value`'s lowest byte.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Data {
    pub index: u16,
    pub reserved: u16,
    pub value: u32,
}

/// HIDP_BUTTON_ARRAY_DATA.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct ButtonData {
    pub index: u16,
    pub on: u8,
    pub padding: u8,
}

// ---------------------------------------------------- bits of a report ----

impl Cap {
    /// The cap as a field of the report without its first byte, always
    /// signed: Windows extends the sign of every value it scales, also of
    /// those whose logical range has none.
    fn field(&self) -> Field {
        Field {
            kind: Kind::Input,
            id: 0,
            bit: self.bit - 8,
            bits: self.bits as u8,
            count: self.values,
            flags: self.flags,
            page: self.page,
            usages: Vec::new(),
            collection: 0,
            logical: (i32::MIN, i32::MAX),
            physical: (0, 0),
            unit: 0,
            exponent: 0,
        }
    }

    /// The lowest bits of `value` as a signed number.
    fn extend(&self, value: u32) -> i32 {
        let unused = 32 - self.bits;
        (value << unused) as i32 >> unused
    }

    /// Value `i`, sign-extended.
    fn signed(&self, report: &[u8], i: u16) -> i32 {
        report.get(1..).and_then(|r| self.field().get(r, i)).unwrap_or(0)
    }

    /// Value `i`'s bits.
    fn raw(&self, report: &[u8], i: u16) -> u32 {
        self.signed(report, i) as u32 & (u32::MAX >> (32 - self.bits))
    }

    /// Sets value `i` to the lowest bits of `value`.
    fn put(&self, report: &mut [u8], i: u16, value: u32) {
        if let Some(r) = report.get_mut(1..) {
            self.field().set(r, i, self.extend(value));
        }
    }

    /// Which of the cap's usages slot `i` of an array holds.
    fn slot(&self, report: &[u8], i: u16) -> Option<u16> {
        let value = if self.logical.0 < 0 { i64::from(self.signed(report, i)) } else { i64::from(self.raw(report, i)) };
        let at = u16::try_from(value - i64::from(self.base)).ok()?;
        // Usage 0 is "no usage": an array's empty slot often names it.
        (at <= self.usages.1 - self.usages.0 && self.usages.0 + at != 0).then_some(at)
    }

    /// The buttons that are on, as offsets into the cap's usages.
    fn pressed(&self, report: &[u8], mut each: impl FnMut(u16)) {
        for i in 0..self.values {
            if self.is_array() {
                self.slot(report, i).into_iter().for_each(&mut each);
            } else if self.raw(report, i) != 0 {
                each(if self.is_range() { i } else { 0 });
            }
        }
    }

    /// Turns the button at offset `at` on: its bit, or an array's first
    /// empty slot.
    fn press(&self, report: &mut [u8], at: u16) -> Result<(), Status> {
        if !self.is_array() {
            self.put(report, at, 1);
            return Ok(());
        }
        let empty = (0..self.values).find(|&i| self.raw(report, i) == 0).ok_or(Status::BUFFER_TOO_SMALL)?;
        self.put(report, empty, self.base.wrapping_add(i32::from(at)) as u32);
        Ok(())
    }

    /// Turns it off again. An array's later slots move up.
    fn release(&self, report: &mut [u8], at: u16) -> Result<(), Status> {
        if !self.is_array() {
            if self.raw(report, at) == 0 {
                return Err(Status::BUTTON_NOT_PRESSED);
            }
            self.put(report, at, 0);
            return Ok(());
        }
        let held = (0..self.values).find(|&i| self.slot(report, i) == Some(at)).ok_or(Status::BUTTON_NOT_PRESSED)?;
        for i in held..self.values - 1 {
            let next = self.raw(report, i + 1);
            self.put(report, i, next);
        }
        self.put(report, self.values - 1, 0);
        Ok(())
    }

    /// The value that means "none", for a field that has a null state: the
    /// most negative one if it is outside the logical range read either
    /// way, else another that is.
    fn null(&self) -> u32 {
        let top = 1u32 << (self.bits - 1);
        let logical = i64::from(self.logical.0)..=i64::from(self.logical.1);
        let outside = |v: u32| !logical.contains(&i64::from(v)) && !logical.contains(&i64::from(self.extend(v)));
        [top, 0, top | (top - 1)].into_iter().find(|&v| outside(v)).unwrap_or(0)
    }
}

/// Whether a report whose ID byte is `id` is, or may become, one of `c`'s.
fn same_report(c: &Cap, id: u8) -> bool {
    id == 0 || id == c.id
}

impl Preparsed<'_> {
    /// The report type's index, if a report of `length` bytes is right.
    fn check(&self, kind: u32, length: usize) -> Result<usize, Status> {
        let t = report_type(kind)?;
        match usize::from(self.report_bytes(t)) {
            n if n != length => Err(Status::INVALID_REPORT_LENGTH),
            0 => Err(Status::REPORT_DOES_NOT_EXIST),
            _ => Ok(t),
        }
    }

    /// The first button (or value) `usage` that a report with this ID byte
    /// has.
    fn find(&self, buttons: bool, t: usize, place: Place, usage: u16, id: u8) -> Result<Cap, Status> {
        let mut missing = Status::USAGE_NOT_FOUND;
        for c in self.caps(t) {
            let named = c.button == buttons && c.page == place.page && (c.usages.0..=c.usages.1).contains(&usage);
            if named && in_collection(&c, place.collection) {
                if same_report(&c, id) {
                    return Ok(c);
                }
                missing = Status::INCOMPATIBLE_REPORT_ID;
            }
        }
        Err(missing)
    }

    // --------------------------------------------------------- buttons ----

    /// Every button that is on, to `each`. `page` 0: of all pages.
    fn buttons(&self, place: Place, report: &[u8], mut each: impl FnMut(UsageAndPage)) -> Result<(), Status> {
        let t = self.check(place.kind, report.len())?;
        let mut result = Err(Status::USAGE_NOT_FOUND);
        for c in self.caps(t).filter(|c| c.button && in_collection(c, place.collection) && (place.page == 0 || place.page == c.page)) {
            if same_report(&c, report[0]) {
                c.pressed(report, |at| each(UsageAndPage { usage: c.usages.0 + at, page: c.page }));
                result = Ok(());
            } else if result.is_err() {
                result = Err(Status::INCOMPATIBLE_REPORT_ID);
            }
        }
        result
    }

    /// HidP_GetUsages, for a page that is not 0 (with page 0, Windows's
    /// answers as HidP_GetUsagesEx does). `list` is cleared first, whatever
    /// happens then; `length` becomes the number of buttons that are on.
    pub fn get_usages(&self, place: Place, list: &mut [u16], length: &mut u32, report: &[u8]) -> Result<(), Status> {
        list.fill(0);
        let mut out = Filling::new(list);
        let result = self.buttons(place, report, |u| out.push(u.usage));
        out.finish(result, length)
    }

    /// HidP_GetUsagesEx. As on Windows, only the first half of `list` is
    /// cleared first.
    pub fn get_usages_ex(&self, place: Place, list: &mut [UsageAndPage], length: &mut u32, report: &[u8]) -> Result<(), Status> {
        let half = list.len() / 2;
        list[..half].fill(UsageAndPage::default());
        if list.len() % 2 == 1 {
            list[half].usage = 0;
        }
        let mut out = Filling::new(list);
        let result = self.buttons(place, report, |u| out.push(u));
        out.finish(result, length)
    }

    /// HidP_MaxUsageListLength; 0 for a wrong type.
    pub fn max_usages(&self, kind: u32, page: u16) -> u32 {
        let Ok(t) = report_type(kind) else { return 0 };
        self.caps(t).filter(|c| c.button && (page == 0 || page == c.page)).map(|c| u32::from(c.values)).sum()
    }

    /// HidP_SetUsages (`on`) and HidP_UnsetUsages. A usage 0 is passed over.
    /// After an error `length` is the number of usages dealt with before it.
    pub fn change_usages(&self, on: bool, place: Place, list: &[u16], length: &mut u32, report: &mut [u8]) -> Result<(), Status> {
        let t = self.check(place.kind, report.len())?;
        for (i, &usage) in list.iter().enumerate().filter(|(_, u)| **u != 0) {
            let done = self.find(true, t, place, usage, report[0]).and_then(|c| {
                report[0] = c.id;
                let at = usage - c.usages.0;
                if on { c.press(report, at) } else { c.release(report, at) }
            });
            if let Err(status) = done {
                *length = i as u32;
                return Err(status);
            }
        }
        Ok(())
    }

    /// The buttons that share one usage: HidP_GetButtonArray's and
    /// HidP_SetButtonArray's cap.
    fn button_array(&self, place: Place, usage: u16, report: &[u8]) -> Result<Cap, Status> {
        let t = self.check(place.kind, report.len())?;
        if self.find(true, t, place, usage, 0)?.count <= 1 {
            return Err(Status::NOT_BUTTON_ARRAY);
        }
        // Windows takes the buttons as single bits side by side, whatever
        // the size of the item's values.
        self.find(true, t, place, usage, report[0]).map(|c| Cap { bits: 1, values: c.count, ..c })
    }

    /// HidP_GetButtonArray. `list` is cleared first; `length` changes
    /// only if the array is found.
    pub fn get_button_array(&self, place: Place, usage: u16, list: &mut [ButtonData], length: &mut u16, report: &[u8]) -> Result<(), Status> {
        list.fill(ButtonData::default());
        let c = self.button_array(place, usage, report)?;
        let mut out = Filling::new(list);
        for index in (0..c.values).filter(|&i| c.raw(report, i) != 0) {
            out.push(ButtonData { index, on: 1, padding: 0 });
        }
        let mut found = 0;
        let result = out.finish(Ok(()), &mut found);
        *length = found as u16;
        result
    }

    /// HidP_SetButtonArray, which leaves the report ID alone. (Windows also
    /// takes the index one past the end and sets the bit after the array;
    /// hidpi.h says it is out of range, and here it is.)
    pub fn set_button_array(&self, place: Place, usage: u16, list: &[ButtonData], report: &mut [u8]) -> Result<(), Status> {
        let c = self.button_array(place, usage, report)?;
        for b in list {
            if b.index >= c.values {
                return Err(Status::DATA_INDEX_OUT_OF_RANGE);
            }
            c.put(report, b.index, u32::from(b.on != 0));
        }
        Ok(())
    }

    // ---------------------------------------------------------- values ----

    /// The value `usage` in this report.
    fn value(&self, place: Place, usage: u16, report: &[u8]) -> Result<Cap, Status> {
        let t = self.check(place.kind, report.len())?;
        self.find(false, t, place, usage, report[0])
    }

    /// HidP_GetUsageValue: its bits, without a sign.
    pub fn get_value(&self, place: Place, usage: u16, report: &[u8]) -> Result<u32, Status> {
        let c = self.value(place, usage, report)?;
        Ok(c.raw(report, usage - c.usages.0))
    }

    /// HidP_SetUsageValue: `value`'s lowest bits, in its range or not.
    pub fn set_value(&self, place: Place, usage: u16, value: u32, report: &mut [u8]) -> Result<(), Status> {
        let c = self.value(place, usage, report)?;
        report[0] = c.id;
        c.put(report, usage - c.usages.0, value);
        Ok(())
    }

    /// HidP_GetScaledUsageValue: the value in physical units, or as it is if
    /// the field has none. The sign is always extended, so the upper half of
    /// a field from 0 to 255 is out of range, as on Windows. `out` becomes 0
    /// for a value out of range.
    pub fn get_scaled(&self, place: Place, usage: u16, out: &mut i32, report: &[u8]) -> Result<(), Status> {
        let c = self.value(place, usage, report)?;
        *out = 0;
        let (from, to) = scales(&c)?;
        match scale(c.signed(report, usage - c.usages.0), from, to) {
            Some(v) => {
                *out = v;
                Ok(())
            }
            None if c.has_null() => Err(Status::NULL),
            None => Err(Status::VALUE_OUT_OF_RANGE),
        }
    }

    /// HidP_SetScaledUsageValue. A value out of range becomes the field's
    /// null value if it has one.
    pub fn set_scaled(&self, place: Place, usage: u16, value: i32, report: &mut [u8]) -> Result<(), Status> {
        let c = self.value(place, usage, report)?;
        report[0] = c.id;
        let (logical, physical) = scales(&c)?;
        let at = usage - c.usages.0;
        match scale(value, physical, logical) {
            Some(v) => {
                c.put(report, at, v as u32);
                Ok(())
            }
            None if c.has_null() => {
                c.put(report, at, c.null());
                Err(Status::NULL)
            }
            None => Err(Status::VALUE_OUT_OF_RANGE),
        }
    }

    /// The values that share one usage, and how many bytes they are.
    fn value_array(&self, place: Place, usage: u16, report: &[u8]) -> Result<(Cap, usize), Status> {
        let t = self.check(place.kind, report.len())?;
        if self.find(false, t, place, usage, 0)?.count <= 1 {
            return Err(Status::NOT_VALUE_ARRAY);
        }
        let c = self.find(false, t, place, usage, report[0])?;
        if c.bits % 8 != 0 {
            return Err(Status::NOT_IMPLEMENTED);
        }
        Ok((c, usize::from(c.bits / 8) * usize::from(c.count)))
    }

    /// HidP_GetUsageValueArray: the values' bytes; what `out` has beyond
    /// them stays as it is.
    pub fn get_value_array(&self, place: Place, usage: u16, out: &mut [u8], report: &[u8]) -> Result<(), Status> {
        let (c, bytes) = self.value_array(place, usage, report)?;
        let out = out.get_mut(..bytes).ok_or(Status::BUFFER_TOO_SMALL)?;
        let size = usize::from(c.bits / 8);
        for (i, to) in (0..c.count).zip(out.chunks_exact_mut(size)) {
            to.copy_from_slice(&c.raw(report, i).to_le_bytes()[..size]);
        }
        Ok(())
    }

    /// HidP_SetUsageValueArray.
    pub fn set_value_array(&self, place: Place, usage: u16, values: &[u8], report: &mut [u8]) -> Result<(), Status> {
        let (c, bytes) = self.value_array(place, usage, report)?;
        report[0] = c.id;
        let values = values.get(..bytes).ok_or(Status::BUFFER_TOO_SMALL)?;
        let size = usize::from(c.bits / 8);
        for (i, from) in (0..c.count).zip(values.chunks_exact(size)) {
            let mut value = [0; 4];
            value[..size].copy_from_slice(from);
            c.put(report, i, u32::from_le_bytes(value));
        }
        Ok(())
    }

    // ------------------------------------------------------------ data ----

    /// HidP_GetData: the buttons that are on and all values of the report,
    /// but nothing whose usage covers several values. `length` becomes
    /// the number there are; a report ID the device does not have gives none.
    /// Of a button only the lowest byte of `value` is written.
    pub fn get_data(&self, kind: u32, list: &mut [Data], length: &mut u32, report: &[u8]) -> Result<(), Status> {
        let t = self.check(kind, report.len())?;
        let mut found = 0;
        let mut put = |index: u16, value: u32, mask: u32| {
            if let Some(d) = list.get_mut(found) {
                d.index = index;
                d.value = d.value & !mask | value;
            }
            found += 1;
        };
        for c in self.caps(t).filter(|c| c.count == 1 && same_report(c, report[0])) {
            if c.button {
                c.pressed(report, |at| put(c.indices.0 + at, 1, 0xFF));
            } else {
                (0..c.values).for_each(|i| put(c.indices.0 + i, c.raw(report, i), u32::MAX));
            }
        }
        *length = found as u32;
        if found > list.len() { Err(Status::BUFFER_TOO_SMALL) } else { Ok(()) }
    }

    /// HidP_SetData. After an error `length` is the index of the entry
    /// that caused it. (No entries at all give REPORT_DOES_NOT_EXIST.)
    pub fn set_data(&self, kind: u32, list: &[Data], length: &mut u32, report: &mut [u8]) -> Result<(), Status> {
        let t = self.check(kind, report.len())?;
        for (i, d) in list.iter().enumerate() {
            if let Err(status) = self.set_datum(t, d, report) {
                *length = i as u32;
                return Err(status);
            }
        }
        if list.is_empty() { Err(Status::REPORT_DOES_NOT_EXIST) } else { Ok(()) }
    }

    fn set_datum(&self, t: usize, d: &Data, report: &mut [u8]) -> Result<(), Status> {
        let c = self.caps(t).find(|c| (c.indices.0..=c.indices.1).contains(&d.index)).ok_or(Status::DATA_INDEX_NOT_FOUND)?;
        if c.count > 1 {
            return Err(Status::IS_VALUE_ARRAY);
        }
        if !same_report(&c, report[0]) {
            return Err(Status::INCOMPATIBLE_REPORT_ID);
        }
        report[0] = c.id;
        let at = d.index - c.indices.0;
        if !c.button {
            c.put(report, at, d.value);
            Ok(())
        } else if d.value & 0xFF != 0 {
            c.press(report, at)
        } else {
            c.release(report, at)
        }
    }

    /// HidP_MaxDataListLength; 0 for a wrong type.
    pub fn max_data(&self, kind: u32) -> u32 {
        let Ok(t) = report_type(kind) else { return 0 };
        self.caps(t).map(|c| if c.button || c.count == 1 { u32::from(c.values) } else { 1 }).sum()
    }

    /// HidP_InitializeReportForID: everything off, 0 or null. The report is
    /// cleared and gets the ID even if the device has no such report.
    pub fn initialize(&self, kind: u32, id: u8, report: &mut [u8]) -> Result<(), Status> {
        let t = self.check(kind, report.len())?;
        report.fill(0);
        report[0] = id;
        let mut result = Err(Status::REPORT_DOES_NOT_EXIST);
        for c in self.caps(t).filter(|c| c.id == id) {
            result = Ok(());
            if !c.button && c.has_null() {
                (0..c.values).for_each(|i| c.put(report, i, c.null()));
            }
        }
        result
    }
}

/// A field's logical range and its physical one, which is the logical one
/// again if the descriptor gives none (0 to 0).
fn scales(c: &Cap) -> Result<((i32, i32), (i32, i32)), Status> {
    if c.physical == (0, 0) {
        Ok((c.logical, c.logical))
    } else if c.logical.0 >= c.logical.1 || c.physical.0 >= c.physical.1 {
        Err(Status::BAD_LOG_PHY_VALUES)
    } else {
        Ok((c.logical, c.physical))
    }
}

/// `value` of the range `from` as one of the range `to`, rounded towards
/// `to`'s lower end; None if it is outside.
fn scale(value: i32, from: (i32, i32), to: (i32, i32)) -> Option<i32> {
    if !(from.0..=from.1).contains(&value) {
        return None;
    }
    if from == to {
        return Some(value);
    }
    // Lengths of 32 bits each, so that no product needs more than 64.
    let length = |(a, b): (i32, i32)| u64::from(b.abs_diff(a));
    let along = length((from.0, value)) * length(to) / length(from);
    i32::try_from(i64::from(to.0) + along as i64).ok()
}

/// HidP_UsageListDifference: `gone` gets what is in `before` and not in
/// `now`, `new` the other way round, each filled up with zeros. A list ends
/// at its first 0. All four are equally long.
pub fn usage_list_difference(before: &[u16], now: &[u16], gone: &mut [u16], new: &mut [u16]) {
    fn until_zero(list: &[u16]) -> &[u16] {
        &list[..list.iter().position(|&u| u == 0).unwrap_or(list.len())]
    }
    let (before, now) = (until_zero(before), until_zero(now));
    let without = |a: &[u16], b: &[u16], out: &mut [u16]| {
        out.fill(0);
        for (to, u) in out.iter_mut().zip(a.iter().filter(|u| !b.contains(u))) {
            *to = *u;
        }
    };
    without(before, now, gone);
    without(now, before, new);
}

/// A caller's list being filled: what does not fit is only counted.
struct Filling<'a, T> {
    list: &'a mut [T],
    found: usize,
}

impl<'a, T> Filling<'a, T> {
    fn new(list: &'a mut [T]) -> Self {
        Filling { list, found: 0 }
    }

    fn push(&mut self, item: T) {
        if let Some(to) = self.list.get_mut(self.found) {
            *to = item;
        }
        self.found += 1;
    }

    /// `result`, unless something did not fit. `length` tells how many there
    /// were, but stays as it is if the report itself was refused.
    fn finish(self, result: Result<(), Status>, length: &mut u32) -> Result<(), Status> {
        if matches!(result, Ok(()) | Err(Status::USAGE_NOT_FOUND | Status::INCOMPATIBLE_REPORT_ID)) {
            *length = self.found as u32;
        }
        if result.is_ok() && self.found > self.list.len() { Err(Status::BUFFER_TOO_SMALL) } else { result }
    }
}
