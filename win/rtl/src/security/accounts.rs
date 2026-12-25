//! The accounts of an OpOS computer: the user, the groups the user is in,
//! and the names Windows gives to well-known SIDs.

use super::sid;
use alloc::vec;
use alloc::vec::Vec;

/// SID_NAME_USE.
pub const USER: u32 = 1;
pub const GROUP: u32 = 2;
pub const DOMAIN: u32 = 3;
pub const ALIAS: u32 = 4;
pub const WELL_KNOWN: u32 = 5;
pub const LABEL: u32 = 10;

/// The user's number in the computer's SID: that of the first account made.
const USER_RID: u32 = 1001;
/// "None", the group of all local users.
const NONE_RID: u32 = 513;
/// The user's logon, as the last part of its SID.
pub const LOGON: u32 = 0x2_0000;

/// Attributes of a group: always there, on by default, on.
const ENABLED: u32 = 0x07;
/// And: new objects may belong to it.
const OWNER: u32 = 0x08;
/// Of the logon's SID, and of the integrity level.
const LOGON_ID: u32 = 0xC000_0000;
const INTEGRITY: u32 = 0x60;

/// The computer's SID. Every OpOS has the same: nothing is shared between
/// computers for which it would matter.
pub fn machine() -> Vec<u8> {
    sid::new(5, &[21, 0x4F70_4F53, 2026, 1])
}

fn local(rid: u32) -> Vec<u8> {
    sid::new(5, &[21, 0x4F70_4F53, 2026, 1, rid])
}

pub fn user() -> Vec<u8> {
    local(USER_RID)
}

/// The user's primary group.
pub fn primary_group() -> Vec<u8> {
    local(NONE_RID)
}

pub fn administrators() -> Vec<u8> {
    sid::new(5, &[32, 544])
}

/// The SID of the user's logon.
pub fn logon() -> Vec<u8> {
    sid::new(5, &[5, 0, LOGON])
}

/// The integrity level of a program run as administrator: high.
pub fn integrity() -> Vec<u8> {
    sid::new(16, &[0x3000])
}

/// The user's groups with their attributes, as Windows gives them to an
/// administrator without User Account Control.
pub fn groups() -> Vec<(Vec<u8>, u32)> {
    let known = |authority, subs: &[u32]| (sid::new(authority, subs), ENABLED);
    vec![
        (primary_group(), ENABLED),
        known(1, &[0]),
        known(5, &[114]),
        (administrators(), ENABLED | OWNER),
        known(5, &[32, 545]),
        known(5, &[4]),
        known(2, &[1]),
        known(5, &[11]),
        known(5, &[15]),
        known(5, &[113]),
        (logon(), LOGON_ID | ENABLED),
        known(2, &[0]),
        known(5, &[64, 10]),
        (integrity(), INTEGRITY),
    ]
}

/// Whether the user is, or is in, this one.
pub fn is_member(sid: &[u8]) -> bool {
    sid == user() || groups().iter().any(|(group, attributes)| group == sid && attributes & ENABLED == ENABLED)
}

// ---------------------------------------------------------------- names ----

const NT_AUTHORITY: &str = "NT AUTHORITY";
const BUILTIN: &str = "BUILTIN";
const MANDATORY: &str = "Mandatory Label";

