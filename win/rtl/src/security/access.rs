//! What a list grants: the entries are read in order, a refusal counts for
//! the rights no entry before it granted, and what nobody grants is refused.
//!
//! Measured on Windows: the general rights (GENERIC_READ ...) in a list
//! are bits like all others, `AccessCheck` does not translate them. Entries
//! that refuse count whatever their kind, also those for one kind of object
//! and those that would ask the program; of the ones that allow, only the
//! plain ones and those for every kind of object.

use super::acl::{self, ALLOWED, ALLOWED_OBJECT, Ace, INHERIT_ONLY};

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

/// Whether an entry allows something without asking further.
fn allows(ace: Ace) -> bool {
    ace.kind() == ALLOWED || ace.kind() == ALLOWED_OBJECT && ace.objects().0.is_none()
}

/// The rights in `asked` that the list gives to someone with these SIDs. A
/// refusal whose SID cannot be read is for everybody.
fn granted<'a>(aces: impl Iterator<Item = Ace<'a>>, asked: u32, has: impl Fn(&[u8]) -> bool) -> u32 {
    let (mut granted, mut refused) = (0, 0);
    for ace in aces.filter(|a| a.flags() & INHERIT_ONLY == 0) {
        let mask = ace.mask() & asked;
        if ace.denies() && ace.sid().is_none_or(&has) {
            refused |= mask & !granted;
        } else if allows(ace) && ace.sid().is_some_and(&has) {
            granted |= mask & !refused;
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
        Some(dacl) => granted(acl::aces(dacl), range, has) | owners & range,
        None => all | asked,
    };
    let result = if most { given } else { given & asked };
    (result & asked == asked && result != 0).then_some(result)
}

/// `GetEffectiveRightsFromAcl`: every right the list gives. It knows no entries
/// newer than those for objects: None for a list with one. What is for one kind
/// of object it leaves out, refusals too.
pub fn effective(dacl: Option<&[u8]>, has: impl Fn(&[u8]) -> bool) -> Option<u32> {
    let Some(dacl) = dacl else { return Some(EFFECTIVE) };
    let known = |a: Ace| matches!(a.kind(), ALLOWED..=acl::AUDIT | ALLOWED_OBJECT..=acl::AUDIT_OBJECT);
    acl::aces(dacl).all(known).then(|| granted(acl::aces(dacl).filter(|a| a.objects().0.is_none()), EFFECTIVE, has))
}
