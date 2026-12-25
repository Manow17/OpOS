//! Security descriptors: owner, group, and the lists of who may what (DACL)
//! and what is recorded (SACL).

use super::access::GENERIC_ALL;
use super::{acl, sid, u16_at, u32_at};
use alloc::vec::Vec;

/// SECURITY_DESCRIPTOR_CONTROL.
pub const OWNER_DEFAULTED: u16 = 0x0001;
pub const GROUP_DEFAULTED: u16 = 0x0002;
pub const DACL_PRESENT: u16 = 0x0004;
pub const DACL_DEFAULTED: u16 = 0x0008;
pub const SACL_PRESENT: u16 = 0x0010;
pub const SACL_DEFAULTED: u16 = 0x0020;
pub const SELF_RELATIVE: u16 = 0x8000;

/// The bytes of a self-relative descriptor's header: revision, 0, control,
/// and the offsets of owner, group, SACL and DACL (0: none).
pub const HEADER: usize = 20;

/// A descriptor. A list that is present and None is a null one: it lets
/// everyone do everything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Descriptor {
    pub control: u16,
    pub owner: Option<Vec<u8>>,
    pub group: Option<Vec<u8>>,
    pub sacl: Option<Vec<u8>>,
    pub dacl: Option<Vec<u8>>,
}

impl Descriptor {
    /// The bytes with everything in one block, in the order of Windows.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = Vec::from([1, 0]);
        b.extend_from_slice(&(self.control | SELF_RELATIVE).to_le_bytes());
        b.resize(HEADER, 0);
        for (field, part) in [(12, &self.sacl), (16, &self.dacl), (4, &self.owner), (8, &self.group)] {
            if let Some(part) = part {
                let at = b.len() as u32;
                b[field..field + 4].copy_from_slice(&at.to_le_bytes());
                b.extend_from_slice(part);
                b.resize(b.len().next_multiple_of(4), 0);
            }
        }
        b
    }

    /// The descriptor of such bytes.
    pub fn from_bytes(b: &[u8]) -> Option<Descriptor> {
        let header = b.get(..HEADER)?;
        let control = u16_at(header, 2);
        if header[0] != 1 || control & SELF_RELATIVE == 0 {
            return None;
        }
        let part = |field: usize, view: fn(&[u8]) -> Option<&[u8]>| match u32_at(header, field) as usize {
            0 => Some(None),
            at => view(b.get(at..)?).map(|p| Some(p.to_vec())),
        };
        Some(Descriptor { control, owner: part(4, sid::view)?, group: part(8, sid::view)?, sacl: part(12, acl::view)?, dacl: part(16, acl::view)? })
    }

    /// Whether everyone may do everything, which is `all`: no list, or one
    /// that grants all to the world and refuses nothing.
    pub fn is_open(&self, all: u32) -> bool {
        let Some(dacl) = self.dacl.as_deref() else { return true };
        let world = sid::new(1, &[0]);
        let grants = |a: acl::Ace| a.kind() == acl::ALLOWED && a.flags() & acl::INHERIT_ONLY == 0 && a.sid() == Some(&world) && (a.mask() & all == all || a.mask() & GENERIC_ALL != 0);
        acl::aces(dacl).any(grants) && !acl::aces(dacl).any(|a| a.kind() == acl::DENIED)
    }
}
