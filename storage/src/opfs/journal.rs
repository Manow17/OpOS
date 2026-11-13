//! The OpFS journal: physical block logging of metadata.
//!
//! The journal is a circular area. Its first block is the journal
//! superblock: where replay starts (`start`) and which sequence number it
//! expects there (`seq`). A transaction is
//!
//! ```text
//! descriptor (seq, n, target block of each image) | n block images | commit (seq, n, CRC-32C)
//! ```
//!
//! and a commit is, in order (ordered mode):
//!
//! 1. file data written in place;
//! 2. descriptor and images written to the journal; flush;
//! 3. commit block written; flush (the transaction is now durable, and the
//!    next one goes after it);
//! 4. images written to their home locations; flush;
//! 5. journal superblock moved past the transaction (no flush needed: a
//!    stale start only makes recovery replay a transaction again, which is
//!    idempotent).
//!
//! If any step fails, the caller must stop writing to the volume until it
//! is mounted again (see `Opfs::commit`): blocks that did not reach home
//! stay pinned in the cache, and recovery replays the transaction from the
//! unchanged journal superblock.
//!
//! Recovery replays committed transactions from `start` in sequence order
//! and stops at the first one that is missing, out of sequence or fails its
//! checksum. An image whose first bytes look like a journal block's magic is
//! stored with them scrambled ("escaped"), so file names inside directory
//! blocks can never pass as journal blocks.
//!
//! The journal superblock keeps its fields and their CRC-32C in its first
//! 512 bytes (disks write sectors, not blocks, atomically), so a torn write
//! leaves the old or the new superblock, both valid. The whole-block seal is
//! kept too, for older readers (it is the same in every current-form block:
//! a CRC-32C over data, its own CRC and zeros is a constant). A block that
//! has only the seal (written before the first-sector CRC existed) is
//! accepted and rewritten in the current form, its first sector alone first.
//!
//! The journal holds at least twice the largest transaction, so the
//! transaction being written can never overwrite one that a stale start
//! would still replay.

use super::cache::{self, Cache, State};
use super::layout::{BLOCK, seal, sealed};
use crate::crc::{crc32c, crc32c_parts};
use crate::{Disk, Error, Result};
use alloc::vec;
use alloc::vec::Vec;

const JSB_MAGIC: &[u8; 8] = b"OPOSJRNL";
const DESC_MAGIC: &[u8; 8] = b"OPOSJDSC";
const COMMIT_MAGIC: &[u8; 8] = b"OPOSJCMT";
/// Offset of the journal superblock's first-sector CRC (of bytes 0..24).
const JSB_CRC: usize = 24;
/// Images whose first five bytes are this get their first eight bytes
/// XORed with [`ESCAPE_KEY`] in the journal.
const MAGIC_PREFIX: &[u8; 5] = b"OPOSJ";
const ESCAPE_KEY: u64 = 0xA5A5_A5A5_A5A5_A5A5;
const ESCAPED: u64 = 1 << 63;

/// Images per transaction (one descriptor block's worth).
pub const MAX_TXN: usize = (BLOCK - 24 - 4) / 8;
/// Smallest journal: two maximal transactions plus the superblock.
pub const MIN_BLOCKS: u64 = 2 * (MAX_TXN as u64 + 2) + 1;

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

/// A zeroed block, or NoMemory.
fn block_buf() -> Result<Vec<u8>> {
    let mut v = Vec::new();
    v.try_reserve_exact(BLOCK).map_err(|_| Error::NoMemory)?;
    v.resize(BLOCK, 0);
    Ok(v)
}

pub struct Journal {
    /// First block of the journal area (its superblock).
    pub area: u64,
    pub blocks: u64,
    /// Where the next transaction goes (relative to `area`).
    pub head: u64,
    /// Sequence number of the next transaction.
    pub seq: u64,
    pub commits: u64,
}

impl Journal {
    fn next(&self, p: u64) -> u64 {
        if p + 1 >= self.blocks { 1 } else { p + 1 }
    }

