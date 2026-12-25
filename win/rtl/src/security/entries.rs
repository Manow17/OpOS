//! `SetEntriesInAcl`: a list with changes for users and groups.
//!
//! Measured on Windows: a refusal goes in front, a permission after the
//! last refusal, inherited entries stay as they are at the end. Granting
//! (or denying) more adds to an entry for the same user with the same
//! inheritance, and what is granted leaves the user's refusals. Setting
//! takes the user's own entries out first, revoking only those that grant.

use super::acl::{self, ALLOWED, AUDIT, Ace, DENIED, INHERITANCE, INHERITED};
use alloc::vec::Vec;

/// ACCESS_MODE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Grant,
    Set,
    Deny,
    Revoke,
}

/// A change: EXPLICIT_ACCESS with a SID as its trustee.
pub struct Change {
    pub mode: Mode,
    pub mask: u32,
    pub inheritance: u8,
    pub sid: Vec<u8>,
}

/// Whether an entry is the list's own, of a type, and for a user.
fn is_own(entry: &[u8], kind: u8, sid: &[u8]) -> bool {
    let ace = Ace(entry);
    ace.flags() & INHERITED == 0 && ace.kind() == kind && ace.sid() == Some(sid)
}

fn set_mask(entry: &mut [u8], mask: u32) {
    entry[4..8].copy_from_slice(&mask.to_le_bytes());
}

/// Adds a mask to the user's entry of a type, or a new entry: a refusal in
/// front of all, a permission after the last refusal.
fn add(own: &mut Vec<Vec<u8>>, kind: u8, change: &Change) {
    let flags = change.inheritance & INHERITANCE;
    let is_same = |e: &[u8], kind| is_own(e, kind, &change.sid) && Ace(e).flags() & INHERITANCE == flags;
    if kind == ALLOWED {
        // What is granted now is no longer refused.
        for entry in own.iter_mut().filter(|e| is_same(e, DENIED)) {
            let rest = Ace(entry).mask() & !change.mask;
            set_mask(entry, rest);
        }
        own.retain(|e| !is_same(e, DENIED) || Ace(e).mask() != 0);
    }
    if let Some(entry) = own.iter_mut().find(|e| is_same(e, kind)) {
        let mask = Ace(entry).mask() | change.mask;
        set_mask(entry, mask);
        return;
    }
    let refusals = own.iter().rposition(|e| Ace(e).kind() == DENIED).map_or(0, |last| last + 1);
    own.insert(if kind == DENIED { 0 } else { refusals }, acl::ace(kind, flags, change.mask, &change.sid));
}

/// The entries of `old` with the changes; None if they are too many.
pub fn change(old: Option<&[u8]>, changes: &[Change]) -> Option<Vec<u8>> {
    let entries = old.map_or_else(Vec::new, |a| acl::aces(a).map(|e| e.0.to_vec()).collect());
    let (inherited, mut own): (Vec<Vec<u8>>, Vec<Vec<u8>>) = entries.into_iter().partition(|e| Ace(e).flags() & INHERITED != 0);
    for c in changes {
        match c.mode {
            Mode::Grant => add(&mut own, ALLOWED, c),
            Mode::Deny => add(&mut own, DENIED, c),
            Mode::Set => {
                own.retain(|e| !is_own(e, ALLOWED, &c.sid) && !is_own(e, DENIED, &c.sid));
                add(&mut own, ALLOWED, c);
            }
            Mode::Revoke => own.retain(|e| !is_own(e, ALLOWED, &c.sid) && !is_own(e, AUDIT, &c.sid)),
        }
    }
    own.extend(inherited);
    acl::build(&own)
}
