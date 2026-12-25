//! Security descriptors as text: `O:owner G:group D:list S:list`, a list
//! being flags and entries `(type;flags;rights;object;inherit object;sid)`.
//!
//! Measured on Windows: capital letters may be small except in `O:` and so
//! on; rights are written with names from the lowest bit up, or as one
//! number if a bit has none.

use super::acl::{self, Ace};
use super::descriptor::{DACL_PRESENT, Descriptor, SACL_PRESENT};
use super::sid;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

/// Win32 errors.
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INVALID_ACL: u32 = 1336;
const ERROR_INVALID_SID: u32 = 1337;
const ERROR_INVALID_DATATYPE: u32 = 1804;

/// SECURITY_INFORMATION.
pub const OWNER: u32 = 1;
pub const GROUP: u32 = 2;
pub const DACL: u32 = 4;
pub const SACL: u32 = 8;
pub const LABEL: u32 = 0x10;

const NO_LIST: &str = "NO_ACCESS_CONTROL";

/// The names of SIDs (authority, sub-authorities).
const SIDS: &[(&str, u64, &[u32])] = &[
    ("WD", 1, &[0]),
    ("CO", 3, &[0]),
    ("CG", 3, &[1]),
    ("OW", 3, &[4]),
    ("NU", 5, &[2]),
    ("IU", 5, &[4]),
    ("SU", 5, &[6]),
    ("AN", 5, &[7]),
    ("ED", 5, &[9]),
    ("PS", 5, &[10]),
    ("AU", 5, &[11]),
    ("RC", 5, &[12]),
    ("SY", 5, &[18]),
    ("LS", 5, &[19]),
    ("NS", 5, &[20]),
    ("WR", 5, &[33]),
    ("UD", 5, &[84, 0, 0, 0, 0, 0]),
    ("BA", 5, &[32, 544]),
    ("BU", 5, &[32, 545]),
    ("BG", 5, &[32, 546]),
    ("PU", 5, &[32, 547]),
    ("AO", 5, &[32, 548]),
    ("SO", 5, &[32, 549]),
    ("PO", 5, &[32, 550]),
    ("BO", 5, &[32, 551]),
    ("RE", 5, &[32, 552]),
    ("RU", 5, &[32, 554]),
    ("RD", 5, &[32, 555]),
    ("NO", 5, &[32, 556]),
    ("MU", 5, &[32, 558]),
    ("LU", 5, &[32, 559]),
    ("IS", 5, &[32, 568]),
    ("CY", 5, &[32, 569]),
    ("ER", 5, &[32, 573]),
    ("CD", 5, &[32, 574]),
    ("HA", 5, &[32, 578]),
    ("AA", 5, &[32, 579]),
    ("RM", 5, &[32, 580]),
    ("AC", 15, &[2, 1]),
    ("LW", 16, &[4096]),
    ("ME", 16, &[8192]),
    ("MP", 16, &[8448]),
    ("HI", 16, &[12288]),
    ("SI", 16, &[16384]),
];

/// Accounts of this computer.
const LOCAL: [(&str, u32); 2] = [("LA", 500), ("LG", 501)];

const TYPES: [(&str, u8); 7] = [
    ("A", acl::ALLOWED),
    ("D", acl::DENIED),
    ("AU", acl::AUDIT),
    ("OA", acl::ALLOWED_OBJECT),
    ("OD", acl::DENIED_OBJECT),
    ("OU", acl::AUDIT_OBJECT),
    ("ML", acl::LABEL),
];

const FLAGS: [(&str, u32); 7] = [("OI", 0x01), ("CI", 0x02), ("NP", 0x04), ("IO", 0x08), ("ID", 0x10), ("SA", 0x40), ("FA", 0x80)];

/// Rights with a name for more than one bit; only the whole of them has it.
const RIGHTS: [(&str, u32); 8] = [
    ("FA", 0x1F_01FF),
    ("FR", 0x12_0089),
    ("FW", 0x12_0116),
    ("FX", 0x12_00A0),
    ("KA", 0xF_003F),
    ("KR", 0x2_0019),
    ("KW", 0x2_0006),
    ("KX", 0x2_0019),
];

/// Rights of one bit.
const RIGHT_BITS: [(&str, u32); 17] = [
    ("CC", 0x1),
    ("DC", 0x2),
    ("LC", 0x4),
    ("SW", 0x8),
    ("RP", 0x10),
    ("WP", 0x20),
    ("DT", 0x40),
    ("LO", 0x80),
    ("CR", 0x100),
    ("SD", 0x1_0000),
    ("RC", 0x2_0000),
    ("WD", 0x4_0000),
    ("WO", 0x8_0000),
    ("GA", 0x1000_0000),
    ("GX", 0x2000_0000),
    ("GW", 0x4000_0000),
    ("GR", 0x8000_0000),
];

/// The rights of a label's entry.
const LABEL_BITS: [(&str, u32); 3] = [("NW", 1), ("NR", 2), ("NX", 4)];

/// The flags of a list; the bits are those of the DACL, the SACL's are one
/// further.
const LIST_FLAGS: [(&str, u16); 3] = [("P", 0x1000), ("AR", 0x0100), ("AI", 0x0400)];

