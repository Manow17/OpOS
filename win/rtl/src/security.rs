//! Windows's security structures as bytes: SIDs, ACLs, security descriptors
//! and their text form (SDDL), and what an ACL grants.
//!
//! | Module | What |
//! |---|---|
//! | [`sid`] | security identifiers |
//! | [`acl`] | access control lists and their entries |
//! | [`entries`] | changes to a list (`SetEntriesInAcl`) |
//! | [`descriptor`] | security descriptors |
//! | [`sddl`] | descriptors as text |
//! | [`access`] | what a list grants |
//! | [`accounts`] | the user, the groups, the names of SIDs |
//! | [`privilege`] | the privileges |
//! | [`raw`] | all of it in the programs' memory |

pub mod access;
pub mod accounts;
pub mod acl;
pub mod descriptor;
pub mod entries;
pub mod privilege;
pub mod raw;
pub mod sddl;
pub mod sid;

#[cfg(test)]
mod tests;

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
