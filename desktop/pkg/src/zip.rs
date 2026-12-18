//! ZIP archives as PKWARE's APPNOTE.TXT (version 6.3.10) describes them,
//! the parts packages use: stored (method 0) and deflated (method 8)
//! entries, one disk, no encryption, no ZIP64.
//!
//! [`read`] takes the archive as hostile input, even though the store
//! only opens archives whose signature it has checked:
//!
//! * the end of central directory record is found from the end (its
//!   comment must reach the archive's end exactly), and the central
//!   directory must end where it starts; a ZIP64 locator, several disks,
//!   counts that disagree are refused;
//! * each central directory record's local header must agree with it
//!   (name, method), and the entries' bytes must lie in order before the
//!   central directory, none overlapping another (an archive whose entries
//!   share bytes is how small files unpack into huge ones);
//! * encrypted entries, methods other than 0 and 8, sizes of 0xFFFFFFFF
//!   (ZIP64's), stored entries whose two sizes differ, and names that are
//!   not UTF-8 (flag 11) or ASCII are refused;
//! * names must be safe to make into paths under the app's folder (see
//!   [`check_name`]; a `\` is taken as the `/` APPNOTE requires, since
//!   Windows PowerShell 5.1's `Compress-Archive` writes it); two names
//!   that differ only in case are refused;
//! * the [`Limits`] bound the entries, each one's size and their total
//!   before anything is unpacked.
//!
//! [`Archive::extract`] inflates an entry into exactly its stated size,
//! requires the stream to use exactly its stated compressed bytes, and
//! checks its CRC-32.
//!
//! [`write`] makes archives (the harness's test repository, `oppkg
//! pack`): deflated with [`crate::deflate`] when that is smaller, stored
//! otherwise, names in UTF-8, a fixed time stamp so the same files give
//! the same bytes.

use crate::deflate;
use alloc::string::String;
use alloc::vec::Vec;
use opos_inflate::{crc, inflate};

/// Why an archive was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ZipError {
    /// The archive breaks the format's rules; the text says which.
    Corrupt(&'static str),
    /// Something the format allows but packages may not use.
    Unsupported(&'static str),
    /// An entry's name cannot be a file's path; the name and why.
    BadName(String, &'static str),
    /// Two entries with the same name (case ignored).
    Duplicate(String),
    /// Beyond the [`Limits`].
    TooLarge,
    /// An entry's data do not match its CRC-32.
    Checksum(String),
}

impl core::fmt::Display for ZipError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ZipError::Corrupt(why) => write!(f, "damaged archive: {why}"),
            ZipError::Unsupported(what) => write!(f, "the archive uses {what}, which packages may not"),
            ZipError::BadName(n, why) => write!(f, "the archive holds {n:?}, which {why}"),
            ZipError::Duplicate(n) => write!(f, "the archive holds {n:?} twice"),
            ZipError::TooLarge => f.write_str("the archive is too large"),
            ZipError::Checksum(n) => write!(f, "{n:?} in the archive is damaged (CRC-32)"),
        }
    }
}

/// What an archive may hold.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub entries: usize,
    /// Bytes of one entry, unpacked.
    pub entry_size: u64,
    /// Bytes of all entries, unpacked.
    pub total_size: u64,
}

impl Limits {
    /// 4,096 entries, 128 MiB each, 256 MiB in all.
    pub const DEFAULT: Limits = Limits { entries: 4096, entry_size: 128 << 20, total_size: 256 << 20 };
}

/// An entry of the central directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The name, `/` between folders; a folder's ends with `/`.
    pub name: String,
    pub dir: bool,
    pub method: u16,
    pub crc: u32,
    pub compressed: u64,
    pub size: u64,
    /// Where the entry's data start.
    data: usize,
}

/// An archive read and checked, its entries in the central directory's
/// order.
pub struct Archive<'a> {
    bytes: &'a [u8],
    pub entries: Vec<Entry>,
}

const LOCAL: u32 = 0x0403_4B50;
const CENTRAL: u32 = 0x0201_4B50;
const END: u32 = 0x0605_4B50;
const ZIP64_LOCATOR: u32 = 0x0706_4B50;

