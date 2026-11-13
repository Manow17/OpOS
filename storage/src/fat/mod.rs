//! FAT12, FAT16 and FAT32 with long file names (VFAT), read and write,
//! plus formatting. OpOS uses it for EFI system partitions and FAT data
//! volumes.
//!
//! The file allocation table is kept in memory while mounted (FAT32 entries
//! with their reserved top bits) together with a count of free clusters.
//! Changed table sectors are written back, to every copy, on [`Fat::flush`].
//! FAT has no journal: a crash can lose or leak clusters, as on every other
//! system.
//!
//! Everything read from the disk is checked before it is used: a damaged or
//! hostile volume gives errors, never a panic or an allocation sized by a
//! field on the disk. Directories are limited to 65536 entries, as the FAT
//! specification says, and long names to 20 pieces (255 characters).
//!
//! Files are addressed by [`Node`]s, which remember where their directory
//! entry is so that size and start-cluster changes can be written back.

use crate::time;
use crate::{Disk, Error, Result};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FatType {
    Fat12,
    Fat16,
    Fat32,
}

const ATTR_READ_ONLY: u8 = 0x01;
const ATTR_HIDDEN: u8 = 0x02;
const ATTR_SYSTEM: u8 = 0x04;
const ATTR_VOLUME: u8 = 0x08;
const ATTR_DIRECTORY: u8 = 0x10;
const ATTR_ARCHIVE: u8 = 0x20;
const ATTR_LFN: u8 = 0x0F;

/// Most entries a directory may have (the FAT specification's limit).
const MAX_DIR_ENTRIES: u32 = 65_536;
/// Most long-name pieces of one name (20 x 13 = 260 UTF-16 units).
const MAX_LFN_PIECES: u8 = 20;
/// Byte offsets of the 13 UTF-16 units in a long-name entry.
const LFN_UNITS: [usize; 13] = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
/// Chain positions remembered, so sequential access does not walk chains
/// from their start every time.
const WALKS: usize = 4;
/// Deepest directory tree followed when checking a directory move.
const MAX_DEPTH: usize = 4096;
/// Largest in-memory allocation table (bytes).
const MAX_TABLE: u64 = 64 << 20;

/// Where a node's directory entry lives: the directory's first cluster
/// (0: the fixed FAT12/16 root) and the entry's index in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryRef {
    pub dir: u32,
    pub index: u32,
}

impl EntryRef {
    /// A number that identifies the entry on its volume (never 0, which is
    /// left for the root directory).
    pub fn key(self) -> u64 {
        ((u64::from(self.dir) << 32) | u64::from(self.index)) + 1
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    /// The 8.3 name as stored (blank for the root).
    pub short: [u8; 11],
    pub dir: bool,
    pub first_cluster: u32,
    pub size: u32,
    pub attributes: u8,
    pub written: u64,
    pub created: u64,
    pub accessed: u64,
    /// None for the root directory.
    pub entry: Option<EntryRef>,
}

pub struct Fat<D: Disk> {
    disk: D,
    pub kind: FatType,
    ss: u32,
    spc: u32,
    reserved: u32,
    fats: u32,
    fat_sectors: u32,
    root_entries: u32,
    root_start: u32,
    root_cluster: u32,
    data_start: u32,
    clusters: u32,
    fsinfo: u32,
    /// Entries as stored (FAT32 entries keep their top 4 bits).
    table: Vec<u32>,
    /// Sectors of the table changed since the last flush.
    dirty_sectors: Vec<bool>,
    table_dirty: bool,
    /// Something was written since the disk was last flushed.
    unsynced: bool,
    free: u32,
    next_free: u32,
    /// Recent (first cluster, position, cluster) of chain walks.
    walks: [(u32, u32, u32); WALKS],
    walk_next: usize,
    /// Recent (first cluster, length, last cluster) of chains, kept apart
    /// from `walks` so that finding a chain's end does not lose the
    /// position sequential I/O continues from.
    ends: [(u32, u32, u32); WALKS],
    end_next: usize,
    /// The directory sector read last.
    sector: Option<(u64, Vec<u8>)>,
    /// Zeros for clearing clusters (a cluster, at most 64 KiB).
    zeros: Vec<u8>,
    pub label: String,
    clock: fn() -> u64,
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

/// Checksum of an 8.3 name, stored in its long-name entries.
fn lfn_checksum(short: &[u8]) -> u8 {
    short[..11].iter().fold(0u8, |s, &c| ((s & 1) << 7).wrapping_add(s >> 1).wrapping_add(c))
}

/// The 8.3 name as text ("NAME.EXT"); bytes above 0x7F are read as
/// Latin-1 so that every stored name gives some text.
fn short_to_string(n: &[u8; 11], lower_base: bool, lower_ext: bool) -> String {
    let text = |b: &[u8], lower: bool| -> String {
        let end = b.iter().rposition(|&c| c != b' ').map_or(0, |i| i + 1);
        b[..end].iter().map(|&c| char::from(if lower { c.to_ascii_lowercase() } else { c })).collect()
    };
    let mut s = text(&n[..8], lower_base);
    if n[0] == 0x05 {
        s.replace_range(0..1, "\u{E5}");
    }
    let ext = text(&n[8..], lower_ext);
    if !ext.is_empty() {
        s.push('.');
        s.push_str(&ext);
    }
    s
}

fn valid_short_char(c: u8) -> bool {
    c.is_ascii_uppercase() || c.is_ascii_digit() || b"!#$%&'()-@^_`{}~".contains(&c)
}

/// The name as an exact 8.3 name, if it is one (upper case only).
fn exact_short(name: &str) -> Option<[u8; 11]> {
    let (base, ext) = match name.rsplit_once('.') {
        Some((b, e)) => (b, e),
        None => (name, ""),
    };
    if base.is_empty() || base.len() > 8 || ext.len() > 3 || base.contains('.') {
        return None;
    }
    let mut out = [b' '; 11];
    for (i, c) in base.bytes().enumerate() {
        if !valid_short_char(c) {
            return None;
        }
        out[i] = c;
    }
    for (i, c) in ext.bytes().enumerate() {
        if !valid_short_char(c) {
            return None;
        }
        out[8 + i] = c;
    }
    Some(out)
}

/// A short name for `name` with numeric tail `n` ("LONGNA~1.TXT").
fn generated_short(name: &str, n: u32) -> [u8; 11] {
    let (base, ext) = match name.rsplit_once('.') {
        Some((b, e)) if !b.is_empty() => (b, e),
        _ => (name, ""),
    };
    let clean = |s: &str| -> Vec<u8> {
        s.chars()
            .filter(|c| *c != ' ' && *c != '.')
            .map(|c| {
                let u = c.to_ascii_uppercase();
                if u.is_ascii() && valid_short_char(u as u8) { u as u8 } else { b'_' }
            })
            .collect()
    };
    let (b, e) = (clean(base), clean(ext));
    let tail = alloc::format!("~{n}");
    let keep = (8 - tail.len()).min(b.len()).max(1);
    let mut out = [b' '; 11];
    let bb: Vec<u8> = if b.is_empty() { vec![b'_'] } else { b };
    for (i, &c) in bb.iter().take(keep).enumerate() {
        out[i] = c;
    }
    for (i, c) in tail.bytes().enumerate() {
        out[keep.min(bb.len()) + i] = c;
    }
    for (i, &c) in e.iter().take(3).enumerate() {
        out[8 + i] = c;
    }
    out
}

/// `len` zero bytes, or NoMemory.
fn zeroed(len: usize) -> Result<Vec<u8>> {
    let mut v = Vec::new();
    v.try_reserve_exact(len).map_err(|_| Error::NoMemory)?;
    v.resize(len, 0);
    Ok(v)
}

/// The creation time's 10 ms units within its 2 s FAT time (0-199).
fn crt_tenth(ft: u64) -> u8 {
    if ft < time::UNIX_EPOCH { 0 } else { ((ft - time::UNIX_EPOCH) / 100_000 % 200) as u8 }
}

/// Characters FAT long names may not contain.
fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || name == "." || name == ".." || name.ends_with('.') || name.ends_with(' ') {
        return Err(Error::InvalidName);
    }
    if name.encode_utf16().count() > 255 {
        return Err(Error::NameTooLong);
    }
    if name.chars().any(|c| (c as u32) < 0x20 || "\"*/:<>?\\|".contains(c)) {
        return Err(Error::InvalidName);
    }
    Ok(())
}

impl<D: Disk> Fat<D> {
    // ------------------------------------------------------------ mount ----

