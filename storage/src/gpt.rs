//! GUID partition tables (UEFI 2.x, chapter 5) and classic MBRs.
//!
//! [`read`] checks both copies of the header and entry array (CRC32) and
//! falls back to the backup when the primary is damaged. [`write`] lays out
//! a fresh table: protective MBR, primary header and entries, partitions
//! aligned to 1 MiB, then the backup entries and header at the end.

use crate::crc::crc32;
use crate::{Disk, Error, Result};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Guid(pub [u8; 16]);

impl Guid {
    /// Parses the usual text form `XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX`
    /// into GPT byte order (first three fields little-endian).
    pub const fn parse(s: &str) -> Guid {
        let b = s.as_bytes();
        assert!(b.len() == 36);
        const fn hex(c: u8) -> u8 {
            match c {
                b'0'..=b'9' => c - b'0',
                b'a'..=b'f' => c - b'a' + 10,
                b'A'..=b'F' => c - b'A' + 10,
                _ => panic!("bad GUID digit"),
            }
        }
        // Positions of each byte's two digits in text order.
        let pos = [0, 2, 4, 6, 9, 11, 14, 16, 19, 21, 24, 26, 28, 30, 32, 34];
        let mut t = [0u8; 16];
        let mut i = 0;
        while i < 16 {
            t[i] = hex(b[pos[i]]) << 4 | hex(b[pos[i] + 1]);
            i += 1;
        }
        // Text order to GPT order.
        Guid([t[3], t[2], t[1], t[0], t[5], t[4], t[7], t[6], t[8], t[9], t[10], t[11], t[12], t[13], t[14], t[15]])
    }

    /// A random (version 4) GUID from `seed`.
    pub fn random(seed: &mut u64) -> Guid {
        let mut b = [0u8; 16];
        b[..8].copy_from_slice(&splitmix(seed).to_le_bytes());
        b[8..].copy_from_slice(&splitmix(seed).to_le_bytes());
        b[7] = (b[7] & 0x0F) | 0x40;
        b[8] = (b[8] & 0x3F) | 0x80;
        Guid(b)
    }

    pub fn is_zero(&self) -> bool {
        self.0 == [0; 16]
    }
}

impl core::fmt::Display for Guid {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let b = &self.0;
        write!(
            f,
            "{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
            b[3], b[2], b[1], b[0], b[5], b[4], b[7], b[6], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
        )
    }
}

fn splitmix(s: &mut u64) -> u64 {
    *s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *s;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The EFI system partition.
pub const ESP: Guid = Guid::parse("C12A7328-F81F-11D2-BA4B-00A0C93EC93B");
/// Microsoft basic data (FAT, NTFS).
pub const BASIC_DATA: Guid = Guid::parse("EBD0A0A2-B9E5-4433-87C0-68B6B72699C7");
/// An OpFS volume.
pub const OPFS: Guid = Guid::parse("8B4F5053-4F50-4653-9E5C-2B6F7053F001");

#[derive(Clone, Debug)]
pub struct Partition {
    pub type_guid: Guid,
    pub unique_guid: Guid,
    pub first_lba: u64,
    pub last_lba: u64,
    pub attributes: u64,
    pub name: String,
}

impl Partition {
    /// Sectors from `first_lba` to `last_lba` inclusive (0 if they are the
    /// wrong way round; never wraps).
    pub fn sectors(&self) -> u64 {
        if self.last_lba < self.first_lba {
            return 0;
        }
        (self.last_lba - self.first_lba).saturating_add(1)
    }
}

#[derive(Clone, Debug)]
pub struct Table {
    pub disk_guid: Guid,
    pub partitions: Vec<Partition>,
    /// True if the primary copy was damaged and the backup was used.
    pub used_backup: bool,
}

const ENTRIES: usize = 128;
const ENTRY_SIZE: usize = 128;
/// Largest entry array accepted (the usual one is 16 KiB).
const MAX_ENTRY_BYTES: usize = 1 << 20;

fn u32_at(b: &[u8], o: usize) -> u32 {
    let mut a = [0u8; 4];
    a.copy_from_slice(&b[o..o + 4]);
    u32::from_le_bytes(a)
}

fn u64_at(b: &[u8], o: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[o..o + 8]);
    u64::from_le_bytes(a)
}