fn u16_at(d: &[u8], at: usize) -> Result<u16, ZipError> {
    d.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or(ZipError::Corrupt("cut short"))
}

fn u32_at(d: &[u8], at: usize) -> Result<u32, ZipError> {
    d.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or(ZipError::Corrupt("cut short"))
}

/// Windows's reserved device names, which no path component may be (with
/// or without an extension). COM and LPT with a superscript 1, 2 or 3 are
/// devices too.
const RESERVED: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "com\u{b9}", "com\u{b2}", "com\u{b3}", "lpt1",
    "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9", "lpt\u{b9}", "lpt\u{b2}", "lpt\u{b3}", "conin$", "conout$",
];

/// The longest path a package may hold, in characters (the app's folder
/// under `C:\Program Files` comes in front of it, within MAX_PATH).
pub const MAX_PATH_IN_PACKAGE: usize = 160;

/// Whether `c` is a character Windows file names may hold.
fn name_char(c: char) -> bool {
    !(c < ' ' || c == '\u{7F}' || "<>:\"|?*\\/".contains(c))
}

/// Checks that `component` can be one file or folder name on Windows.
pub fn check_component(component: &str) -> Result<(), &'static str> {
    if component.is_empty() {
        return Err("has an empty name in it");
    }
    if component == "." || component == ".." {
        return Err("climbs out of its folder");
    }
    if component.chars().count() > 255 {
        return Err("has a name longer than 255 characters");
    }
    if !component.chars().all(name_char) {
        return Err("has characters file names may not hold");
    }
    if component.ends_with('.') || component.ends_with(' ') {
        return Err("has a name ending in a dot or a space");
    }
    let stem = component.split('.').next().unwrap_or("").trim_end().to_ascii_lowercase();
    if RESERVED.contains(&stem.as_str()) {
        return Err("names a device");
    }
    Ok(())
}

/// Checks an entry's name: relative, `/` between components, each a
/// valid Windows name, no `.` or `..`, at most [`MAX_PATH_IN_PACKAGE`]
/// characters. A trailing `/` marks a folder.
pub fn check_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        return Err("is empty");
    }
    if name.starts_with('/') {
        return Err("is an absolute path");
    }
    if name.contains('\\') {
        return Err("uses backslashes");
    }
    if name.chars().count() > MAX_PATH_IN_PACKAGE {
        return Err("is too long a path");
    }
    let body = name.strip_suffix('/').unwrap_or(name);
    for c in body.split('/') {
        check_component(c)?;
    }
    Ok(())
}

/// The name as compared for duplicates: lower case, no trailing `/`.
fn folded(name: &str) -> String {
    name.trim_end_matches('/').chars().flat_map(char::to_lowercase).collect()
}