    pub fn mount(disk: D, clock: fn() -> u64) -> Result<Self> {
        Self::mount_limited(disk, clock, MAX_TABLE)
    }

    /// [`Fat::mount`], refusing (with NoMemory) a volume whose in-memory
    /// allocation table would take more than `max_table` bytes: the kernel
    /// keeps a budget for all mounted FAT volumes together.
    pub fn mount_limited(mut disk: D, clock: fn() -> u64, max_table: u64) -> Result<Self> {
        let ss = disk.sector_size();
        if !ss.is_power_of_two() || !(512..=4096).contains(&ss) {
            return Err(Error::Unsupported);
        }
        let mut b = vec![0u8; ss as usize];
        disk.read(0, &mut b)?;
        if b[510] != 0x55 || b[511] != 0xAA {
            return Err(Error::Corrupt("no boot sector signature"));
        }
        let bpb = Error::Corrupt("BIOS parameter block");
        let bps = u32::from(u16_at(&b, 11));
        let spc = u32::from(b[13]);
        let reserved = u32::from(u16_at(&b, 14));
        let fats = u32::from(b[16]);
        let root_entries = u32::from(u16_at(&b, 17));
        let total = if u16_at(&b, 19) != 0 { u32::from(u16_at(&b, 19)) } else { u32_at(&b, 32) };
        let fat16 = u32::from(u16_at(&b, 22));
        let fat_sectors = if fat16 != 0 { fat16 } else { u32_at(&b, 36) };
        if bps != ss
            || !spc.is_power_of_two()
            || spc > 128
            || reserved == 0
            || !(1..=4).contains(&fats)
            || fat_sectors == 0
            || u64::from(total) > disk.sectors()
        {
            return Err(bpb);
        }
        // Layout, in 64-bit arithmetic so nothing can wrap.
        let root_sectors = (u64::from(root_entries) * 32).div_ceil(u64::from(bps));
        let root_start = u64::from(reserved) + u64::from(fats) * u64::from(fat_sectors);
        let data_start = root_start + root_sectors;
        if data_start >= u64::from(total) {
            return Err(bpb);
        }
        let clusters = ((u64::from(total) - data_start) / u64::from(spc)) as u32;
        let kind = if clusters < 4085 {
            FatType::Fat12
        } else if clusters < 65525 {
            FatType::Fat16
        } else {
            FatType::Fat32
        };
        if clusters == 0 || clusters > 0x0FFF_FFF5 {
            return Err(bpb);
        }
        let (root_cluster, fsinfo, label_off) = if kind == FatType::Fat32 { (u32_at(&b, 44), u32::from(u16_at(&b, 48)), 71) } else { (0, 0, 43) };
        if kind == FatType::Fat32 && (root_cluster < 2 || root_cluster >= clusters + 2) {
            return Err(Error::Corrupt("root cluster"));
        }
        let fsinfo = if fsinfo != 0xFFFF && fsinfo < reserved { fsinfo } else { 0 };
        let label = short_to_string(&b[label_off..label_off + 11].try_into().unwrap(), false, false);
        // The table must hold an entry for every cluster.
        let n = clusters as usize + 2;
        let need = match kind {
            FatType::Fat12 => (n * 3).div_ceil(2),
            FatType::Fat16 => n * 2,
            FatType::Fat32 => n * 4,
        } as u64;
        if u64::from(fat_sectors) * u64::from(ss) < need {
            return Err(Error::Corrupt("allocation table too small"));
        }
        let used = need.div_ceil(u64::from(ss)) as u32;
        // The in-memory table takes 4 bytes per cluster: volumes needing
        // more than MAX_TABLE are not mounted (16M clusters: 512 GiB with
        // 32 KiB clusters).
        if n as u64 * 4 > MAX_TABLE {
            return Err(Error::Unsupported);
        }
        if n as u64 * 4 > max_table {
            return Err(Error::NoMemory);
        }
        let mut table: Vec<u32> = Vec::new();
        table.try_reserve_exact(n).map_err(|_| Error::NoMemory)?;
        let mut dirty_sectors = Vec::new();
        dirty_sectors.try_reserve_exact(used as usize).map_err(|_| Error::NoMemory)?;
        dirty_sectors.resize(used as usize, false);
        // Load the first FAT a piece at a time (FAT12, whose entries
        // straddle sectors and which is at most 6 KiB, at once).
        let per_read = if kind == FatType::Fat12 { used } else { (65536 / ss).max(1) };
        let mut raw = zeroed((per_read * ss) as usize)?;
        let mut s = 0u32;
        while s < used {
            let k = per_read.min(used - s);
            let bytes = (k * ss) as usize;
            disk.read(u64::from(reserved) + u64::from(s), &mut raw[..bytes])?;
            match kind {
                FatType::Fat12 => {
                    for c in 0..n {
                        let v = u16_at(&raw, c * 3 / 2);
                        table.push(u32::from(if c % 2 == 0 { v & 0xFFF } else { v >> 4 }));
                    }
                }
                FatType::Fat16 | FatType::Fat32 => {
                    let w = if kind == FatType::Fat32 { 4 } else { 2 };
                    let first = s as usize * ss as usize / w;
                    for c in first..(first + bytes / w).min(n) {
                        let o = (c - first) * w;
                        table.push(if w == 4 { u32_at(&raw, o) } else { u32::from(u16_at(&raw, o)) });
                    }
                }
            }
            s += k;
        }
        let mask = if kind == FatType::Fat32 { 0x0FFF_FFFF } else { u32::MAX };
        let free = table[2..].iter().filter(|&&v| v & mask == 0).count() as u32;
        Ok(Fat {
            disk,
            kind,
            ss,
            spc,
            reserved,
            fats,
            fat_sectors,
            root_entries,
            root_start: root_start as u32,
            root_cluster,
            data_start: data_start as u32,
            clusters,
            fsinfo,
            table,
            dirty_sectors,
            table_dirty: false,
            unsynced: false,
            free,
            next_free: 2,
            walks: [(0, 0, 0); WALKS],
            walk_next: 0,
            ends: [(0, 0, 0); WALKS],
            end_next: 0,
            sector: None,
            zeros: zeroed((spc * ss).min(65536) as usize)?,
            label,
            clock,
        })
    }

    /// Writes back the changed parts of the allocation table and flushes
    /// the disk. Does nothing when nothing changed.
    pub fn flush(&mut self) -> Result<()> {
        self.write_table()?;
        if self.unsynced {
            self.disk.flush()?;
            self.unsynced = false;
        }
        Ok(())
    }

    fn write_table(&mut self) -> Result<()> {
        if !self.table_dirty {
            return Ok(());
        }
        let mut buf = vec![0u8; self.ss as usize];
        for s in 0..self.dirty_sectors.len() {
            if !self.dirty_sectors[s] {
                continue;
            }
            // Start from what is on disk, so bytes past the last cluster's
            // entry stay as they are.
            self.disk.read(u64::from(self.reserved) + s as u64, &mut buf)?;
            self.encode_sector(s, &mut buf);
            for f in 0..self.fats {
                let lba = u64::from(self.reserved) + u64::from(f) * u64::from(self.fat_sectors) + s as u64;
                self.dw(lba, &buf)?;
            }
            self.dirty_sectors[s] = false;
        }
        if self.kind == FatType::Fat32 && self.fsinfo != 0 {
            self.disk.read(u64::from(self.fsinfo), &mut buf)?;
            if u32_at(&buf, 0) == 0x4161_5252 && u32_at(&buf, 484) == 0x6141_7272 {
                put32(&mut buf, 488, self.free);
                put32(&mut buf, 492, self.next_free);
                self.dw(u64::from(self.fsinfo), &buf)?;
            }
        }
        self.table_dirty = false;
        Ok(())
    }

