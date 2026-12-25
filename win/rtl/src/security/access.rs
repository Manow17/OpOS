//! What a list grants: the entries are read in order, a refusal counts for
//! the rights no entry before it granted, and what nobody grants is refused.
//!
//! Measured on Windows: the general rights (GENERIC_READ ...) in a list
//! are bits like all others, `AccessCheck` does not translate them.

use super::acl::{self, ALLOWED, DENIED, INHERIT_ONLY};

pub const READ_CONTROL: u32 = 0x0002_0000;
pub const WRITE_DAC: u32 = 0x0004_0000;
pub const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
pub const GENERIC_ALL: u32 = 0x1000_0000;
/// GENERIC_READ, _WRITE, _EXECUTE and _ALL.
pub const GENERIC: [u32; 4] = [0x8000_0000, 0x4000_0000, 0x2000_0000, GENERIC_ALL];
/// The rights `GetEffectiveRightsFromAcl` knows of.
const EFFECTIVE: u32 = 0x03FF_FFFF;

/// What the general rights read, write, execute and all stand for
/// (GENERIC_MAPPING).
pub type Mapping = [u32; 4];

/// A mask with the general rights replaced (`MapGenericMask`).
pub fn map(mask: u32, mapping: &Mapping) -> u32 {
    GENERIC.iter().zip(mapping).fold(mask, |m, (g, to)| if m & g != 0 { m & !g | to } else { m })
}

/// The rights in `asked` that the list gives to someone with these SIDs.
fn granted(dacl: &[u8], asked: u32, has: impl Fn(&[u8]) -> bool) -> u32 {
    let (mut granted, mut refused) = (0, 0);
    for ace in acl::aces(dacl).filter(|a| a.flags() & INHERIT_ONLY == 0) {
        let mask = ace.mask() & asked;
        match ace.kind() {
            ALLOWED if ace.sid().is_some_and(&has) => granted |= mask & !refused,
            DENIED if ace.sid().is_some_and(&has) => refused |= mask & !granted,
            _ => {}
        }
    }
    granted
}

/// `AccessCheck`: the rights granted, or None if one asked for is not. An
/// owner may always read and change the permissions; `all` is everything
/// there is for the kind of object, which is what no list at all grants.
pub fn check(dacl: Option<&[u8]>, owner: bool, asked: u32, all: u32, has: impl Fn(&[u8]) -> bool) -> Option<u32> {
    let owners = if owner { READ_CONTROL | WRITE_DAC } else { 0 };
    let most = asked & MAXIMUM_ALLOWED != 0;
    let asked = asked & !MAXIMUM_ALLOWED;
    let range = if most { !MAXIMUM_ALLOWED } else { asked };
    let given = match dacl {
        Some(dacl) => granted(dacl, range, has) | owners & range,
        None => all | asked,
    };
    let result = if most { given } else { given & asked };
    (result & asked == asked && result != 0).then_some(result)
}

/// `GetEffectiveRightsFromAcl`: every right the list gives.
pub fn effective(dacl: Option<&[u8]>, has: impl Fn(&[u8]) -> bool) -> u32 {
    dacl.map_or(EFFECTIVE, |d| granted(d, EFFECTIVE, has))
}