/// Reads and checks the archive in `bytes`.
pub fn read<'a>(bytes: &'a [u8], limits: &Limits) -> Result<Archive<'a>, ZipError> {
    let n = bytes.len();
    if n < 22 {
        return Err(ZipError::Corrupt("too short for a ZIP archive"));
    }
    // The end record: from the end back, the first whose comment reaches
    // the end exactly.
    let lowest = n.saturating_sub(22 + 0xFFFF);
    let mut eocd = None;
    let mut at = n - 22;
    loop {
        if u32_at(bytes, at)? == END && at + 22 + usize::from(u16_at(bytes, at + 20)?) == n {
            eocd = Some(at);
            break;
        }
        if at == lowest {
            break;
        }
        at -= 1;
    }
    let e = eocd.ok_or(ZipError::Corrupt("no end of central directory record"))?;
    if e >= 20 && u32_at(bytes, e - 20)? == ZIP64_LOCATOR {
        return Err(ZipError::Unsupported("ZIP64"));
    }
    let (disk, cd_disk) = (u16_at(bytes, e + 4)?, u16_at(bytes, e + 6)?);
    let (here, total) = (u16_at(bytes, e + 8)?, u16_at(bytes, e + 10)?);
    let (cd_size, cd_offset) = (u32_at(bytes, e + 12)?, u32_at(bytes, e + 16)?);
    if disk != 0 || cd_disk != 0 || here != total {
        return Err(ZipError::Unsupported("several disks"));
    }
    if total == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
        return Err(ZipError::Unsupported("ZIP64"));
    }
    let (cd_size, cd_offset) = (cd_size as usize, cd_offset as usize);
    if cd_offset.checked_add(cd_size) != Some(e) {
        return Err(ZipError::Corrupt("the central directory is not where the end record says"));
    }
    if usize::from(total) > limits.entries {
        return Err(ZipError::TooLarge);
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut sum = 0u64;
    let mut p = cd_offset;
    for _ in 0..total {
        if u32_at(bytes, p)? != CENTRAL {
            return Err(ZipError::Corrupt("bad central directory record"));
        }
        let flags = u16_at(bytes, p + 8)?;
        let method = u16_at(bytes, p + 10)?;
        let crc = u32_at(bytes, p + 16)?;
        let (csize, usize_) = (u32_at(bytes, p + 20)?, u32_at(bytes, p + 24)?);
        let (nlen, xlen, clen) = (usize::from(u16_at(bytes, p + 28)?), usize::from(u16_at(bytes, p + 30)?), usize::from(u16_at(bytes, p + 32)?));
        let start_disk = u16_at(bytes, p + 34)?;
        let local = u32_at(bytes, p + 42)?;
        let raw = bytes.get(p + 46..p + 46 + nlen).ok_or(ZipError::Corrupt("cut short"))?;
        let next = p + 46 + nlen + xlen + clen;
        if next > e {
            return Err(ZipError::Corrupt("a central directory record runs past its end"));
        }
        if flags & 0x41 != 0 {
            return Err(ZipError::Unsupported("encryption"));
        }
        if start_disk != 0 {
            return Err(ZipError::Unsupported("several disks"));
        }
        if csize == 0xFFFF_FFFF || usize_ == 0xFFFF_FFFF || local == 0xFFFF_FFFF {
            return Err(ZipError::Unsupported("ZIP64"));
        }
        let name = if flags & 0x800 != 0 || raw.is_ascii() {
            // Backslashes are taken as the separators APPNOTE says must be
            // `/`: Windows PowerShell 5.1's Compress-Archive writes them.
            core::str::from_utf8(raw).map_err(|_| ZipError::Corrupt("a name that is not UTF-8"))?.replace('\\', "/")
        } else {
            return Err(ZipError::Unsupported("names in code page 437"));
        };
        check_name(&name).map_err(|why| ZipError::BadName(name.clone(), why))?;
        let dir = name.ends_with('/');
        match method {
            0 if csize != usize_ => return Err(ZipError::Corrupt("a stored entry's two sizes differ")),
            0 | 8 => {}
            _ => return Err(ZipError::Unsupported("a compression method other than stored and deflated")),
        }
        if dir && usize_ != 0 {
            return Err(ZipError::Corrupt("a folder with data"));
        }
        if u64::from(usize_) > limits.entry_size {
            return Err(ZipError::TooLarge);
        }
        sum += u64::from(usize_);
        if sum > limits.total_size {
            return Err(ZipError::TooLarge);
        }
        let f = folded(&name);
        if names.contains(&f) {
            return Err(ZipError::Duplicate(name));
        }
        // The local header.
        let l = local as usize;
        if u32_at(bytes, l)? != LOCAL {
            return Err(ZipError::Corrupt("bad local header"));
        }
        let (lflags, lmethod) = (u16_at(bytes, l + 6)?, u16_at(bytes, l + 8)?);
        let (lnlen, lxlen) = (usize::from(u16_at(bytes, l + 26)?), usize::from(u16_at(bytes, l + 28)?));
        if lmethod != method || lflags & 0x41 != 0 || bytes.get(l + 30..l + 30 + lnlen) != Some(raw) {
            return Err(ZipError::Corrupt("a local header disagrees with the central directory"));
        }
        if lflags & 0x08 == 0 && (u32_at(bytes, l + 14)? != crc || u32_at(bytes, l + 18)? != csize || u32_at(bytes, l + 22)? != usize_) {
            return Err(ZipError::Corrupt("a local header disagrees with the central directory"));
        }
        let data = l + 30 + lnlen + lxlen;
        let end = data.checked_add(csize as usize).ok_or(ZipError::Corrupt("cut short"))?;
        if end > cd_offset {
            return Err(ZipError::Corrupt("an entry runs into the central directory"));
        }
        ranges.push((l, end));
        names.push(f);
        entries.push(Entry { name, dir, method, crc, compressed: u64::from(csize), size: u64::from(usize_), data });
        p = next;
    }
    if p != e {
        return Err(ZipError::Corrupt("the central directory's size is wrong"));
    }
    // No two entries share bytes.
    ranges.sort_unstable();
    for w in ranges.windows(2) {
        if w[1].0 < w[0].1 {
            return Err(ZipError::Corrupt("entries overlap"));
        }
    }
    // Every folder named by a file's path is the folder's own entry or
    // made for it; a file may not also be a folder.
    for (i, e) in entries.iter().enumerate() {
        if e.dir {
            continue;
        }
        let f = &names[i];
        if names.iter().any(|o| o.len() > f.len() && o.starts_with(f.as_str()) && o.as_bytes()[f.len()] == b'/') {
            return Err(ZipError::BadName(e.name.clone(), "is a file and a folder at once"));
        }
    }
    Ok(Archive { bytes, entries })
}