fn check_sector_size(ss: u32) -> Result<()> {
    if ss.is_power_of_two() && (512..=4096).contains(&ss) { Ok(()) } else { Err(Error::Unsupported) }
}

/// Reads whole sectors covering `bytes` bytes at `lba` (NoMemory instead of
/// a failed allocation).
fn read_sectors<D: Disk + ?Sized>(disk: &mut D, lba: u64, bytes: usize) -> Result<Vec<u8>> {
    let ss = disk.sector_size() as usize;
    let len = bytes.div_ceil(ss) * ss;
    let mut buf = Vec::new();
    buf.try_reserve_exact(len).map_err(|_| Error::NoMemory)?;
    buf.resize(len, 0);
    disk.read(lba, &mut buf)?;
    Ok(buf)
}

/// Reads the header at `lba` and its entries; None if either is invalid.
/// Every size and position in the header is checked against the disk before
/// anything is allocated or read.
fn read_copy<D: Disk + ?Sized>(disk: &mut D, lba: u64) -> Result<Option<Table>> {
    let sectors = disk.sectors();
    let h = read_sectors(disk, lba, 512)?;
    if &h[0..8] != b"EFI PART" {
        return Ok(None);
    }
    let size = u32_at(&h, 12) as usize;
    if !(92..=h.len()).contains(&size) {
        return Ok(None);
    }
    let mut hc = h[..size].to_vec();
    hc[16..20].fill(0);
    if crc32(&hc) != u32_at(&h, 16) || u64_at(&h, 24) != lba {
        return Ok(None);
    }
    let (entry_lba, count, esize) = (u64_at(&h, 72), u32_at(&h, 80) as usize, u32_at(&h, 84) as usize);
    if !esize.is_power_of_two() || !(128..=4096).contains(&esize) || count == 0 || count > 1024 {
        return Ok(None);
    }
    let bytes = count * esize;
    if bytes > MAX_ENTRY_BYTES {
        return Ok(None);
    }
    // The entry array: past the MBR and the primary header, inside the disk,
    // and not over this header.
    let entry_sectors = (bytes as u64).div_ceil(u64::from(disk.sector_size()));
    let Some(entry_end) = entry_lba.checked_add(entry_sectors) else { return Ok(None) };
    if entry_lba < 2 || entry_end > sectors || (entry_lba..entry_end).contains(&lba) {
        return Ok(None);
    }
    let (first_usable, last_usable) = (u64_at(&h, 40), u64_at(&h, 48));
    if first_usable > last_usable || last_usable >= sectors {
        return Ok(None);
    }
    let entries = read_sectors(disk, entry_lba, bytes)?;
    if crc32(&entries[..bytes]) != u32_at(&h, 88) {
        return Ok(None);
    }
    let mut partitions = Vec::new();
    for i in 0..count {
        let e = &entries[i * esize..i * esize + esize];
        let type_guid = Guid(e[0..16].try_into().unwrap());
        if type_guid.is_zero() {
            continue;
        }
        let (first, last) = (u64_at(e, 32), u64_at(e, 40));
        if first > last || first < first_usable || last > last_usable {
            return Ok(None);
        }
        let units: Vec<u16> = (0..36).map(|k| u16::from_le_bytes([e[56 + 2 * k], e[57 + 2 * k]])).take_while(|&u| u != 0).collect();
        partitions.push(Partition {
            type_guid,
            unique_guid: Guid(e[16..32].try_into().unwrap()),
            first_lba: first,
            last_lba: last,
            attributes: u64_at(e, 48),
            name: char::decode_utf16(units).map(|c| c.unwrap_or('?')).collect(),
        });
    }
    Ok(Some(Table { disk_guid: Guid(h[56..72].try_into().unwrap()), partitions, used_backup: false }))
}