/// Authority, sub-authorities, domain, name, SID_NAME_USE.
type Known = (u64, &'static [u32], &'static str, &'static str, u32);

const NAMES: &[Known] = &[
    (0, &[0], "", "NULL SID", WELL_KNOWN),
    (1, &[0], "", "Everyone", WELL_KNOWN),
    (2, &[0], "", "LOCAL", WELL_KNOWN),
    (2, &[1], "", "CONSOLE LOGON", WELL_KNOWN),
    (3, &[0], "", "CREATOR OWNER", WELL_KNOWN),
    (3, &[1], "", "CREATOR GROUP", WELL_KNOWN),
    (3, &[4], "", "OWNER RIGHTS", WELL_KNOWN),
    (5, &[2], NT_AUTHORITY, "NETWORK", WELL_KNOWN),
    (5, &[3], NT_AUTHORITY, "BATCH", WELL_KNOWN),
    (5, &[4], NT_AUTHORITY, "INTERACTIVE", WELL_KNOWN),
    (5, &[6], NT_AUTHORITY, "SERVICE", WELL_KNOWN),
    (5, &[7], NT_AUTHORITY, "ANONYMOUS LOGON", WELL_KNOWN),
    (5, &[9], NT_AUTHORITY, "ENTERPRISE DOMAIN CONTROLLERS", WELL_KNOWN),
    (5, &[10], NT_AUTHORITY, "SELF", WELL_KNOWN),
    (5, &[11], NT_AUTHORITY, "Authenticated Users", WELL_KNOWN),
    (5, &[12], NT_AUTHORITY, "RESTRICTED", WELL_KNOWN),
    (5, &[13], NT_AUTHORITY, "TERMINAL SERVER USER", WELL_KNOWN),
    (5, &[14], NT_AUTHORITY, "REMOTE INTERACTIVE LOGON", WELL_KNOWN),
    (5, &[15], NT_AUTHORITY, "This Organization", WELL_KNOWN),
    (5, &[17], NT_AUTHORITY, "IUSR", WELL_KNOWN),
    (5, &[18], NT_AUTHORITY, "SYSTEM", WELL_KNOWN),
    (5, &[19], NT_AUTHORITY, "LOCAL SERVICE", WELL_KNOWN),
    (5, &[20], NT_AUTHORITY, "NETWORK SERVICE", WELL_KNOWN),
    (5, &[33], NT_AUTHORITY, "WRITE RESTRICTED", WELL_KNOWN),
    (5, &[64, 10], NT_AUTHORITY, "NTLM Authentication", WELL_KNOWN),
    (5, &[113], NT_AUTHORITY, "Local account", WELL_KNOWN),
    (5, &[114], NT_AUTHORITY, "Local account and member of Administrators group", WELL_KNOWN),
    (5, &[80, 0], "NT SERVICE", "ALL SERVICES", WELL_KNOWN),
    (5, &[32], BUILTIN, BUILTIN, DOMAIN),
    (5, &[32, 544], BUILTIN, "Administrators", ALIAS),
    (5, &[32, 545], BUILTIN, "Users", ALIAS),
    (5, &[32, 546], BUILTIN, "Guests", ALIAS),
    (5, &[32, 547], BUILTIN, "Power Users", ALIAS),
    (5, &[32, 551], BUILTIN, "Backup Operators", ALIAS),
    (5, &[32, 552], BUILTIN, "Replicator", ALIAS),
    (5, &[32, 555], BUILTIN, "Remote Desktop Users", ALIAS),
    (5, &[32, 556], BUILTIN, "Network Configuration Operators", ALIAS),
    (5, &[32, 558], BUILTIN, "Performance Monitor Users", ALIAS),
    (5, &[32, 559], BUILTIN, "Performance Log Users", ALIAS),
    (5, &[32, 562], BUILTIN, "Distributed COM Users", ALIAS),
    (5, &[32, 568], BUILTIN, "IIS_IUSRS", ALIAS),
    (5, &[32, 569], BUILTIN, "Cryptographic Operators", ALIAS),
    (5, &[32, 573], BUILTIN, "Event Log Readers", ALIAS),
    (5, &[32, 578], BUILTIN, "Hyper-V Administrators", ALIAS),
    (5, &[32, 579], BUILTIN, "Access Control Assistance Operators", ALIAS),
    (5, &[32, 580], BUILTIN, "Remote Management Users", ALIAS),
    (15, &[2, 1], "APPLICATION PACKAGE AUTHORITY", "ALL APPLICATION PACKAGES", WELL_KNOWN),
    (16, &[0], MANDATORY, "Untrusted Mandatory Level", LABEL),
    (16, &[0x1000], MANDATORY, "Low Mandatory Level", LABEL),
    (16, &[0x2000], MANDATORY, "Medium Mandatory Level", LABEL),
    (16, &[0x2100], MANDATORY, "Medium Plus Mandatory Level", LABEL),
    (16, &[0x3000], MANDATORY, "High Mandatory Level", LABEL),
    (16, &[0x4000], MANDATORY, "System Mandatory Level", LABEL),
];

/// An account; the names may be those of the computer and of its user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Account<'a> {
    pub domain: &'a str,
    pub name: &'a str,
    /// SID_NAME_USE.
    pub usage: u32,
}

/// The accounts of the computer itself.
fn own<'a>(computer: &'a str, user_name: &'a str) -> [(Vec<u8>, Account<'a>); 3] {
    let account = |name, usage| Account { domain: computer, name, usage };
    [(user(), account(user_name, USER)), (primary_group(), account("None", GROUP)), (machine(), account(computer, DOMAIN))]
}

/// Who has this SID.
pub fn by_sid<'a>(wanted: &[u8], computer: &'a str, user_name: &'a str) -> Option<Account<'a>> {
    let known = NAMES.iter().find(|k| k.0 == sid::authority(wanted) && k.1.iter().copied().eq(sid::subs(wanted)));
    let known = known.map(|k| Account { domain: k.2, name: k.3, usage: k.4 });
    known.or_else(|| own(computer, user_name).into_iter().find(|o| o.0 == wanted).map(|o| o.1))
}

/// The account of a name, which may be `domain\name`, in capitals or not.
/// No name at all means BUILTIN, as on Windows.
pub fn by_name<'a>(name: &str, computer: &'a str, user_name: &'a str) -> Option<(Vec<u8>, Account<'a>)> {
    let (domain, name) = name.split_once('\\').map_or((None, name), |(d, n)| (Some(d), n));
    let name = if name.is_empty() && domain.is_none() { BUILTIN } else { name };
    let fits = |a: &Account| a.name.eq_ignore_ascii_case(name) && domain.is_none_or(|d| d.eq_ignore_ascii_case(a.domain) || d == "." && a.domain == computer);
    let own = own(computer, user_name).into_iter().find(|o| fits(&o.1));
    own.or_else(|| {
        let mut known = NAMES.iter().map(|k| (k, Account { domain: k.2, name: k.3, usage: k.4 }));
        known.find(|k| fits(&k.1)).map(|(k, account)| (sid::new(k.0, k.1), account))
    })
}