    fn at(&self, p: u64) -> u64 {
        self.area + p
    }

    /// Writes the journal superblock: replay starts at `head` with `seq`.
    ///
    /// `over_legacy`: the block on disk has only the whole-block seal. Its
    /// first sector is then replaced (and flushed) on its own first, so no
    /// torn write can combine an old first sector with a new seal.
    fn write_super<D: Disk>(&self, disk: &mut D, over_legacy: bool) -> Result<()> {
        let mut b = vec![0u8; BLOCK];
        b[0..8].copy_from_slice(JSB_MAGIC);
        b[8..16].copy_from_slice(&self.seq.to_le_bytes());
        b[16..24].copy_from_slice(&self.head.to_le_bytes());
        let c = crc32c(&b[..JSB_CRC]);
        b[JSB_CRC..JSB_CRC + 4].copy_from_slice(&c.to_le_bytes());
        seal(&mut b);
        let ss = disk.sector_size() as usize;
        if over_legacy && ss < BLOCK {
            disk.write(self.area * cache::sectors_per_block(disk), &b[..ss])?;
            disk.flush()?;
        }
        cache::write_block(disk, self.area, &b)
    }

    /// Initialises an empty journal (mkfs). `seq` should differ from any
    /// sequence an earlier volume on the same disk used.
    pub fn format<D: Disk>(disk: &mut D, area: u64, blocks: u64, seq: u64) -> Result<()> {
        let j = Journal { area, blocks, head: 1, seq, commits: 0 };
        // A stale descriptor in the first slot must never pass for the new
        // journal's first transaction.
        cache::write_block(disk, j.at(1), &vec![0u8; BLOCK])?;
        j.write_super(disk, false)
    }

    /// Replays every committed transaction and returns the journal ready for
    /// new ones, plus the number of transactions replayed. Images may only
    /// go to blocks below `limit` (the volume's size).
    pub fn recover<D: Disk>(disk: &mut D, area: u64, blocks: u64, limit: u64) -> Result<(Journal, u64)> {
        let mut b = vec![0u8; BLOCK];
        cache::read_block(disk, area, &mut b)?;
        if &b[0..8] != JSB_MAGIC {
            return Err(Error::Corrupt("journal superblock"));
        }
        let legacy = u32_at(&b, JSB_CRC) != crc32c(&b[..JSB_CRC]);
        if legacy && !sealed(&b) {
            return Err(Error::Corrupt("journal superblock"));
        }
        let mut j = Journal { area, blocks, head: u64_at(&b, 16), seq: u64_at(&b, 8), commits: 0 };
        if j.head == 0 || j.head >= blocks {
            return Err(Error::Corrupt("journal start"));
        }
        let mut replayed = 0;
        let mut desc = vec![0u8; BLOCK];
        // Each round consumes at least two journal blocks, so a journal can
        // hold no more transactions than this.
        for _ in 0..blocks {
            cache::read_block(disk, j.at(j.head), &mut desc)?;
            if &desc[0..8] != DESC_MAGIC || !sealed(&desc) || u64_at(&desc, 8) != j.seq {
                break;
            }
            let n = u32_at(&desc, 16) as usize;
            if n == 0 || n > MAX_TXN || (0..n).any(|i| u64_at(&desc, 24 + 8 * i) & !ESCAPED >= limit) {
                break;
            }
            let mut images = Vec::new();
            images.try_reserve_exact(n).map_err(|_| Error::NoMemory)?;
            let mut p = j.head;
            for _ in 0..n {
                p = j.next(p);
                let mut img = block_buf()?;
                cache::read_block(disk, j.at(p), &mut img)?;
                images.push(img);
            }
            p = j.next(p);
            let mut commit = vec![0u8; BLOCK];
            cache::read_block(disk, j.at(p), &mut commit)?;
            let mut parts: Vec<&[u8]> = vec![&desc];
            parts.extend(images.iter().map(|i| &i[..]));
            let ok = &commit[0..8] == COMMIT_MAGIC
                && sealed(&commit)
                && u64_at(&commit, 8) == j.seq
                && u32_at(&commit, 16) as usize == n
                && u32_at(&commit, 20) == crc32c_parts(&parts);
            if !ok {
                break;
            }
            for (i, img) in images.iter_mut().enumerate() {
                let t = u64_at(&desc, 24 + 8 * i);
                if t & ESCAPED != 0 {
                    let v = u64_at(img, 0) ^ ESCAPE_KEY;
                    img[0..8].copy_from_slice(&v.to_le_bytes());
                }
                cache::write_block(disk, t & !ESCAPED, img)?;
            }
            j.head = j.next(p);
            j.seq = j.seq.wrapping_add(1);
            replayed += 1;
        }
        if replayed > 0 || legacy {
            disk.flush()?;
            j.write_super(disk, legacy)?;
            disk.flush()?;
        }
        Ok((j, replayed))
    }