    /// Puts the table entries that fall in table sector `s` into `buf`.
    fn encode_sector(&self, s: usize, buf: &mut [u8]) {
        let ss = self.ss as usize;
        let (lo, hi) = (s * ss, (s + 1) * ss);
        match self.kind {
            FatType::Fat32 | FatType::Fat16 => {
                let w = if self.kind == FatType::Fat32 { 4 } else { 2 };
                for c in lo / w..(hi / w).min(self.table.len()) {
                    let o = c * w - lo;
                    if w == 4 {
                        put32(buf, o, self.table[c]);
                    } else {
                        put16(buf, o, self.table[c] as u16);
                    }
                }
            }
            FatType::Fat12 => {
                // Entry c covers bytes c*3/2 and c*3/2 + 1.
                let first = (lo * 2 / 3).saturating_sub(1);
                for c in first..(hi * 2 / 3 + 1).min(self.table.len()) {
                    let o = c * 3 / 2;
                    let v = self.table[c] & 0xFFF;
                    let (b0, b1) = if c % 2 == 0 {
                        (v as u8, ((v >> 8) as u8) & 0x0F)
                    } else {
                        (((v & 0xF) << 4) as u8, (v >> 4) as u8)
                    };
                    let (m0, m1) = if c % 2 == 0 { (0xFFu8, 0x0Fu8) } else { (0xF0u8, 0xFFu8) };
                    for (byte, val, m) in [(o, b0, m0), (o + 1, b1, m1)] {
                        if (lo..hi).contains(&byte) {
                            let i = byte - lo;
                            buf[i] = (buf[i] & !m) | (val & m);
                        }
                    }
                }
            }
        }
    }

    pub fn unmount(mut self) -> Result<D> {
        self.flush()?;
        Ok(self.disk)
    }

    /// Bytes of memory the mounted volume keeps (its table and buffers).
    pub fn table_bytes(&self) -> u64 {
        (self.table.capacity() * 4 + self.dirty_sectors.capacity() + self.zeros.capacity()) as u64
    }

    pub fn cluster_bytes(&self) -> u32 {
        self.spc * self.ss
    }

    pub fn total_clusters(&self) -> u32 {
        self.clusters
    }

    pub fn free_clusters(&self) -> u32 {
        self.free
    }

    /// Writes to the disk, keeping the directory-sector cache coherent.
    fn dw(&mut self, lba: u64, buf: &[u8]) -> Result<()> {
        if let Some((s, _)) = &self.sector {
            let n = (buf.len() / self.ss as usize) as u64;
            if *s >= lba && *s < lba + n {
                self.sector = None;
            }
        }
        self.unsynced = true;
        self.disk.write(lba, buf)
    }

    // ---------------------------------------------------------- clusters ----

    fn eoc(&self) -> u32 {
        match self.kind {
            FatType::Fat12 => 0xFFF,
            FatType::Fat16 => 0xFFFF,
            FatType::Fat32 => 0x0FFF_FFFF,
        }
    }

    fn is_end(&self, v: u32) -> bool {
        v >= self.eoc() - 7 || v < 2
    }

    /// The table entry of cluster `c` (without FAT32's reserved bits).
    fn get(&self, c: u32) -> u32 {
        let v = self.table[c as usize];
        if self.kind == FatType::Fat32 { v & 0x0FFF_FFFF } else { v }
    }

    fn set(&mut self, c: u32, v: u32) {
        let old = self.get(c);
        if old == 0 && v != 0 {
            self.free -= 1;
        } else if old != 0 && v == 0 {
            self.free += 1;
        }
        // Positions remembered stay valid when a cluster is taken or a
        // chain is extended at its end; anything else forgets them. Chain
        // ends are forgotten whenever an end changes.
        if !(old == 0 || (self.is_end(old) && !self.is_end(v))) {
            self.walks = [(0, 0, 0); WALKS];
        }
        if old != 0 {
            self.ends = [(0, 0, 0); WALKS];
        }
        let i = c as usize;
        self.table[i] = if self.kind == FatType::Fat32 { (self.table[i] & 0xF000_0000) | (v & 0x0FFF_FFFF) } else { v };
        let (byte, width) = match self.kind {
            FatType::Fat32 => (i * 4, 4),
            FatType::Fat16 => (i * 2, 2),
            FatType::Fat12 => (i * 3 / 2, 2),
        };
        let ss = self.ss as usize;
        for s in [byte / ss, (byte + width - 1) / ss] {
            if let Some(d) = self.dirty_sectors.get_mut(s) {
                *d = true;
            }
        }
        self.table_dirty = true;
    }

    fn next(&self, c: u32) -> Result<Option<u32>> {
        if c < 2 || c as usize >= self.table.len() {
            return Err(Error::Corrupt("cluster out of range"));
        }
        let v = self.get(c);
        if self.is_end(v) {
            Ok(None)
        } else if v as usize >= self.table.len() {
            Err(Error::Corrupt("cluster chain"))
        } else {
            Ok(Some(v))
        }
    }

    fn remember(&mut self, first: u32, index: u32, cluster: u32) {
        if let Some(w) = self.walks.iter_mut().find(|w| w.0 == first) {
            *w = (first, index, cluster);
            return;
        }
        self.walks[self.walk_next] = (first, index, cluster);
        self.walk_next = (self.walk_next + 1) % WALKS;
    }

    /// Where to start walking the chain at `first` to reach position `k`.
    fn walk_start(&self, first: u32, k: u32) -> Result<(u32, u32)> {
        if first < 2 || first as usize >= self.table.len() {
            return Err(Error::Corrupt("cluster out of range"));
        }
        let mut best = (0, first);
        for &(f, i, c) in &self.walks {
            if f == first && i <= k && i >= best.0 {
                best = (i, c);
            }
        }
        Ok(best)
    }

    /// The cluster at position `k` of the chain that starts at `first`, or
    /// None when the chain is shorter.
    fn cluster_at(&mut self, first: u32, k: u32) -> Result<Option<u32>> {
        if first == 0 {
            return Ok(None);
        }
        let (mut i, mut c) = self.walk_start(first, k)?;
        while i < k {
            match self.next(c)? {
                Some(x) => c = x,
                None => {
                    self.remember(first, i, c);
                    return Ok(None);
                }
            }
            i += 1;
            if i > self.clusters {
                return Err(Error::Corrupt("cluster chain loops"));
            }
        }
        self.remember(first, k, c);
        Ok(Some(c))
    }

    /// The length of the chain at `first` and its last cluster ((0, 0) for
    /// no chain).
    fn chain_end(&mut self, first: u32) -> Result<(u32, u32)> {
        if first == 0 {
            return Ok((0, 0));
        }
        if let Some(&(_, len, last)) = self.ends.iter().find(|e| e.0 == first) {
            return Ok((len, last));
        }
        let (mut i, mut c) = self.walk_start(first, u32::MAX)?;
        while let Some(x) = self.next(c)? {
            c = x;
            i += 1;
            if i > self.clusters {
                return Err(Error::Corrupt("cluster chain loops"));
            }
        }
        self.remember_end(first, i + 1, c);
        Ok((i + 1, c))
    }

    fn remember_end(&mut self, first: u32, len: u32, last: u32) {
        if let Some(e) = self.ends.iter_mut().find(|e| e.0 == first) {
            *e = (first, len, last);
            return;
        }
        self.ends[self.end_next] = (first, len, last);
        self.end_next = (self.end_next + 1) % WALKS;
    }

