//! Security identifiers: revision 1, the number of sub-authorities, a 48-bit
//! authority (high byte first), the sub-authorities.
//!
//! Text is `S-1-authority-sub-...`. Measured on Windows: numbers may be
//! hexadecimal (`0x`), sub-authorities that are too large become the largest,
//! an authority of more than 32 bits is written in hexadecimal.

use super::u32_at;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

/// SID_MAX_SUB_AUTHORITIES
pub const MAX_SUBS: usize = 15;

/// SECURITY_NT_AUTHORITY
const NT: u64 = 5;

/// The bytes of a SID with `subs` sub-authorities.
pub const fn length(subs: usize) -> usize {
    8 + 4 * subs
}

pub fn new(authority: u64, subs: &[u32]) -> Vec<u8> {
    let mut sid = Vec::from([1, subs.len() as u8]);
    sid.extend_from_slice(&authority.to_be_bytes()[2..]);
    sid.extend(subs.iter().flat_map(|s| s.to_le_bytes()));
    sid
}

/// The SID at the start of `bytes`, if there is one.
pub fn view(bytes: &[u8]) -> Option<&[u8]> {
    let (&revision, &subs) = (bytes.first()?, bytes.get(1)?);
    if revision != 1 || usize::from(subs) > MAX_SUBS {
        return None;
    }
    bytes.get(..length(subs.into()))
}

pub fn authority(sid: &[u8]) -> u64 {
    sid[2..8].iter().fold(0, |v, &b| v << 8 | u64::from(b))
}

/// The sub-authorities.
pub fn subs(sid: &[u8]) -> impl DoubleEndedIterator<Item = u32> + ExactSizeIterator + '_ {
    sid[8..].chunks_exact(4).map(|c| u32_at(c, 0))
}

// ----------------------------------------------------------------- text ----

pub fn format(sid: &[u8]) -> String {
    let mut text = String::from("S-1-");
    let authority = authority(sid);
    // Writing to a String cannot fail.
    let _ = if authority > u32::MAX.into() { write!(text, "{authority:#x}") } else { write!(text, "{authority}") };
    for sub in subs(sid) {
        let _ = write!(text, "-{sub}");
    }
    text
}

/// A number, decimal or `0x`; too large a one becomes the largest.
fn number(text: &str) -> Option<u64> {
    let (digits, radix) = match text.strip_prefix("0x").or(text.strip_prefix("0X")) {
        Some(hex) => (hex, 16),
        None => (text, 10),
    };
    if digits.is_empty() {
        return None;
    }
    digits.chars().try_fold(0u64, |v, c| Some(v.saturating_mul(radix.into()).saturating_add(c.to_digit(radix)?.into())))
}

/// The SID of an `S-1-...` text.
pub fn parse(text: &str) -> Option<Vec<u8>> {
    let mut parts = text.split('-');
    let is_sid = parts.next()?.eq_ignore_ascii_case("S") && parts.next()? == "1";
    let authority = number(parts.next()?)?;
    let subs: Vec<u32> = parts.map(|p| number(p).map(|v| v.min(u32::MAX.into()) as u32)).collect::<Option<_>>()?;
    (is_sid && authority < 1 << 48 && (1..=MAX_SUBS).contains(&subs.len())).then(|| new(authority, &subs))
}

// ----------------------------------------------------------- well known ----