    /// Commits every pinned metadata block in `cache` (see the module
    /// documentation for the protocol). Returns the number of images.
    pub fn commit<D: Disk>(&mut self, disk: &mut D, cache: &mut Cache) -> Result<usize> {
        cache.write_data(disk)?;
        let metas = cache.blocks_in(State::Meta);
        if metas.is_empty() {
            disk.flush()?;
            return Ok(0);
        }
        if metas.len() > MAX_TXN {
            return Err(Error::Corrupt("transaction too large"));
        }
        let mut desc = vec![0u8; BLOCK];
        desc[0..8].copy_from_slice(DESC_MAGIC);
        desc[8..16].copy_from_slice(&self.seq.to_le_bytes());
        desc[16..20].copy_from_slice(&(metas.len() as u32).to_le_bytes());
        let mut images = Vec::new();
        images.try_reserve_exact(metas.len()).map_err(|_| Error::NoMemory)?;
        for (i, &b) in metas.iter().enumerate() {
            let mut img = block_buf()?;
            img.copy_from_slice(&cache.contents(b).ok_or(Error::Io)?[..BLOCK]);
            let mut target = b;
            if &img[0..5] == MAGIC_PREFIX {
                let v = u64_at(&img, 0) ^ ESCAPE_KEY;
                img[0..8].copy_from_slice(&v.to_le_bytes());
                target |= ESCAPED;
            }
            desc[24 + 8 * i..32 + 8 * i].copy_from_slice(&target.to_le_bytes());
            images.push(img);
        }
        seal(&mut desc);
        let start = self.head;
        let mut p = start;
        cache::write_block(disk, self.at(p), &desc)?;
        for img in &images {
            p = self.next(p);
            cache::write_block(disk, self.at(p), img)?;
        }
        disk.flush()?;

        let mut parts: Vec<&[u8]> = vec![&desc];
        parts.extend(images.iter().map(|i| &i[..]));
        let mut commit = vec![0u8; BLOCK];
        commit[0..8].copy_from_slice(COMMIT_MAGIC);
        commit[8..16].copy_from_slice(&self.seq.to_le_bytes());
        commit[16..20].copy_from_slice(&(metas.len() as u32).to_le_bytes());
        commit[20..24].copy_from_slice(&crc32c_parts(&parts).to_le_bytes());
        seal(&mut commit);
        p = self.next(p);
        cache::write_block(disk, self.at(p), &commit)?;
        disk.flush()?;

        // Durable: recovery would replay it, so nothing may be written over
        // it, whatever happens below.
        self.head = self.next(p);
        self.seq = self.seq.wrapping_add(1);
        self.commits += 1;
        for &b in &metas {
            cache::write_block(disk, b, cache.contents(b).ok_or(Error::Io)?)?;
        }
        disk.flush()?;
        // Home and durable: only now may the cache drop them.
        for &b in &metas {
            cache.mark_clean(b);
        }
        self.write_super(disk, false)?;
        Ok(metas.len())
    }
}