    /// Takes a free cluster (zeroed on disk) and marks it the end of a chain.
    fn alloc_cluster(&mut self) -> Result<u32> {
        if self.free == 0 {
            return Err(Error::NoSpace);
        }
        let n = self.clusters + 2;
        let mut c = if (2..n).contains(&self.next_free) { self.next_free } else { 2 };
        let mut found = None;
        for _ in 0..self.clusters {
            if self.get(c) == 0 {
                found = Some(c);
                break;
            }
            c = if c + 1 >= n { 2 } else { c + 1 };
        }
        let c = found.ok_or(Error::NoSpace)?;
        let eoc = self.eoc();
        self.set(c, eoc);
        self.next_free = c + 1;
        if let Err(e) = self.zero_cluster(c) {
            self.set(c, 0);
            return Err(e);
        }
        Ok(c)
    }

    fn zero_cluster(&mut self, c: u32) -> Result<()> {
        let ss = u64::from(self.ss);
        let per = self.zeros.len() as u64 / ss;
        let mut lba = self.cluster_lba(c);
        let mut left = u64::from(self.spc);
        while left > 0 {
            let k = per.min(left);
            let z = core::mem::take(&mut self.zeros);
            let r = self.dw(lba, &z[..(k * ss) as usize]);
            self.zeros = z;
            r?;
            lba += k;
            left -= k;
        }
        Ok(())
    }

    fn free_chain(&mut self, first: u32) -> Result<()> {
        let mut c = first;
        let mut steps = 0;
        while c >= 2 {
            let next = self.next(c)?;
            self.set(c, 0);
            steps += 1;
            if steps > self.clusters {
                return Err(Error::Corrupt("cluster chain loops"));
            }
            match next {
                Some(x) => c = x,
                None => break,
            }
        }
        Ok(())
    }

    fn cluster_lba(&self, c: u32) -> u64 {
        u64::from(self.data_start) + u64::from(c - 2) * u64::from(self.spc)
    }

    // ------------------------------------------------------- directories ----

    pub fn root(&self) -> Node {
        Node {
            name: String::new(),
            short: [b' '; 11],
            dir: true,
            first_cluster: self.root_cluster,
            size: 0,
            attributes: ATTR_DIRECTORY,
            written: 0,
            created: 0,
            accessed: 0,
            entry: None,
        }
    }

    /// Sector of directory entry `index` of directory `dir` (by first
    /// cluster; 0 is the fixed root), extending the directory if `grow`.
    fn entry_sector(&mut self, dir: u32, index: u32, grow: bool) -> Result<Option<(u64, usize)>> {
        let per_sector = self.ss / 32;
        if dir == 0 {
            if index >= self.root_entries {
                return Ok(None);
            }
            return Ok(Some((u64::from(self.root_start) + u64::from(index / per_sector), (index % per_sector) as usize * 32)));
        }
        if index >= MAX_DIR_ENTRIES {
            return Ok(None);
        }
        let per_cluster = per_sector * self.spc;
        let k = index / per_cluster;
        let c = match self.cluster_at(dir, k)? {
            Some(c) => c,
            None if grow && k > 0 => {
                // One past the end: the directory grows by a cluster.
                let Some(last) = self.cluster_at(dir, k - 1)? else { return Ok(None) };
                let nc = self.alloc_cluster()?;
                self.set(last, nc);
                nc
            }
            None => return Ok(None),
        };
        let within = index % per_cluster;
        Ok(Some((self.cluster_lba(c) + u64::from(within / per_sector), (within % per_sector) as usize * 32)))
    }

    fn load_sector(&mut self, lba: u64) -> Result<()> {
        if matches!(&self.sector, Some((s, _)) if *s == lba) {
            return Ok(());
        }
        let mut b = match self.sector.take() {
            Some((_, b)) => b,
            None => vec![0u8; self.ss as usize],
        };
        self.disk.read(lba, &mut b)?;
        self.sector = Some((lba, b));
        Ok(())
    }

    fn read_entry(&mut self, dir: u32, index: u32) -> Result<Option<[u8; 32]>> {
        let Some((lba, off)) = self.entry_sector(dir, index, false)? else { return Ok(None) };
        self.load_sector(lba)?;
        let b = &self.sector.as_ref().ok_or(Error::Io)?.1;
        Ok(Some(b[off..off + 32].try_into().unwrap()))
    }

    fn write_entry(&mut self, dir: u32, index: u32, e: &[u8; 32]) -> Result<()> {
        let (lba, off) = self.entry_sector(dir, index, true)?.ok_or(Error::NoSpace)?;
        self.load_sector(lba)?;
        let (_, mut b) = self.sector.take().ok_or(Error::Io)?;
        b[off..off + 32].copy_from_slice(e);
        self.unsynced = true;
        let r = self.disk.write(lba, &b);
        if r.is_ok() {
            self.sector = Some((lba, b));
        }
        r
    }

    fn dir_key(&self, dir: &Node) -> Result<u32> {
        if !dir.dir {
            return Err(Error::NotADirectory);
        }
        match dir.entry {
            None if self.kind != FatType::Fat32 => Ok(0),
            None => Ok(self.root_cluster),
            Some(_) if dir.first_cluster < 2 => Err(Error::Corrupt("directory without clusters")),
            Some(_) => Ok(dir.first_cluster),
        }
    }

    fn node_from(&self, e: &[u8; 32], name: String, entry: EntryRef) -> Node {
        let hi = if self.kind == FatType::Fat32 { u32::from(u16_at(e, 20)) << 16 } else { 0 };
        Node {
            name,
            short: e[..11].try_into().unwrap(),
            dir: e[11] & ATTR_DIRECTORY != 0,
            first_cluster: hi | u32::from(u16_at(e, 26)),
            size: u32_at(e, 28),
            attributes: e[11],
            written: time::from_fat(u16_at(e, 24), u16_at(e, 22)),
            // Byte 13: 10 ms units (0-199) on top of the 2 s creation time.
            created: time::from_fat(u16_at(e, 16), u16_at(e, 14)) + u64::from(e[13].min(199)) * 100_000,
            accessed: time::from_fat(u16_at(e, 18), 0),
            entry: Some(entry),
        }
    }

    /// The entry at or after index `cookie` of `dir` and the index after it
    /// ("." and ".." are skipped).
    pub fn readdir(&mut self, dir: &Node, cookie: u32) -> Result<Option<(Node, u32)>> {
        let key = self.dir_key(dir)?;
        let mut units = [0u16; MAX_LFN_PIECES as usize * 13];
        // A long name being collected: (checksum, pieces, next piece wanted).
        let mut lfn: Option<(u8, u8, u8)> = None;
        let mut i = cookie;
        loop {
            let Some(e) = self.read_entry(key, i)? else { return Ok(None) };
            match e[0] {
                0x00 => return Ok(None),
                0xE5 => lfn = None,
                _ if e[11] & 0x3F == ATTR_LFN => {
                    let ord = e[0] & 0x1F;
                    if e[0] & 0x40 != 0 {
                        lfn = (1..=MAX_LFN_PIECES).contains(&ord).then_some((e[13], ord, ord));
                    }
                    lfn = match lfn {
                        Some((sum, count, want)) if want >= 1 && ord == want && e[13] == sum => {
                            let base = usize::from(ord - 1) * 13;
                            for (k, o) in LFN_UNITS.iter().enumerate() {
                                units[base + k] = u16_at(&e, *o);
                            }
                            Some((sum, count, want - 1))
                        }
                        _ => None,
                    };
                }
                _ if e[11] & ATTR_VOLUME != 0 => lfn = None,
                _ => {
                    let short: [u8; 11] = e[..11].try_into().unwrap();
                    if &short[..2] == b". " || &short[..3] == b".. " {
                        lfn = None;
                        i += 1;
                        continue;
                    }
                    let name = match lfn {
                        Some((sum, count, 0)) if sum == lfn_checksum(&short) => {
                            let u = units[..usize::from(count) * 13].iter().copied().take_while(|&u| u != 0 && u != 0xFFFF);
                            let s: String = char::decode_utf16(u).map(|c| c.unwrap_or('\u{FFFD}')).collect();
                            (!s.is_empty()).then_some(s)
                        }
                        _ => None,
                    };
                    let name = name.unwrap_or_else(|| short_to_string(&short, e[12] & 0x08 != 0, e[12] & 0x10 != 0));
                    let node = self.node_from(&e, name, EntryRef { dir: key, index: i });
                    return Ok(Some((node, i + 1)));
                }
            }
            i += 1;
        }
    }