impl Archive<'_> {
    /// Entry `i`'s data, unpacked and checked.
    pub fn extract(&self, i: usize) -> Result<Vec<u8>, ZipError> {
        let e = &self.entries[i];
        let src = &self.bytes[e.data..e.data + e.compressed as usize];
        let mut out = Vec::new();
        out.try_reserve_exact(e.size as usize).map_err(|_| ZipError::TooLarge)?;
        match e.method {
            0 => out.extend_from_slice(src),
            _ => {
                out.resize(e.size as usize, 0);
                match inflate::inflate(src, &mut out) {
                    Ok((used, n)) if used == src.len() && n == out.len() => {}
                    Ok(_) => return Err(ZipError::Corrupt("an entry's sizes do not match its data")),
                    Err(_) => return Err(ZipError::Corrupt("an entry's deflated data are damaged")),
                }
            }
        }
        if crc::crc32(&out) != e.crc {
            return Err(ZipError::Checksum(e.name.clone()));
        }
        Ok(out)
    }

    /// The index of the entry named `name` (case ignored).
    pub fn find(&self, name: &str) -> Option<usize> {
        let f = folded(name);
        self.entries.iter().position(|e| folded(&e.name) == f)
    }
}

/// The DOS time and date every written entry gets: 2026-01-01 00:00.
const DOS_TIME: u16 = 0;
const DOS_DATE: u16 = ((2026 - 1980) << 9) | (1 << 5) | 1;

/// An archive of `files` (name, data; a name ending in `/` is a folder),
/// in that order.
pub fn write(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let packed = if name.ends_with('/') || data.is_empty() { None } else { Some(deflate::compress(data)).filter(|c| c.len() < data.len()) };
        let (method, body): (u16, &[u8]) = match &packed {
            Some(c) => (8, c),
            None => (0, data),
        };
        let crc = crc::crc32(data);
        let flags: u16 = if name.is_ascii() { 0 } else { 0x800 };
        let offset = out.len() as u32;
        let common = |v: &mut Vec<u8>| {
            v.extend_from_slice(&20u16.to_le_bytes()); // version needed: 2.0
            v.extend_from_slice(&flags.to_le_bytes());
            v.extend_from_slice(&method.to_le_bytes());
            v.extend_from_slice(&DOS_TIME.to_le_bytes());
            v.extend_from_slice(&DOS_DATE.to_le_bytes());
            v.extend_from_slice(&crc.to_le_bytes());
            v.extend_from_slice(&(body.len() as u32).to_le_bytes());
            v.extend_from_slice(&(data.len() as u32).to_le_bytes());
            v.extend_from_slice(&(name.len() as u16).to_le_bytes());
            v.extend_from_slice(&0u16.to_le_bytes()); // extra field
        };
        out.extend_from_slice(&LOCAL.to_le_bytes());
        common(&mut out);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(body);
        central.extend_from_slice(&CENTRAL.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // made by: MS-DOS, 2.0
        common(&mut central);
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attributes
        let attributes: u32 = if name.ends_with('/') { 0x10 } else { 0x20 };
        central.extend_from_slice(&attributes.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&END.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}