/// Reads the partition table; None if the disk has no (valid) GPT. The
/// backup at the end of the disk is used when the primary is damaged or
/// cannot be read; an error is returned only if neither copy could be read.
pub fn read<D: Disk + ?Sized>(disk: &mut D) -> Result<Option<Table>> {
    check_sector_size(disk.sector_size())?;
    if disk.sectors() < 68 {
        return Ok(None);
    }
    let primary = read_copy(disk, 1);
    if let Ok(Some(t)) = primary {
        return Ok(Some(t));
    }
    match read_copy(disk, disk.sectors() - 1) {
        Ok(Some(mut t)) => {
            t.used_backup = true;
            Ok(Some(t))
        }
        // Report the primary's read error, if it had one.
        Ok(None) => primary.map(|_| None),
        Err(e) => primary.and(Err(e)),
    }
}

/// A partition to create: `sectors == 0` takes the rest of the disk.
pub struct NewPartition<'a> {
    pub type_guid: Guid,
    pub unique_guid: Guid,
    pub sectors: u64,
    pub name: &'a str,
}

/// Writes a new GPT (both copies and a protective MBR) and returns the
/// partitions as laid out.
pub fn write<D: Disk + ?Sized>(disk: &mut D, disk_guid: Guid, parts: &[NewPartition]) -> Result<Vec<Partition>> {
    check_sector_size(disk.sector_size())?;
    let ss = disk.sector_size() as u64;
    let total = disk.sectors();
    let entry_sectors = (ENTRIES * ENTRY_SIZE) as u64 / ss;
    let first_usable = 2 + entry_sectors;
    let last_usable = total.checked_sub(2 + entry_sectors).ok_or(Error::NoSpace)?;
    let align = (1 << 20) / ss;
    if parts.len() > ENTRIES {
        return Err(Error::InvalidArgument);
    }

    let mut laid = Vec::new();
    let mut next = first_usable.next_multiple_of(align);
    for p in parts {
        let last = if p.sectors == 0 { last_usable } else { next.checked_add(p.sectors - 1).ok_or(Error::NoSpace)? };
        if next > last_usable || last > last_usable || p.name.encode_utf16().count() > 36 {
            return Err(Error::NoSpace);
        }
        laid.push(Partition {
            type_guid: p.type_guid,
            unique_guid: p.unique_guid,
            first_lba: next,
            last_lba: last,
            attributes: 0,
            name: String::from(p.name),
        });
        next = (last + 1).next_multiple_of(align);
    }
    write_partitions(disk, disk_guid, &laid)?;
    Ok(laid)
}

