//! OpFS on-disk structures and their encoding.
//!
//! All integers are little-endian. Every structure ends with a CRC-32C of
//! its other bytes, so damage is detected rather than trusted.
//!
//! Disks write 512-byte sectors atomically but not whole blocks, so the
//! superblock keeps all its fields and a second CRC-32C of them in its
//! first sector: a write torn between sectors still leaves a valid old or
//! new superblock. Blocks written before that CRC existed are accepted
//! through the whole-block seal.

use super::ROOT;
use super::journal::MIN_BLOCKS;
use crate::crc::crc32c;
use crate::{Error, Result};

pub const BLOCK: usize = 4096;
pub const MAGIC: &[u8; 8] = b"OPOSFS01";
pub const VERSION: u32 = 1;
pub const INODE_SIZE: usize = 256;
pub const INODES_PER_BLOCK: u32 = (BLOCK / INODE_SIZE) as u32;
pub const BITS_PER_BLOCK: u64 = (BLOCK * 8) as u64;
/// Extents held in the inode itself.
pub const INLINE_EXTENTS: usize = 10;
/// Extents per extent block.
pub const EXTENTS_PER_BLOCK: usize = (BLOCK - 16) / 16;
pub const EXTENT_MAGIC: &[u8; 4] = b"OEXT";
/// Largest size an inode may record (2^32 blocks).
pub const MAX_SIZE: u64 = (1u64 << 32) * BLOCK as u64;
/// Offset of the superblock's first-sector CRC (of the bytes before it).
const SB_SECTOR_CRC: usize = 176;

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn put64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

/// Seals a structure of `len` bytes: CRC-32C of everything before the last
/// four bytes, stored in them.
pub fn seal(b: &mut [u8]) {
    let n = b.len();
    let c = crc32c(&b[..n - 4]);
    put32(b, n - 4, c);
}