fn find<T: Copy>(names: &[(&str, T)], name: &str) -> Option<T> {
    names.iter().find(|n| n.0.eq_ignore_ascii_case(name)).map(|n| n.1)
}

// ----------------------------------------------------------------- SIDs ----

/// The SID of `S-1-...` or a name of two letters. `machine` is this
/// computer's SID.
pub fn parse_sid(text: &str, machine: &[u8]) -> Option<Vec<u8>> {
    if let Some(s) = SIDS.iter().find(|s| s.0.eq_ignore_ascii_case(text)) {
        return Some(sid::new(s.1, s.2));
    }
    match find(&LOCAL, text) {
        Some(rid) => sid::in_domain(machine, rid),
        None => sid::parse(text),
    }
}

/// A SID with its name if it has one.
fn format_sid(s: &[u8], machine: &[u8]) -> String {
    let known = SIDS.iter().find(|k| k.1 == sid::authority(s) && k.2.iter().copied().eq(sid::subs(s))).map(|k| k.0);
    let local = || LOCAL.iter().find(|l| sid::in_domain(machine, l.1).as_deref() == Some(s)).map(|l| l.0);
    known.or_else(local).map_or_else(|| sid::format(s), String::from)
}

// -------------------------------------------------------------- reading ----

/// Splits a run of names from the table into the bits they stand for.
fn names(mut text: &str, tables: &[&[(&str, u32)]]) -> Option<u32> {
    let mut bits = 0;
    while !text.is_empty() {
        let name = text.get(..2)?;
        bits |= tables.iter().find_map(|t| find(t, name))?;
        text = &text[2..];
    }
    Some(bits)
}

fn rights(text: &str, kind: u8) -> Option<u32> {
    if !text.starts_with(|c: char| c.is_ascii_digit()) {
        let tables: &[&[(&str, u32)]] = if kind == acl::LABEL { &[&LABEL_BITS] } else { &[&RIGHTS, &RIGHT_BITS] };
        return names(text, tables);
    }
    let hex = text.strip_prefix("0x").or(text.strip_prefix("0X"));
    let (digits, radix) = hex.map_or(if text.starts_with('0') { (text, 8) } else { (text, 10) }, |h| (h, 16));
    u32::from_str_radix(digits, radix).ok()
}

/// A GUID as its structure has it: the first three groups are numbers.
fn guid(text: &str) -> Option<[u8; 16]> {
    let groups: Vec<&str> = text.split('-').collect();
    if groups.iter().map(|g| g.len()).ne([8, 4, 4, 4, 12]) || !text.is_ascii() {
        return None;
    }
    let digits: String = groups.concat();
    let mut b = [0; 16];
    for (i, byte) in b.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&digits[2 * i..2 * i + 2], 16).ok()?;
    }
    b[..4].reverse();
    b[4..6].reverse();
    b[6..8].reverse();
    Some(b)
}

fn entry(text: &str, machine: &[u8]) -> Result<Vec<u8>, u32> {
    let fields: Vec<&str> = text.split(';').collect();
    let &[kind, flags, mask, object, inherit, account] = fields.as_slice() else { return Err(ERROR_INVALID_ACL) };
    let kind = find(&TYPES, kind.trim_start()).ok_or(ERROR_INVALID_DATATYPE)?;
    let flags = names(flags, &[&FLAGS]).ok_or(ERROR_INVALID_ACL)? as u8;
    let mask = rights(mask, kind).ok_or(ERROR_INVALID_ACL)?;
    let account = parse_sid(account, machine).ok_or(ERROR_INVALID_SID)?;
    let mut ace = acl::ace(kind, flags, mask, &account);
    if matches!(kind, acl::ALLOWED_OBJECT..=acl::AUDIT_OBJECT) {
        let (mut present, mut guids) = (0u32, Vec::new());
        for (bit, text) in [(1, object), (2, inherit)] {
            if !text.is_empty() {
                present |= bit;
                guids.extend(guid(text).ok_or(ERROR_INVALID_ACL)?);
            }
        }
        let more = [&present.to_le_bytes()[..], &guids].concat();
        drop(ace.splice(8..8, more));
        let size = ace.len() as u16;
        ace[2..4].copy_from_slice(&size.to_le_bytes());
    } else if !object.is_empty() || !inherit.is_empty() {
        return Err(ERROR_INVALID_ACL);
    }
    Ok(ace)
}

/// Reads a list from the start of `text`: its control flags, itself, and
/// what follows.
fn list<'a>(mut text: &'a str, machine: &[u8]) -> Result<(u16, Option<Vec<u8>>, &'a str), u32> {
    let mut control = 0;
    while let Some((name, bit)) = LIST_FLAGS.iter().rev().find(|f| text.starts_with(f.0)) {
        control |= bit;
        text = &text[name.len()..];
    }
    if let Some(rest) = text.strip_prefix(NO_LIST) {
        return Ok((control, None, rest));
    }
    let mut entries = Vec::new();
    while let Some(inside) = text.trim_start().strip_prefix('(') {
        let (ace, rest) = inside.split_once(')').ok_or(ERROR_INVALID_ACL)?;
        entries.push(entry(ace, machine)?);
        text = rest;
    }
    Ok((control, Some(acl::build(&entries).ok_or(ERROR_INVALID_ACL)?), text))
}