    /// Finds `name` in `dir`, by its long name or by its 8.3 name (both
    /// case-insensitive, as Windows does).
    pub fn lookup(&mut self, dir: &Node, name: &str) -> Result<Option<Node>> {
        if !dir.dir {
            return Err(Error::NotADirectory);
        }
        let short = exact_short(&name.to_ascii_uppercase());
        let mut cookie = 0;
        while let Some((n, next)) = self.readdir(dir, cookie)? {
            if crate::opfs::names_equal(&n.name, name) || short == Some(n.short) {
                return Ok(Some(n));
            }
            cookie = next;
        }
        Ok(None)
    }

    /// The node whose short entry is at `at` (its name is the 8.3 name).
    pub fn node_at(&mut self, at: EntryRef) -> Result<Node> {
        let e = self.read_entry(at.dir, at.index)?.ok_or(Error::NotFound)?;
        if e[0] == 0 || e[0] == 0xE5 || e[11] & 0x3F == ATTR_LFN || e[11] & ATTR_VOLUME != 0 {
            return Err(Error::NotFound);
        }
        let name = short_to_string(&e[..11].try_into().unwrap(), e[12] & 0x08 != 0, e[12] & 0x10 != 0);
        Ok(self.node_from(&e, name, at))
    }

    /// All short names in `dir`, sorted (to keep generated ones unique).
    fn short_names(&mut self, key: u32) -> Result<Vec<[u8; 11]>> {
        let mut out = Vec::new();
        let mut i = 0;
        while let Some(e) = self.read_entry(key, i)? {
            if e[0] == 0 {
                break;
            }
            if e[0] != 0xE5 && e[11] & 0x3F != ATTR_LFN {
                out.push(e[..11].try_into().unwrap());
            }
            i += 1;
        }
        out.sort_unstable();
        Ok(out)
    }

    /// Finds `count` consecutive free entries in `dir`; returns the first.
    /// Fails, without changing anything, when the directory cannot hold
    /// them (the fixed root is full, the directory would pass its size
    /// limit, or no cluster is free to grow it).
    fn free_run(&mut self, key: u32, count: u32) -> Result<u32> {
        let mut i = 0;
        let mut run = 0;
        loop {
            match self.read_entry(key, i)? {
                Some(e) if e[0] == 0xE5 => run += 1,
                Some(e) if e[0] != 0x00 => run = 0,
                // The end marker or the end of the directory: everything
                // from here on is free.
                _ => {
                    let start = i - run;
                    let end = start + count;
                    if key == 0 {
                        return if end <= self.root_entries { Ok(start) } else { Err(Error::NoSpace) };
                    }
                    if end > MAX_DIR_ENTRIES {
                        return Err(Error::NoSpace);
                    }
                    let per_cluster = u64::from(self.ss / 32 * self.spc);
                    let cap = u64::from(self.chain_end(key)?.0) * per_cluster;
                    if u64::from(end) > cap && (u64::from(end) - cap).div_ceil(per_cluster) > u64::from(self.free) {
                        return Err(Error::NoSpace);
                    }
                    return Ok(start);
                }
            }
            if run == count {
                return Ok(i + 1 - count);
            }
            i += 1;
        }
    }

    fn short_entry(short: &[u8; 11], attr: u8, cluster: u32, size: u32, now: u64, lower: u8) -> [u8; 32] {
        let mut e = [0u8; 32];
        e[..11].copy_from_slice(short);
        e[11] = attr;
        e[12] = lower;
        let (d, t) = time::to_fat(now);
        e[13] = crt_tenth(now);
        put16(&mut e, 14, t);
        put16(&mut e, 16, d);
        put16(&mut e, 18, d);
        put16(&mut e, 20, (cluster >> 16) as u16);
        put16(&mut e, 22, t);
        put16(&mut e, 24, d);
        put16(&mut e, 26, cluster as u16);
        put32(&mut e, 28, size);
        e
    }

    /// Writes the entries for `name` (long-name entries, then the short
    /// one, which is `template` with the new 8.3 name) into `dir`; returns
    /// where the short entry is. On failure nothing it wrote is left.
    fn add_entries(&mut self, dir: &Node, name: &str, template: &[u8; 32]) -> Result<EntryRef> {
        check_name(name)?;
        let key = self.dir_key(dir)?;
        let taken = self.short_names(key)?;
        let free = |s: &[u8; 11]| taken.binary_search(s).is_err();
        // An exact 8.3 name needs no long entries; an all-lower-case one is
        // stored with the case flags Windows uses.
        let upper: String = name.to_ascii_uppercase();
        let (b, x) = name.rsplit_once('.').unwrap_or((name, ""));
        let one_case = |s: &str| s == s.to_ascii_lowercase() || s == s.to_ascii_uppercase();
        let (short, lower, long) = match exact_short(&upper) {
            Some(s) if free(&s) && upper == name => (s, 0, false),
            Some(s) if free(&s) && name.is_ascii() && one_case(b) && one_case(x) => {
                let flags = if b.bytes().any(|c| c.is_ascii_lowercase()) { 0x08 } else { 0 } | if x.bytes().any(|c| c.is_ascii_lowercase()) { 0x10 } else { 0 };
                (s, flags, false)
            }
            _ => {
                let mut n = 1;
                let mut s = generated_short(name, n);
                while !free(&s) {
                    n += 1;
                    if n > 999_999 {
                        return Err(Error::NoSpace);
                    }
                    s = generated_short(name, n);
                }
                (s, 0, true)
            }
        };
        let units: Vec<u16> = name.encode_utf16().collect();
        let lfn_count = if long { units.len().div_ceil(13) as u32 } else { 0 };
        let first = self.free_run(key, lfn_count + 1)?;
        let sum = lfn_checksum(&short);
        let mut entry = *template;
        entry[..11].copy_from_slice(&short);
        entry[12] = (template[12] & !0x18) | lower;
        for k in 0..=lfn_count {
            let e = if k < lfn_count {
                let ord = lfn_count - k; // the last piece first
                let mut e = [0u8; 32];
                e[0] = ord as u8 | if k == 0 { 0x40 } else { 0 };
                e[11] = ATTR_LFN;
                e[13] = sum;
                let piece = (ord - 1) as usize * 13;
                for (j, o) in LFN_UNITS.iter().enumerate() {
                    let u = match units.get(piece + j) {
                        Some(&u) => u,
                        None if piece + j == units.len() => 0,
                        None => 0xFFFF,
                    };
                    put16(&mut e, *o, u);
                }
                e
            } else {
                entry
            };
            if let Err(err) = self.write_entry(key, first + k, &e) {
                for j in 0..k {
                    let _ = self.erase_entry(key, first + j);
                }
                return Err(err);
            }
        }
        Ok(EntryRef { dir: key, index: first + lfn_count })
    }

    fn erase_entry(&mut self, dir: u32, index: u32) -> Result<()> {
        if let Some(mut e) = self.read_entry(dir, index)? {
            e[0] = 0xE5;
            self.write_entry(dir, index, &e)?;
        }
        Ok(())
    }