/// WELL_KNOWN_SID_TYPE: the SIDs that are the same everywhere.
const WELL_KNOWN: &[(u32, u64, &[u32])] = &[
    (0, 0, &[0]),
    (1, 1, &[0]),
    (2, 2, &[0]),
    (3, 3, &[0]),
    (4, 3, &[1]),
    (5, 3, &[2]),
    (6, 3, &[3]),
    (7, NT, &[]),
    (8, NT, &[1]),
    (9, NT, &[2]),
    (10, NT, &[3]),
    (11, NT, &[4]),
    (12, NT, &[6]),
    (13, NT, &[7]),
    (14, NT, &[8]),
    (15, NT, &[9]),
    (16, NT, &[10]),
    (17, NT, &[11]),
    (18, NT, &[12]),
    (19, NT, &[13]),
    (20, NT, &[14]),
    (22, NT, &[18]),
    (23, NT, &[19]),
    (24, NT, &[20]),
    (25, NT, &[32]),
    (26, NT, &[32, 544]),
    (27, NT, &[32, 545]),
    (28, NT, &[32, 546]),
    (29, NT, &[32, 547]),
    (30, NT, &[32, 548]),
    (31, NT, &[32, 549]),
    (32, NT, &[32, 550]),
    (33, NT, &[32, 551]),
    (34, NT, &[32, 552]),
    (35, NT, &[32, 554]),
    (36, NT, &[32, 555]),
    (37, NT, &[32, 556]),
    (51, NT, &[64, 10]),
    (52, NT, &[64, 21]),
    (53, NT, &[64, 14]),
    (54, NT, &[15]),
    (55, NT, &[1000]),
    (56, NT, &[32, 557]),
    (57, NT, &[32, 558]),
    (58, NT, &[32, 559]),
    (59, NT, &[32, 560]),
    (60, NT, &[32, 561]),
    (61, NT, &[32, 562]),
    (62, NT, &[32, 568]),
    (63, NT, &[17]),
    (64, NT, &[32, 569]),
    (65, 16, &[0]),
    (66, 16, &[4096]),
    (67, 16, &[8192]),
    (68, 16, &[12288]),
    (69, 16, &[16384]),
    (70, NT, &[33]),
    (71, 3, &[4]),
    (74, NT, &[22]),
    (76, NT, &[32, 573]),
    (78, NT, &[32, 574]),
    (79, 16, &[8448]),
    (81, 2, &[1]),
    (82, NT, &[65, 1]),
    (84, 15, &[2, 1]),
    (85, 15, &[3, 1]),
    (86, 15, &[3, 2]),
    (87, 15, &[3, 3]),
    (88, 15, &[3, 4]),
    (89, 15, &[3, 5]),
    (90, 15, &[3, 6]),
    (91, 15, &[3, 7]),
    (92, 15, &[3, 9]),
    (93, 15, &[3, 8]),
    (94, 15, &[3, 10]),
    (95, NT, &[32, 575]),
    (96, NT, &[32, 576]),
    (97, NT, &[32, 577]),
    (98, NT, &[84, 0, 0, 0, 0, 0]),
    (99, NT, &[32, 578]),
    (101, NT, &[32, 579]),
    (102, NT, &[32, 580]),
    (103, 18, &[1]),
    (104, 18, &[2]),
    (105, NT, &[113]),
    (106, NT, &[114]),
    (108, 15, &[3, 11]),
    (109, 15, &[3, 12]),
    (111, NT, &[32, 581]),
    (112, NT, &[32, 582]),
    (115, 18, &[4]),
    (116, 18, &[5]),
    (117, 18, &[6]),
    (118, 18, &[3]),
    (119, NT, &[32, 583]),
];

/// The accounts of a domain (types 38 to 50): its SID with one of these.
const OF_A_DOMAIN: [u32; 13] = [500, 501, 502, 512, 513, 514, 515, 516, 517, 518, 519, 520, 553];

/// The SID of a WELL_KNOWN_SID_TYPE; the accounts of a domain need its SID.
pub fn well_known(kind: u32, domain: Option<&[u8]>) -> Option<Vec<u8>> {
    if let Some(&rid) = kind.checked_sub(38).and_then(|i| OF_A_DOMAIN.get(i as usize)) {
        return in_domain(domain?, rid);
    }
    let &(_, authority, subs) = WELL_KNOWN.iter().find(|w| w.0 == kind)?;
    Some(new(authority, subs))
}

/// An account of a domain.
pub fn in_domain(domain: &[u8], rid: u32) -> Option<Vec<u8>> {
    let subs: Vec<u32> = subs(domain).chain([rid]).collect();
    (subs.len() <= MAX_SUBS).then(|| new(authority(domain), &subs))
}