pub fn sealed(b: &[u8]) -> bool {
    let n = b.len();
    crc32c(&b[..n - 4]) == u32_at(b, n - 4)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Super {
    pub blocks: u64,
    pub inodes: u32,
    pub free_inodes: u32,
    pub free_blocks: u64,
    pub journal_start: u64,
    pub journal_blocks: u64,
    pub block_bitmap: u64,
    pub block_bitmap_blocks: u64,
    pub inode_bitmap: u64,
    pub inode_bitmap_blocks: u64,
    pub inode_table: u64,
    pub inode_table_blocks: u64,
    pub data_start: u64,
    pub orphans: u32,
    pub mounts: u32,
    pub uuid: [u8; 16],
    pub label: [u8; 32],
    pub created: u64,
}

impl Super {
    pub fn encode(&self, b: &mut [u8]) {
        b[..BLOCK].fill(0);
        b[0..8].copy_from_slice(MAGIC);
        put32(b, 8, VERSION);
        put32(b, 12, BLOCK as u32);
        put64(b, 16, self.blocks);
        put32(b, 24, self.inodes);
        put32(b, 28, self.free_inodes);
        put64(b, 32, self.free_blocks);
        put64(b, 40, self.journal_start);
        put64(b, 48, self.journal_blocks);
        put64(b, 56, self.block_bitmap);
        put64(b, 64, self.block_bitmap_blocks);
        put64(b, 72, self.inode_bitmap);
        put64(b, 80, self.inode_bitmap_blocks);
        put64(b, 88, self.inode_table);
        put64(b, 96, self.inode_table_blocks);
        put64(b, 104, self.data_start);
        put32(b, 112, self.orphans);
        put32(b, 116, self.mounts);
        b[120..136].copy_from_slice(&self.uuid);
        b[136..168].copy_from_slice(&self.label);
        put64(b, 168, self.created);
        let c = crc32c(&b[..SB_SECTOR_CRC]);
        put32(b, SB_SECTOR_CRC, c);
        seal(&mut b[..BLOCK]);
    }

    /// True if `b` is a superblock written before the first-sector CRC
    /// existed (only its whole-block seal vouches for it).
    pub fn is_legacy(b: &[u8]) -> bool {
        u32_at(b, SB_SECTOR_CRC) != crc32c(&b[..SB_SECTOR_CRC])
    }

    /// Decodes a superblock and checks all of it ([`validate`](Super::validate)).
    pub fn decode(b: &[u8]) -> Result<Super> {
        let s = Self::decode_layout(b)?;
        s.validate()?;
        Ok(s)
    }

    /// Decodes a superblock, checking only its layout: the free counts and
    /// the orphan list head may be impossible (mounting counts them again).
    pub fn decode_layout(b: &[u8]) -> Result<Super> {
        if b.len() < BLOCK || &b[0..8] != MAGIC {
            return Err(Error::Corrupt("not an OpFS volume"));
        }
        // Either check will do: every field lives in the first sector.
        if Self::is_legacy(b) && !sealed(&b[..BLOCK]) {
            return Err(Error::Corrupt("superblock checksum"));
        }
        if u32_at(b, 8) != VERSION || u32_at(b, 12) != BLOCK as u32 {
            return Err(Error::Unsupported);
        }
        let s = Super {
            blocks: u64_at(b, 16),
            inodes: u32_at(b, 24),
            free_inodes: u32_at(b, 28),
            free_blocks: u64_at(b, 32),
            journal_start: u64_at(b, 40),
            journal_blocks: u64_at(b, 48),
            block_bitmap: u64_at(b, 56),
            block_bitmap_blocks: u64_at(b, 64),
            inode_bitmap: u64_at(b, 72),
            inode_bitmap_blocks: u64_at(b, 80),
            inode_table: u64_at(b, 88),
            inode_table_blocks: u64_at(b, 96),
            data_start: u64_at(b, 104),
            orphans: u32_at(b, 112),
            mounts: u32_at(b, 116),
            uuid: b[120..136].try_into().unwrap(),
            label: b[136..168].try_into().unwrap(),
            created: u64_at(b, 168),
        };
        s.validate_layout()?;
        Ok(s)
    }

    /// Checks the layout ([`validate_layout`](Super::validate_layout)) and
    /// that the counters are possible ([`counters_valid`](Super::counters_valid)).
    pub fn validate(&self) -> Result<()> {
        self.validate_layout()?;
        if self.counters_valid() { Ok(()) } else { Err(Error::Corrupt("superblock counters")) }
    }

    /// Data blocks: everything from `data_start` but the backup superblock.
    /// Only for a superblock whose layout is valid.
    pub fn data_blocks(&self) -> u64 {
        self.blocks - self.data_start - 1
    }

    /// True if the free counts and the orphan list head are possible for
    /// this (valid) layout: inode 0 is never used and the root always is,
    /// and the backup superblock takes the last block.
    pub fn counters_valid(&self) -> bool {
        self.free_blocks <= self.data_blocks() && self.free_inodes <= self.inodes - 2 && self.orphan_link_valid(self.orphans)
    }

    /// True if `ino` may be an orphan list link: 0 (the end) or an inode
    /// after the root.
    pub fn orphan_link_valid(&self, ino: u32) -> bool {
        ino == 0 || (ino > ROOT && ino < self.inodes)
    }

    /// Checks that the regions are in order and inside the volume. Nothing
    /// here may overflow: the values come from the disk.
    pub fn validate_layout(&self) -> Result<()> {
        let ok = (|| {
            let block_bitmap = self.journal_start.checked_add(self.journal_blocks)?;
            let inode_bitmap = self.block_bitmap.checked_add(self.block_bitmap_blocks)?;
            let inode_table = self.inode_bitmap.checked_add(self.inode_bitmap_blocks)?;
            let data_start = self.inode_table.checked_add(self.inode_table_blocks)?;
            // Data blocks: the backup superblock takes the last block.
            let data_blocks = self.blocks.checked_sub(self.data_start)?.checked_sub(1)?;
            Some(
                self.journal_start == 1
                    && self.journal_blocks >= MIN_BLOCKS
                    && self.block_bitmap == block_bitmap
                    && self.block_bitmap_blocks == self.blocks.div_ceil(BITS_PER_BLOCK)
                    && self.inode_bitmap == inode_bitmap
                    && self.inode_bitmap_blocks == u64::from(self.inodes).div_ceil(BITS_PER_BLOCK)
                    && self.inode_table == inode_table
                    && self.inode_table_blocks == u64::from(self.inodes).div_ceil(u64::from(INODES_PER_BLOCK))
                    && self.data_start == data_start
                    && data_blocks >= 1
                    && self.inodes >= INODES_PER_BLOCK,
            )
        })()
        .unwrap_or(false);
        if ok { Ok(()) } else { Err(Error::Corrupt("superblock layout")) }
    }

    /// True if both describe the same volume (everything but the counters,
    /// which every transaction may change).
    pub fn same_layout(&self, o: &Super) -> bool {
        self.blocks == o.blocks
            && self.inodes == o.inodes
            && self.journal_start == o.journal_start
            && self.journal_blocks == o.journal_blocks
            && self.block_bitmap == o.block_bitmap
            && self.block_bitmap_blocks == o.block_bitmap_blocks
            && self.inode_bitmap == o.inode_bitmap
            && self.inode_bitmap_blocks == o.inode_bitmap_blocks
            && self.inode_table == o.inode_table
            && self.inode_table_blocks == o.inode_table_blocks
            && self.data_start == o.data_start
            && self.uuid == o.uuid
    }

    pub fn label(&self) -> &str {
        let n = self.label.iter().position(|&c| c == 0).unwrap_or(32);
        core::str::from_utf8(&self.label[..n]).unwrap_or("")
    }
}

pub const KIND_FREE: u16 = 0;
pub const KIND_FILE: u16 = 1;
pub const KIND_DIR: u16 = 2;

/// A run of `len` blocks: logical blocks `logical..` of a file at physical
/// blocks `physical..`. In an inode with depth 1 the same record names an
/// extent block: `logical` is the first logical block it maps and `len` the
/// number of extents in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Extent {
    pub logical: u32,
    pub len: u32,
    pub physical: u64,
}