    /// Marks a node's short entry and its long-name entries deleted and
    /// returns them (short entry first) so they can be put back.
    fn remove_entries(&mut self, at: EntryRef) -> Result<Vec<(u32, [u8; 32])>> {
        let e = self.read_entry(at.dir, at.index)?.ok_or(Error::Corrupt("missing entry"))?;
        let sum = lfn_checksum(&e);
        let mut run = vec![(at.index, e)];
        let mut i = at.index;
        while i > 0 && run.len() <= usize::from(MAX_LFN_PIECES) {
            match self.read_entry(at.dir, i - 1)? {
                Some(p) if p[0] != 0xE5 && p[0] != 0 && p[11] & 0x3F == ATTR_LFN && p[13] == sum => {
                    i -= 1;
                    run.push((i, p));
                    if p[0] & 0x40 != 0 {
                        break;
                    }
                }
                _ => break,
            }
        }
        for k in 0..run.len() {
            let (idx, mut x) = run[k];
            x[0] = 0xE5;
            if let Err(err) = self.write_entry(at.dir, idx, &x) {
                self.restore(at.dir, &run[..k]);
                return Err(err);
            }
        }
        Ok(run)
    }

    /// Writes saved entries back where they were.
    fn restore(&mut self, dir: u32, saved: &[(u32, [u8; 32])]) {
        for (i, e) in saved {
            let _ = self.write_entry(dir, *i, e);
        }
    }

    fn update_entry(&mut self, n: &Node) -> Result<()> {
        let Some(at) = n.entry else { return Ok(()) };
        let mut e = self.read_entry(at.dir, at.index)?.ok_or(Error::Corrupt("missing entry"))?;
        put16(&mut e, 20, (n.first_cluster >> 16) as u16);
        put16(&mut e, 26, n.first_cluster as u16);
        put32(&mut e, 28, if n.dir { 0 } else { n.size });
        e[11] = n.attributes;
        let (d, t) = time::to_fat(n.written);
        put16(&mut e, 22, t);
        put16(&mut e, 24, d);
        let (cd, ct) = time::to_fat(n.created);
        put16(&mut e, 14, ct);
        put16(&mut e, 16, cd);
        e[13] = crt_tenth(n.created);
        put16(&mut e, 18, time::to_fat(n.accessed).0);
        self.write_entry(at.dir, at.index, &e)
    }

    // ------------------------------------------------------------ files ----

    pub fn create(&mut self, dir: &Node, name: &str, is_dir: bool) -> Result<Node> {
        self.dir_key(dir)?;
        check_name(name)?;
        if self.lookup(dir, name)?.is_some() {
            return Err(Error::AlreadyExists);
        }
        let now = (self.clock)();
        let mut cluster = 0;
        if is_dir {
            cluster = self.alloc_cluster()?;
            let parent = if dir.entry.is_none() { 0 } else { dir.first_cluster };
            let dot = Self::short_entry(b".          ", ATTR_DIRECTORY, cluster, 0, now, 0);
            let dotdot = Self::short_entry(b"..         ", ATTR_DIRECTORY, parent, 0, now, 0);
            if let Err(e) = self.write_entry(cluster, 0, &dot).and_then(|_| self.write_entry(cluster, 1, &dotdot)) {
                let _ = self.free_chain(cluster);
                return Err(e);
            }
        }
        let attr = if is_dir { ATTR_DIRECTORY } else { ATTR_ARCHIVE };
        let template = Self::short_entry(&[b' '; 11], attr, cluster, 0, now, 0);
        let at = match self.add_entries(dir, name, &template) {
            Ok(at) => at,
            Err(e) => {
                if cluster != 0 {
                    let _ = self.free_chain(cluster);
                }
                return Err(e);
            }
        };
        let mut n = self.node_at(at)?;
        n.name = String::from(name);
        Ok(n)
    }

    pub fn read(&mut self, n: &Node, offset: u64, buf: &mut [u8]) -> Result<usize> {
        if n.dir {
            return Err(Error::IsADirectory);
        }
        if offset >= u64::from(n.size) {
            return Ok(0);
        }
        let len = buf.len().min((u64::from(n.size) - offset) as usize);
        self.read_at(n.first_cluster, offset, &mut buf[..len])?;
        Ok(len)
    }

    /// Reads `buf.len()` bytes at `offset` of the chain at `first`; whole
    /// sectors go straight into `buf`, one request per cluster.
    fn read_at(&mut self, first: u32, offset: u64, buf: &mut [u8]) -> Result<()> {
        let cb = u64::from(self.cluster_bytes());
        let ss = self.ss as usize;
        let mut sector: Option<Vec<u8>> = None;
        let mut done = 0;
        while done < buf.len() {
            let pos = offset + done as u64;
            let c = self.cluster_at(first, (pos / cb) as u32)?.ok_or(Error::Corrupt("file shorter than its size"))?;
            let base = self.cluster_lba(c);
            let mut w = pos % cb;
            let end = w + ((cb - w) as usize).min(buf.len() - done) as u64;
            while w < end {
                let lba = base + w / ss as u64;
                let o = (w % ss as u64) as usize;
                if o == 0 && end - w >= ss as u64 {
                    let full = ((end - w) / ss as u64) as usize * ss;
                    self.disk.read(lba, &mut buf[done..done + full])?;
                    done += full;
                    w += full as u64;
                } else {
                    let s = sector.get_or_insert_with(|| vec![0u8; ss]);
                    self.disk.read(lba, s)?;
                    let take = (ss - o).min((end - w) as usize);
                    buf[done..done + take].copy_from_slice(&s[o..o + take]);
                    done += take;
                    w += take as u64;
                }
            }
        }
        Ok(())
    }

    /// Writes `data` at `offset` of the chain at `first` (which must be
    /// long enough).
    fn write_at(&mut self, first: u32, offset: u64, data: &[u8]) -> Result<()> {
        let cb = u64::from(self.cluster_bytes());
        let ss = self.ss as usize;
        let mut sector: Option<Vec<u8>> = None;
        let mut done = 0;
        while done < data.len() {
            let pos = offset + done as u64;
            let c = self.cluster_at(first, (pos / cb) as u32)?.ok_or(Error::Corrupt("file shorter than its size"))?;
            let base = self.cluster_lba(c);
            let mut w = pos % cb;
            let end = w + ((cb - w) as usize).min(data.len() - done) as u64;
            while w < end {
                let lba = base + w / ss as u64;
                let o = (w % ss as u64) as usize;
                if o == 0 && end - w >= ss as u64 {
                    let full = ((end - w) / ss as u64) as usize * ss;
                    self.dw(lba, &data[done..done + full])?;
                    done += full;
                    w += full as u64;
                } else {
                    let mut s = sector.take().unwrap_or_else(|| vec![0u8; ss]);
                    let take = (ss - o).min((end - w) as usize);
                    let r = self.disk.read(lba, &mut s).and_then(|_| {
                        s[o..o + take].copy_from_slice(&data[done..done + take]);
                        self.dw(lba, &s)
                    });
                    sector = Some(s);
                    r?;
                    done += take;
                    w += take as u64;
                }
            }
        }
        Ok(())
    }

    /// Writes zeros over bytes `from..to` of the chain at `first`.
    fn zero_range(&mut self, first: u32, from: u64, to: u64) -> Result<()> {
        let mut pos = from;
        while pos < to {
            let k = ((to - pos) as usize).min(self.zeros.len());
            let z = core::mem::take(&mut self.zeros);
            let r = self.write_at(first, pos, &z[..k]);
            self.zeros = z;
            r?;
            pos += k as u64;
        }
        Ok(())
    }