/// Writes a GPT (both copies and a protective MBR) holding exactly `laid`,
/// as given: the layout is the caller's (tests use it to build tables that
/// [`write`] would never make).
pub fn write_partitions<D: Disk + ?Sized>(disk: &mut D, disk_guid: Guid, laid: &[Partition]) -> Result<()> {
    check_sector_size(disk.sector_size())?;
    let ss = disk.sector_size() as u64;
    let total = disk.sectors();
    let entry_sectors = (ENTRIES * ENTRY_SIZE) as u64 / ss;
    let first_usable = 2 + entry_sectors;
    let last_usable = total.checked_sub(2 + entry_sectors).ok_or(Error::NoSpace)?;
    if laid.len() > ENTRIES || laid.iter().any(|p| p.first_lba < first_usable || p.last_lba > last_usable || p.first_lba > p.last_lba || p.name.encode_utf16().count() > 36) {
        return Err(Error::InvalidArgument);
    }
    let mut entries = vec![0u8; ENTRIES * ENTRY_SIZE];
    for (i, p) in laid.iter().enumerate() {
        let e = &mut entries[i * ENTRY_SIZE..(i + 1) * ENTRY_SIZE];
        e[0..16].copy_from_slice(&p.type_guid.0);
        e[16..32].copy_from_slice(&p.unique_guid.0);
        e[32..40].copy_from_slice(&p.first_lba.to_le_bytes());
        e[40..48].copy_from_slice(&p.last_lba.to_le_bytes());
        e[48..56].copy_from_slice(&p.attributes.to_le_bytes());
        for (k, u) in p.name.encode_utf16().enumerate() {
            e[56 + 2 * k..58 + 2 * k].copy_from_slice(&u.to_le_bytes());
        }
    }
    let entries_crc = crc32(&entries);
    let header = |my: u64, alt: u64, entry_lba: u64| {
        let mut h = vec![0u8; ss as usize];
        h[0..8].copy_from_slice(b"EFI PART");
        h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        h[12..16].copy_from_slice(&92u32.to_le_bytes());
        h[24..32].copy_from_slice(&my.to_le_bytes());
        h[32..40].copy_from_slice(&alt.to_le_bytes());
        h[40..48].copy_from_slice(&first_usable.to_le_bytes());
        h[48..56].copy_from_slice(&last_usable.to_le_bytes());
        h[56..72].copy_from_slice(&disk_guid.0);
        h[72..80].copy_from_slice(&entry_lba.to_le_bytes());
        h[80..84].copy_from_slice(&(ENTRIES as u32).to_le_bytes());
        h[84..88].copy_from_slice(&(ENTRY_SIZE as u32).to_le_bytes());
        h[88..92].copy_from_slice(&entries_crc.to_le_bytes());
        let crc = crc32(&h[..92]);
        h[16..20].copy_from_slice(&crc.to_le_bytes());
        h
    };

    // Protective MBR: one partition of type 0xEE covering the disk.
    let mut mbr = vec![0u8; ss as usize];
    let e = &mut mbr[446..462];
    e[1..4].copy_from_slice(&[0x00, 0x02, 0x00]);
    e[4] = 0xEE;
    e[5..8].copy_from_slice(&[0xFF, 0xFF, 0xFF]);
    e[8..12].copy_from_slice(&1u32.to_le_bytes());
    e[12..16].copy_from_slice(&((total - 1).min(u64::from(u32::MAX)) as u32).to_le_bytes());
    mbr[510] = 0x55;
    mbr[511] = 0xAA;

    disk.write(0, &mbr)?;
    disk.write(2, &entries)?;
    disk.write(1, &header(1, total - 1, 2))?;
    disk.write(total - 1 - entry_sectors, &entries)?;
    disk.write(total - 1, &header(total - 1, 1, total - 1 - entry_sectors))?;
    disk.flush()
}

/// A classic MBR partition.
#[derive(Clone, Copy, Debug)]
pub struct MbrPartition {
    pub kind: u8,
    pub bootable: bool,
    pub first_lba: u64,
    pub sectors: u64,
}

/// The four primary MBR partitions (empty entries left out). An MBR whose
/// only partition has type 0xEE protects a GPT.
pub fn read_mbr<D: Disk + ?Sized>(disk: &mut D) -> Result<Vec<MbrPartition>> {
    check_sector_size(disk.sector_size())?;
    let b = read_sectors(disk, 0, 512)?;
    if b[510] != 0x55 || b[511] != 0xAA {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for i in 0..4 {
        let e = &b[446 + 16 * i..462 + 16 * i];
        let (kind, first, count) = (e[4], u32_at(e, 8), u32_at(e, 12));
        if kind != 0 && count != 0 {
            out.push(MbrPartition { kind, bootable: e[0] == 0x80, first_lba: u64::from(first), sectors: u64::from(count) });
        }
    }
    Ok(out)
}