/// Splits the SID off the start: up to the next `X:`.
fn account<'a>(text: &'a str, machine: &[u8]) -> Result<(Vec<u8>, &'a str), u32> {
    let end = text.find(':').map_or(text.len(), |colon| colon.saturating_sub(1));
    let (name, rest) = text.split_at_checked(end).ok_or(ERROR_INVALID_SID)?;
    Ok((parse_sid(name.trim_end(), machine).ok_or(ERROR_INVALID_SID)?, rest))
}

/// The descriptor of a text, or a Win32 error.
pub fn parse(text: &str, machine: &[u8]) -> Result<Descriptor, u32> {
    let mut d = Descriptor::default();
    let mut text = text.trim();
    while !text.is_empty() {
        let (part, rest) = text.split_at_checked(2).ok_or(ERROR_INVALID_PARAMETER)?;
        text = match part {
            "O:" | "G:" => {
                let (sid, rest) = account(rest, machine)?;
                let field = if part == "O:" { &mut d.owner } else { &mut d.group };
                *field = Some(sid);
                rest
            }
            "D:" => {
                let (control, dacl, rest) = list(rest, machine)?;
                d.control |= control | DACL_PRESENT;
                d.dacl = dacl;
                rest
            }
            "S:" => {
                let (control, sacl, rest) = list(rest, machine)?;
                d.control |= control << 1 | SACL_PRESENT;
                d.sacl = sacl;
                rest
            }
            _ => return Err(ERROR_INVALID_PARAMETER),
        }
        .trim_start();
    }
    Ok(d)
}

// -------------------------------------------------------------- writing ----

fn push_names(text: &mut String, names: &[(&str, u32)], bits: u32) {
    names.iter().filter(|n| bits & n.1 != 0).for_each(|n| text.push_str(n.0));
}

fn push_rights(text: &mut String, ace: Ace) {
    let mask = ace.mask();
    let bits: &[(&str, u32)] = if ace.kind() == acl::LABEL { &LABEL_BITS } else { &RIGHT_BITS };
    let whole = RIGHTS.iter().find(|r| r.1 == mask && ace.kind() != acl::LABEL);
    if let Some(right) = whole {
        text.push_str(right.0);
    } else if bits.iter().fold(mask, |m, b| m & !b.1) == 0 {
        push_names(text, bits, mask);
    } else {
        // Writing to a String cannot fail.
        let _ = write!(text, "{mask:#x}");
    }
}

fn push_guid(text: &mut String, guid: Option<&[u8]>) {
    let Some(g) = guid else { return };
    for (i, at) in [3, 2, 1, 0, 5, 4, 7, 6, 8, 9, 10, 11, 12, 13, 14, 15].into_iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        let _ = write!(text, "{:02x}", g[at]);
    }
}

fn push_list(text: &mut String, control: u16, list: Option<&[u8]>, machine: &[u8], wanted: impl Fn(&Ace) -> bool) -> Option<()> {
    LIST_FLAGS.iter().filter(|f| control & f.1 != 0).for_each(|f| text.push_str(f.0));
    let Some(list) = list else {
        text.push_str(NO_LIST);
        return Some(());
    };
    for ace in acl::aces(list).filter(wanted) {
        text.push('(');
        text.push_str(TYPES.iter().find(|t| t.1 == ace.kind())?.0);
        text.push(';');
        push_names(text, &FLAGS, ace.flags().into());
        text.push(';');
        push_rights(text, ace);
        let (object, inherit) = ace.objects();
        text.push(';');
        push_guid(text, object);
        text.push(';');
        push_guid(text, inherit);
        text.push(';');
        text.push_str(&format_sid(ace.sid()?, machine));
        text.push(')');
    }
    Some(())
}

/// The parts of a descriptor that `what` names; None for an entry of a type
/// that has no name here.
pub fn format(d: &Descriptor, what: u32, machine: &[u8]) -> Option<String> {
    let mut text = String::new();
    for (bit, letter, part) in [(OWNER, "O:", &d.owner), (GROUP, "G:", &d.group)] {
        if let (true, Some(part)) = (what & bit != 0, part) {
            text.push_str(letter);
            text.push_str(&format_sid(part, machine));
        }
    }
    if what & DACL != 0 && d.control & DACL_PRESENT != 0 {
        text.push_str("D:");
        push_list(&mut text, d.control, d.dacl.as_deref(), machine, |_| true)?;
    }
    if what & (SACL | LABEL) != 0 && d.control & SACL_PRESENT != 0 {
        text.push_str("S:");
        let part = |a: &Ace| if a.kind() == acl::LABEL { LABEL } else { SACL };
        push_list(&mut text, d.control >> 1, d.sacl.as_deref(), machine, |a| what & part(a) != 0)?;
    }
    Some(text)
}