    /// Makes the chain of `n` long enough for `end` bytes, and zeros the
    /// bytes between the current size and `zero_to` that lie in clusters
    /// the file already had (new clusters are zeroed when taken). Checks
    /// for space first; on failure the chain is as it was.
    fn grow(&mut self, n: &mut Node, end: u64, zero_to: u64) -> Result<()> {
        let cb = u64::from(self.cluster_bytes());
        let (have, last) = self.chain_end(n.first_cluster)?;
        let need = end.div_ceil(cb);
        if need > u64::from(have) {
            let extra = need - u64::from(have);
            if extra > u64::from(self.free) {
                return Err(Error::NoSpace);
            }
            let (mut prev, mut first_new) = (last, 0);
            for _ in 0..extra {
                match self.alloc_cluster() {
                    Ok(c) => {
                        if prev == 0 {
                            n.first_cluster = c;
                        } else {
                            self.set(prev, c);
                        }
                        if first_new == 0 {
                            first_new = c;
                        }
                        prev = c;
                    }
                    Err(e) => {
                        if first_new != 0 {
                            let _ = self.free_chain(first_new);
                        }
                        if last == 0 {
                            n.first_cluster = 0;
                        } else {
                            let eoc = self.eoc();
                            self.set(last, eoc);
                        }
                        return Err(e);
                    }
                }
            }
        }
        let stale_end = zero_to.min(u64::from(have) * cb);
        if stale_end > u64::from(n.size) {
            self.zero_range(n.first_cluster, u64::from(n.size), stale_end)?;
        }
        Ok(())
    }

    /// Writes at `offset`; a gap after the end reads as zeros.
    pub fn write(&mut self, n: &mut Node, offset: u64, data: &[u8]) -> Result<usize> {
        if n.dir {
            return Err(Error::IsADirectory);
        }
        let end = offset.checked_add(data.len() as u64).filter(|&e| e <= u64::from(u32::MAX)).ok_or(Error::TooLarge)?;
        if data.is_empty() {
            return Ok(0);
        }
        let old_first = n.first_cluster;
        // Only a write past the end grows the file (an in-place write must
        // not walk to the chain's end every time).
        if end > u64::from(n.size) {
            self.grow(n, end, offset)?;
        }
        let r = self.write_at(n.first_cluster, offset, data);
        if r.is_ok() {
            n.size = n.size.max(end as u32);
        }
        n.written = (self.clock)();
        n.accessed = n.written;
        n.attributes |= ATTR_ARCHIVE;
        // A new first cluster must reach the entry even if the data did not.
        let u = if r.is_ok() || n.first_cluster != old_first { self.update_entry(n) } else { Ok(()) };
        r?;
        u?;
        Ok(data.len())
    }

    pub fn truncate(&mut self, n: &mut Node, size: u32) -> Result<()> {
        if n.dir {
            return Err(Error::IsADirectory);
        }
        let now = (self.clock)();
        let (old_first, old_size) = (n.first_cluster, n.size);
        if size > n.size {
            self.grow(n, u64::from(size), u64::from(size))?;
        }
        n.size = size;
        n.written = now;
        n.accessed = now;
        n.attributes |= ATTR_ARCHIVE;
        if size >= old_size {
            return self.update_entry(n);
        }
        // Shrinking: the entry first, so it never points at freed clusters.
        let keep = size.div_ceil(self.cluster_bytes());
        if keep == 0 {
            n.first_cluster = 0;
        }
        self.update_entry(n)?;
        if keep == 0 {
            if old_first != 0 {
                self.free_chain(old_first)?;
            }
        } else if let Some(c) = self.cluster_at(old_first, keep - 1)? {
            if let Some(x) = self.next(c)? {
                let eoc = self.eoc();
                self.set(c, eoc);
                self.free_chain(x)?;
            }
        }
        Ok(())
    }

    /// Sets the attributes (read-only, hidden, system, archive) and times
    /// that FAT stores (None keeps a value; the access time keeps only
    /// its date).
    pub fn set_info(&mut self, n: &mut Node, attributes: Option<u8>, created: Option<u64>, accessed: Option<u64>, written: Option<u64>) -> Result<()> {
        if n.entry.is_none() {
            return Ok(()); // the root has no entry to keep them in
        }
        if let Some(a) = attributes {
            let settable = ATTR_READ_ONLY | ATTR_HIDDEN | ATTR_SYSTEM | ATTR_ARCHIVE;
            n.attributes = (n.attributes & !settable) | (a & settable);
        }
        if let Some(t) = created {
            n.created = t;
        }
        if let Some(t) = accessed {
            n.accessed = t;
        }
        if let Some(t) = written {
            n.written = t;
        }
        self.update_entry(n)
    }

    fn dir_empty(&mut self, n: &Node) -> Result<bool> {
        Ok(self.readdir(n, 0)?.is_none())
    }

    pub fn unlink(&mut self, dir: &Node, name: &str) -> Result<()> {
        let n = self.lookup(dir, name)?.ok_or(Error::NotFound)?;
        self.remove(&n)
    }

    /// Deletes the file or empty directory `n` (as found by a lookup or
    /// [`Fat::node_at`]).
    pub fn remove(&mut self, n: &Node) -> Result<()> {
        let at = n.entry.ok_or(Error::AccessDenied)?;
        if n.dir && !self.dir_empty(n)? {
            return Err(Error::DirectoryNotEmpty);
        }
        self.remove_entries(at)?;
        if n.first_cluster != 0 {
            self.free_chain(n.first_cluster)?;
        }
        Ok(())
    }

    /// Renames or moves `from_dir/from` to `to_dir/to`. An existing file
    /// at the target is replaced if `replace` (never a directory). On
    /// failure both names are as they were. Returns the new entry.
    pub fn rename(&mut self, from_dir: &Node, from: &str, to_dir: &Node, to: &str, replace: bool) -> Result<EntryRef> {
        check_name(to)?;
        let to_key = self.dir_key(to_dir)?;
        let n = self.lookup(from_dir, from)?.ok_or(Error::NotFound)?;
        let at = n.entry.ok_or(Error::AccessDenied)?;
        let victim = match self.lookup(to_dir, to)? {
            Some(t) if t.entry == n.entry => None, // the same file: a new spelling
            Some(_) if !replace => return Err(Error::AlreadyExists),
            // Windows never replaces a directory or a read-only file.
            Some(t) if t.dir || t.attributes & ATTR_READ_ONLY != 0 => return Err(Error::AccessDenied),
            other => other,
        };
        if n.dir {
            // Not into itself or below itself.
            let mut d = to_key;
            let mut reached_root = false;
            for _ in 0..MAX_DEPTH {
                if d == n.first_cluster {
                    return Err(Error::InvalidArgument);
                }
                if d == 0 || d == self.root_cluster {
                    reached_root = true;
                    break;
                }
                let e = self.read_entry(d, 1)?.ok_or(Error::Corrupt("missing .."))?;
                d = (u32::from(u16_at(&e, 20)) << 16) | u32::from(u16_at(&e, 26));
            }
            if !reached_root {
                return Err(Error::Corrupt("directory tree too deep"));
            }
        }
        // A directory moving elsewhere needs a new "..": read and check it
        // now, so that nothing can fail once the entries have moved.
        let dotdot = if n.dir && at.dir != to_key {
            let key = self.dir_key(&n)?;
            let mut dd = self.read_entry(key, 1)?.ok_or(Error::Corrupt("missing .."))?;
            if &dd[..11] != b"..         " || dd[11] & ATTR_DIRECTORY == 0 {
                return Err(Error::Corrupt("missing .."));
            }
            let parent = if to_dir.entry.is_none() { 0 } else { to_dir.first_cluster };
            put16(&mut dd, 20, (parent >> 16) as u16);
            put16(&mut dd, 26, parent as u16);
            Some((key, dd))
        } else {
            None
        };
        let src = self.remove_entries(at)?;
        let vic = match &victim {
            Some(t) => match self.remove_entries(t.entry.ok_or(Error::AccessDenied)?) {
                Ok(v) => Some((t.entry.unwrap().dir, v)),
                Err(e) => {
                    self.restore(at.dir, &src);
                    return Err(e);
                }
            },
            None => None,
        };
        let undo = |this: &mut Self| {
            if let Some((d, v)) = &vic {
                this.restore(*d, v);
            }
            this.restore(at.dir, &src);
        };
        let new = match self.add_entries(to_dir, to, &src[0].1) {
            Ok(r) => r,
            Err(e) => {
                undo(self);
                return Err(e);
            }
        };
        if let Some((key, dd)) = &dotdot {
            if let Err(e) = self.write_entry(*key, 1, dd) {
                let _ = self.remove_entries(new);
                undo(self);
                return Err(e);
            }
        }
        // The move is done: nothing below may fail it. A damaged victim
        // chain only leaks clusters.
        if let Some(t) = &victim {
            if t.first_cluster != 0 {
                let _ = self.free_chain(t.first_cluster);
            }
        }
        Ok(new)
    }