impl Extent {
    pub fn end(&self) -> u64 {
        u64::from(self.logical) + u64::from(self.len)
    }

    fn encode(&self, b: &mut [u8]) {
        put32(b, 0, self.logical);
        put32(b, 4, self.len);
        put64(b, 8, self.physical);
    }

    fn decode(b: &[u8]) -> Extent {
        Extent { logical: u32_at(b, 0), len: u32_at(b, 4), physical: u64_at(b, 8) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inode {
    pub kind: u16,
    pub flags: u16,
    pub links: u16,
    pub size: u64,
    pub attributes: u32,
    pub generation: u32,
    pub created: u64,
    pub accessed: u64,
    pub written: u64,
    pub changed: u64,
    /// 0: `entries` are the file's extents. 1: they name extent blocks.
    pub depth: u16,
    pub count: u16,
    pub next_orphan: u32,
    /// Blocks owned: data blocks plus extent blocks.
    pub blocks: u64,
    /// The directory that contains this one (directories only).
    pub parent: u32,
    pub entries: [Extent; INLINE_EXTENTS],
}

impl Inode {
    pub fn new(kind: u16, now: u64) -> Inode {
        Inode {
            kind,
            flags: 0,
            links: 1,
            size: 0,
            attributes: 0,
            generation: 0,
            created: now,
            accessed: now,
            written: now,
            changed: now,
            depth: 0,
            count: 0,
            next_orphan: 0,
            blocks: 0,
            parent: 0,
            entries: [Extent::default(); INLINE_EXTENTS],
        }
    }

    pub fn encode(&self, b: &mut [u8]) {
        b[..INODE_SIZE].fill(0);
        put16(b, 0, self.kind);
        put16(b, 2, self.flags);
        put16(b, 4, self.links);
        put64(b, 8, self.size);
        put32(b, 16, self.attributes);
        put32(b, 20, self.generation);
        put64(b, 24, self.created);
        put64(b, 32, self.accessed);
        put64(b, 40, self.written);
        put64(b, 48, self.changed);
        put16(b, 56, self.depth);
        put16(b, 58, self.count);
        put32(b, 60, self.next_orphan);
        put64(b, 64, self.blocks);
        put32(b, 72, self.parent);
        for (i, e) in self.entries.iter().enumerate() {
            e.encode(&mut b[80 + 16 * i..96 + 16 * i]);
        }
        seal(&mut b[..INODE_SIZE]);
    }

    pub fn decode(b: &[u8]) -> Result<Inode> {
        if !sealed(&b[..INODE_SIZE]) {
            return Err(Error::Corrupt("inode checksum"));
        }
        let mut entries = [Extent::default(); INLINE_EXTENTS];
        for (i, e) in entries.iter_mut().enumerate() {
            *e = Extent::decode(&b[80 + 16 * i..96 + 16 * i]);
        }
        let n = Inode {
            kind: u16_at(b, 0),
            flags: u16_at(b, 2),
            links: u16_at(b, 4),
            size: u64_at(b, 8),
            attributes: u32_at(b, 16),
            generation: u32_at(b, 20),
            created: u64_at(b, 24),
            accessed: u64_at(b, 32),
            written: u64_at(b, 40),
            changed: u64_at(b, 48),
            depth: u16_at(b, 56),
            count: u16_at(b, 58),
            next_orphan: u32_at(b, 60),
            blocks: u64_at(b, 64),
            parent: u32_at(b, 72),
            entries,
        };
        if !matches!(n.kind, KIND_FILE | KIND_DIR) || n.depth > 1 || usize::from(n.count) > INLINE_EXTENTS || n.size > MAX_SIZE {
            return Err(Error::Corrupt("inode fields"));
        }
        Ok(n)
    }
}

/// Encodes an extent block owned by inode `owner`.
pub fn encode_extent_block(b: &mut [u8], owner: u32, extents: &[Extent]) {
    assert!(extents.len() <= EXTENTS_PER_BLOCK);
    b[..BLOCK].fill(0);
    b[0..4].copy_from_slice(EXTENT_MAGIC);
    put16(b, 4, extents.len() as u16);
    put32(b, 8, owner);
    for (i, e) in extents.iter().enumerate() {
        e.encode(&mut b[16 + 16 * i..32 + 16 * i]);
    }
    // The checksum lives in bytes 12..16 here (the extents fill the block).
    let c = crate::crc::crc32c_parts(&[&b[0..12], &b[16..BLOCK]]);
    put32(b, 12, c);
}

/// Decodes an extent block, checking its magic, owner and checksum.
pub fn decode_extent_block(b: &[u8], owner: u32) -> Result<alloc::vec::Vec<Extent>> {
    let c = crate::crc::crc32c_parts(&[&b[0..12], &b[16..BLOCK]]);
    if &b[0..4] != EXTENT_MAGIC || u32_at(b, 12) != c || u32_at(b, 8) != owner {
        return Err(Error::Corrupt("extent block"));
    }
    let n = usize::from(u16_at(b, 4));
    if n > EXTENTS_PER_BLOCK {
        return Err(Error::Corrupt("extent block count"));
    }
    Ok((0..n).map(|i| Extent::decode(&b[16 + 16 * i..32 + 16 * i])).collect())
}

/// A directory entry header: inode, record length, name length, kind.
pub const DIRENT_HEADER: usize = 8;

pub fn dirent_size(name_len: usize) -> usize {
    (DIRENT_HEADER + name_len).next_multiple_of(8)
}

pub fn read_dirent(b: &[u8], o: usize) -> (u32, usize, usize, u8) {
    (u32_at(b, o), usize::from(u16_at(b, o + 4)), usize::from(b[o + 6]), b[o + 7])
}

pub fn write_dirent(b: &mut [u8], o: usize, ino: u32, rec_len: usize, name: &[u8], kind: u8) {
    put32(b, o, ino);
    put16(b, o + 4, rec_len as u16);
    b[o + 6] = name.len() as u8;
    b[o + 7] = kind;
    b[o + 8..o + 8 + name.len()].copy_from_slice(name);
}

pub fn set_dirent_ino(b: &mut [u8], o: usize, ino: u32) {
    put32(b, o, ino);
}

pub fn set_dirent_len(b: &mut [u8], o: usize, rec_len: usize) {
    put16(b, o + 4, rec_len as u16);
}
