//! What a collection has: HidP_GetCaps, HidP_GetLinkCollectionNodes,
//! HidP_GetSpecificButtonCaps and HidP_GetSpecificValueCaps.
//!
//! The structures are written as their bytes, at hidpi.h's offsets. Windows
//! leaves the reserved members of the caller's structures as they were, and
//! so does this.

use crate::Status;
use crate::preparsed::{Cap, Preparsed};

/// Any link collection (HIDP_LINK_COLLECTION_UNSPECIFIED).
const ANY: u16 = 0;
/// The top-level collection itself (HIDP_LINK_COLLECTION_ROOT).
const ROOT: u16 = u16::MAX;

/// HIDP_CAPS.
pub type Caps = [u8; 64];
/// HIDP_LINK_COLLECTION_NODE.
pub type LinkNode = [u8; 24];
/// HIDP_BUTTON_CAPS or HIDP_VALUE_CAPS.
pub type FieldCaps = [u8; 72];

/// Which caps are meant; 0 in a member: all.
#[derive(Clone, Copy)]
pub struct Filter {
    pub page: u16,
    pub collection: u16,
    pub usage: u16,
}

impl Filter {
    fn takes(&self, c: &Cap) -> bool {
        (self.page == 0 || self.page == c.page) && in_collection(c, self.collection) && (self.usage == 0 || (c.usages.0..=c.usages.1).contains(&self.usage))
    }
}

/// Whether a cap belongs to a caller's LinkCollection.
pub(crate) fn in_collection(c: &Cap, collection: u16) -> bool {
    match collection {
        ANY => true,
        ROOT => c.collection == 0,
        n => c.collection == n,
    }
}

/// The index of a caller's ReportType: 0 input, 1 output, 2 feature.
pub(crate) fn report_type(kind: u32) -> Result<usize, Status> {
    if kind < 3 { Ok(kind as usize) } else { Err(Status::INVALID_REPORT_TYPE) }
}

impl Preparsed<'_> {
    /// HidP_GetCaps.
    pub fn get_caps(&self, out: &mut Caps) {
        out.fill(0);
        put(out, 0, &[self.usage(), self.page(), self.report_bytes(0), self.report_bytes(1), self.report_bytes(2)]);
        put(out, 44, &[self.node_count()]);
        for t in 0..3 {
            put(out, 46 + 6 * t, &[self.count(t, 0), self.count(t, 1), self.count(t, 2)]);
        }
    }

    /// HidP_GetLinkCollectionNodes: as many as `out` holds; `length`
    /// becomes the number there are.
    pub fn link_nodes(&self, out: &mut [LinkNode], length: &mut u32) -> Result<(), Status> {
        for (n, b) in self.nodes().zip(out.iter_mut()) {
            put(b, 0, &[n.usage, n.page, n.parent, n.children, n.next, n.first]);
            b[12] = n.kind;
            b[13] &= !1; // IsAlias
        }
        *length = u32::from(self.node_count());
        if out.len() < usize::from(self.node_count()) { Err(Status::BUFFER_TOO_SMALL) } else { Ok(()) }
    }

    /// HidP_GetSpecificButtonCaps (`buttons`) or HidP_GetSpecificValueCaps:
    /// as many as `out` holds; `length` becomes the number that match.
    pub fn field_caps(&self, buttons: bool, kind: u32, filter: Filter, out: &mut [FieldCaps], length: &mut u16) -> Result<(), Status> {
        let t = report_type(kind)?;
        let mut found = 0;
        for c in self.caps(t).filter(|c| c.button == buttons && filter.takes(c)) {
            if let Some(b) = out.get_mut(found) {
                self.write_cap(&c, b);
            }
            found += 1;
        }
        *length = found as u16;
        match found {
            0 => Err(Status::USAGE_NOT_FOUND),
            n if n > out.len() => Err(Status::BUFFER_TOO_SMALL),
            _ => Ok(()),
        }
    }

    fn write_cap(&self, c: &Cap, b: &mut FieldCaps) {
        let link = self.node(c.collection);
        put(b, 0, &[c.page, u16::from(c.id), c.flags, c.collection, link.usage, link.page]);
        // IsRange, IsStringRange, IsDesignatorRange, IsAbsolute.
        b[12..16].copy_from_slice(&[u8::from(c.is_range()), 0, 0, u8::from(c.flags & 4 == 0)]);
        if c.button {
            put(b, 16, &[c.count, 0]);
        } else {
            b[16] = u8::from(c.has_null());
            put(b, 18, &[c.bits, c.count]);
            // The exponent is the four bits the descriptor has.
            let numbers = [c.exponent & 0xF, c.unit as i32, c.logical.0, c.logical.1, c.physical.0, c.physical.1];
            for (at, v) in (32..56).step_by(4).zip(numbers) {
                b[at..at + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        // Usages, no strings, no designators, data indices; what is no range
        // has the same number twice.
        put(b, 56, &[c.usages.0, c.usages.1, 0, 0, 0, 0, c.indices.0, c.indices.1]);
    }

    /// HidP_GetExtendedAttributes: the control `index` has none, so the
    /// whole buffer is zero.
    pub fn extended_attributes(&self, kind: u32, index: u16, out: &mut [u8]) -> Result<(), Status> {
        let t = report_type(kind)?;
        if index >= self.count(t, 2) {
            return Err(Status::DATA_INDEX_NOT_FOUND);
        }
        out.fill(0);
        // NumGlobalUnknowns, Reserved and the pointer.
        if out.len() < 12 { Err(Status::BUFFER_TOO_SMALL) } else { Ok(()) }
    }
}

/// Writes 16-bit numbers from offset `at` on.
fn put(b: &mut [u8], at: usize, values: &[u16]) {
    for (to, v) in b[at..].chunks_exact_mut(2).zip(values) {
        to.copy_from_slice(&v.to_le_bytes());
    }
}