    /// Resolves a `/`-separated path from the root.
    pub fn resolve(&mut self, path: &str) -> Result<Node> {
        let mut n = self.root();
        for part in path.split(['/', '\\']).filter(|p| !p.is_empty()) {
            n = self.lookup(&n, part)?.ok_or(Error::NotFound)?;
        }
        Ok(n)
    }

    /// Creates every missing directory of `path` and returns the last.
    pub fn create_dirs(&mut self, path: &str) -> Result<Node> {
        let mut n = self.root();
        for part in path.split(['/', '\\']).filter(|p| !p.is_empty()) {
            n = match self.lookup(&n, part)? {
                Some(x) if x.dir => x,
                Some(_) => return Err(Error::NotADirectory),
                None => self.create(&n, part, true)?,
            };
        }
        Ok(n)
    }

    /// Writes a whole file at `path` (replacing it), creating directories.
    pub fn put_file(&mut self, path: &str, data: &[u8]) -> Result<()> {
        let p = path.trim_start_matches(['/', '\\']);
        let (dir, name) = p.rsplit_once(['/', '\\']).unwrap_or(("", p));
        let d = self.create_dirs(dir)?;
        if self.lookup(&d, name)?.is_some() {
            self.unlink(&d, name)?;
        }
        let mut f = self.create(&d, name, false)?;
        if let Err(e) = self.write(&mut f, 0, data) {
            let _ = self.remove(&f);
            return Err(e);
        }
        Ok(())
    }

    // ------------------------------------------------------------ format ----

    /// Formats `disk` as FAT32 (or FAT16 when it is too small for FAT32's
    /// minimum cluster count) and mounts it.
    pub fn format(mut disk: D, label: &str, volume_id: u32, clock: fn() -> u64) -> Result<Self> {
        let ss = disk.sector_size();
        let total = u32::try_from(disk.sectors()).map_err(|_| Error::TooLarge)?;
        let bytes = u64::from(total) * u64::from(ss);
        // Cluster size by volume size, as Windows formats them.
        let mut spc = match bytes {
            0..=0x1040_0000 => 1,          // up to 260 MiB: 512 B clusters
            ..=0x2_0000_0000 => 4096 / ss, // up to 8 GiB: 4 KiB
            ..=0x4_0000_0000 => 8192 / ss,
            ..=0x8_0000_0000 => 16384 / ss,
            _ => 32768 / ss,
        }
        .max(1);
        let fat32 = |spc: u32| {
            let reserved = 32u32;
            let mut fat = 1u32;
            loop {
                let clusters = (total.saturating_sub(reserved + 2 * fat)) / spc;
                let need = ((clusters + 2) * 4).div_ceil(ss);
                if need <= fat {
                    return (reserved, fat, clusters);
                }
                fat = need;
            }
        };
        let (mut reserved, mut fat_sectors, clusters) = fat32(spc);
        let mut kind = FatType::Fat32;
        let mut root_entries = 0u32;
        if clusters < 65525 {
            // Too small for FAT32: FAT16 with 512 root entries.
            kind = FatType::Fat16;
            root_entries = 512;
            reserved = 1;
            spc = 1;
            loop {
                let root = (root_entries * 32).div_ceil(ss);
                let mut fat = 1u32;
                let clusters = loop {
                    let c = total.saturating_sub(reserved + 2 * fat + root) / spc;
                    let need = ((c + 2) * 2).div_ceil(ss);
                    if need <= fat {
                        break c;
                    }
                    fat = need;
                };
                fat_sectors = fat;
                if clusters < 65525 || spc >= 128 {
                    if clusters < 4085 {
                        return Err(Error::NoSpace);
                    }
                    break;
                }
                spc *= 2;
            }
        }
        let mut b = vec![0u8; ss as usize];
        b[0..3].copy_from_slice(&[0xEB, 0x58, 0x90]);
        b[3..11].copy_from_slice(b"OPOS    ");
        put16(&mut b, 11, ss as u16);
        b[13] = spc as u8;
        put16(&mut b, 14, reserved as u16);
        b[16] = 2;
        put16(&mut b, 17, root_entries as u16);
        if total < 65536 && kind == FatType::Fat16 {
            put16(&mut b, 19, total as u16);
        } else {
            put32(&mut b, 32, total);
        }
        b[21] = 0xF8;
        put16(&mut b, 24, 63);
        put16(&mut b, 26, 255);
        let mut lbl = [b' '; 11];
        for (i, c) in label.bytes().take(11).enumerate() {
            lbl[i] = c.to_ascii_uppercase();
        }
        if kind == FatType::Fat32 {
            put32(&mut b, 36, fat_sectors);
            put32(&mut b, 44, 2);
            put16(&mut b, 48, 1);
            put16(&mut b, 50, 6);
            b[64] = 0x80;
            b[66] = 0x29;
            put32(&mut b, 67, volume_id);
            b[71..82].copy_from_slice(&lbl);
            b[82..90].copy_from_slice(b"FAT32   ");
        } else {
            put16(&mut b, 22, fat_sectors as u16);
            b[36] = 0x80;
            b[38] = 0x29;
            put32(&mut b, 39, volume_id);
            b[43..54].copy_from_slice(&lbl);
            b[54..62].copy_from_slice(b"FAT16   ");
        }
        b[510] = 0x55;
        b[511] = 0xAA;
        disk.write(0, &b)?;
        let zero = vec![0u8; ss as usize];
        if kind == FatType::Fat32 {
            disk.write(6, &b)?;
            let mut fsinfo = vec![0u8; ss as usize];
            put32(&mut fsinfo, 0, 0x4161_5252);
            put32(&mut fsinfo, 484, 0x6141_7272);
            put32(&mut fsinfo, 488, 0xFFFF_FFFF);
            put32(&mut fsinfo, 492, 3);
            put32(&mut fsinfo, 508, 0xAA55_0000);
            disk.write(1, &fsinfo)?;
            disk.write(7, &fsinfo)?;
        }
        // Clear the FATs and the root directory (region or cluster 2).
        let root_sectors = (root_entries * 32).div_ceil(ss);
        let clear_end = reserved + 2 * fat_sectors + root_sectors + if kind == FatType::Fat32 { spc } else { 0 };
        for s in reserved..clear_end {
            disk.write(u64::from(s), &zero)?;
        }
        // FAT[0] = media, FAT[1] = end of chain, FAT[2] = the FAT32 root.
        let mut f = vec![0u8; ss as usize];
        match kind {
            FatType::Fat32 => {
                put32(&mut f, 0, 0x0FFF_FFF8);
                put32(&mut f, 4, 0x0FFF_FFFF);
                put32(&mut f, 8, 0x0FFF_FFFF);
            }
            _ => {
                put16(&mut f, 0, 0xFFF8);
                put16(&mut f, 2, 0xFFFF);
            }
        }
        disk.write(u64::from(reserved), &f)?;
        disk.write(u64::from(reserved + fat_sectors), &f)?;
        disk.flush()?;
        let mut fs = Self::mount(disk, clock)?;
        // The volume label as a root entry, as Windows writes it.
        let root = fs.root();
        let key = fs.dir_key(&root)?;
        let mut e = Self::short_entry(&lbl, ATTR_VOLUME, 0, 0, clock(), 0);
        e[12] = 0;
        fs.write_entry(key, 0, &e)?;
        fs.flush()?;
        Ok(fs)
    }
}
