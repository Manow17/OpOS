//! OpFS: OpOS's own journaling file system.
//!
//! Layout (4 KiB blocks):
//!
//! ```text
//! 0          superblock
//! 1..        journal (its first block is the journal superblock)
//!            block bitmap, inode bitmap, inode table (256-byte inodes)
//! data_start file data, directory blocks, extent blocks
//! last       backup superblock (journaled with the primary)
//! ```
//!
//! * Files map logical blocks to disk blocks with extents: ten in the inode,
//!   or ten extent blocks of 255 extents each.
//! * Directories hold variable-length entries. Names are UTF-8, compared
//!   case-insensitively and stored as given (like NTFS).
//! * Metadata (superblock, bitmaps, inodes, directories, extent blocks) is
//!   journaled; file data is written in place before the metadata that
//!   points to it commits ("ordered" mode). See [`journal`].
//! * Blocks freed in the running transaction are not reused until it has
//!   committed, so a crash can never leave one file pointing at another's
//!   new data.
//! * An inode whose last name is removed while it is open, or whose
//!   deletion takes several transactions, is kept on the orphan list until
//!   it is gone; mounting finishes any deletion a crash interrupted.
//! * Operations run in steps, each bounded by the metadata blocks it may
//!   change. A step that fails is undone (the cache keeps an undo log), so
//!   no later commit makes half of it durable; errors a caller can provoke
//!   (no space, a bad name) are found before anything changes. When a
//!   large write or truncate fails after one of its steps completed, the
//!   volume goes read-only rather than keep the operation half done (a
//!   write too fragmented to map, TooLarge, keeps its completed part).
//! * The free counts and the orphan list head never take a value the
//!   superblock check refuses; mounting counts them again if a damaged
//!   volume has one.
//! * A commit that fails makes the volume read-only: every later change
//!   returns [`Error::ReadOnly`] until it is mounted again, and mounting
//!   replays whatever had reached the journal.
//! * Everything read from the disk is checked before it is used: a damaged
//!   or crafted volume gives [`Error::Corrupt`], never a panic, a huge
//!   allocation or an endless loop.
//!
//! [`Opfs`] is single-threaded (`&mut self`); the kernel puts each volume
//! behind a lock.

pub mod cache;
mod fsck;
pub mod journal;
pub mod layout;

use crate::crc::crc32c;
use crate::{Disk, Error, Result};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use cache::{Cache, State};
use journal::Journal;
use layout::*;

pub use layout::BLOCK;

pub type Ino = u32;
/// The root directory.
pub const ROOT: Ino = 1;
/// FILE_ATTRIBUTE_ARCHIVE: a new file has it, and one whose size was set. (A
/// write sets it when its handle is flushed or closed: the caller does that.)
const ATTR_ARCHIVE: u32 = 0x20;
/// Largest file: 2^32 blocks.
pub const MAX_FILE: u64 = layout::MAX_SIZE;
/// Metadata blocks one step of an operation may touch at most.
const STEP_RESERVE: usize = 64;
/// Bitmap blocks one step may change while it allocates or frees file
/// blocks. The rest of [`STEP_RESERVE`] is for extent blocks (ten rewritten,
/// ten allocated or freed with their bitmap blocks) and the inode.
const STEP_BITMAP_BLOCKS: usize = STEP_RESERVE - 24;
/// Metadata blocks a commit adds itself: the superblock and its backup.
const COMMIT_BLOCKS: usize = 2;
/// Blocks written per step of a large write.
const WRITE_STEP: u64 = 256;
/// Extents freed per step of a large truncate.
const TRUNCATE_STEP: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    File,
    Dir,
}

impl Kind {
    fn code(self) -> u16 {
        match self {
            Kind::File => KIND_FILE,
            Kind::Dir => KIND_DIR,
        }
    }

    fn from_code(c: u16) -> Result<Kind> {
        match c {
            KIND_FILE => Ok(Kind::File),
            KIND_DIR => Ok(Kind::Dir),
            _ => Err(Error::Corrupt("unknown inode kind")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stat {
    pub ino: Ino,
    pub kind: Kind,
    pub size: u64,
    pub links: u16,
    pub attributes: u32,
    pub created: u64,
    pub accessed: u64,
    pub written: u64,
    pub changed: u64,
    /// Blocks allocated (data and extent blocks).
    pub blocks: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub ino: Ino,
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub struct VolumeInfo {
    pub blocks: u64,
    pub free_blocks: u64,
    pub inodes: u32,
    pub free_inodes: u32,
    pub label: String,
    pub uuid: [u8; 16],
}

/// How to format a volume. The journal's first sequence number is derived
/// from the uuid, the clock and what the disk held before, so it differs
/// from that of any earlier volume on the disk (even one with the same
/// uuid) and none of its old transactions can be replayed.
pub struct FormatOptions<'a> {
    pub label: &'a str,
    pub uuid: [u8; 16],
    /// Journal size in blocks (0: about 1/64 of the volume, 4-32 MiB).
    pub journal_blocks: u64,
    /// Inode count (0: one per 16 KiB).
    pub inodes: u32,
}

/// Counters for tests and diagnostics.
#[derive(Clone, Copy, Debug, Default)]
pub struct Counters {
    pub commits: u64,
    pub replayed: u64,
    pub orphans_cleaned: u64,
}

/// What a step changed outside the cache, for undoing it.
struct Step {
    sb: Super,
    sb_dirty: bool,
    freed_total: u64,
    /// Ranges added to `freed` by this step (by start).
    freed_keys: Vec<u64>,
    block_hint: u64,
    inode_hint: u32,
}

/// What a write step did, for handling its failure.
struct WriteStep {
    /// Runs of blocks it allocated (start, length).
    new: Vec<(u64, u64)>,
    /// Data went over a block's old contents (undoing the step cannot take
    /// that back).
    overwrote: bool,
}

pub struct Opfs<D: Disk> {
    disk: D,
    sb: Super,
    sb_dirty: bool,
    /// The backup superblock is rewritten with the primary. False only while
    /// a mount brings the primary to the current form first.
    backup_in_txn: bool,
    cache: Cache,
    journal: Journal,
    /// Blocks freed in the running transaction: start -> length.
    freed: BTreeMap<u64, u64>,
    freed_total: u64,
    block_hint: u64,
    inode_hint: u32,
    open: BTreeMap<Ino, u32>,
    clock: fn() -> u64,
    counters: Counters,
    /// A commit failed: nothing may be written until the next mount.
    read_only: bool,
    /// The running step, while one can still be undone.
    step: Option<Step>,
}

/// Checks a name for a directory entry.
pub fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err(Error::InvalidName);
    }
    if name.len() > 255 {
        return Err(Error::NameTooLong);
    }
    Ok(())
}

/// Upper-cases one character, keeping it when its upper case is more than
/// one character (NTFS compares names with such a 1:1 table).
pub fn upcase(c: char) -> char {
    let mut u = c.to_uppercase();
    match (u.next(), u.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}

/// Case-insensitive name comparison.
pub fn names_equal(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() {
        return a.eq_ignore_ascii_case(b);
    }
    a.chars().map(upcase).eq(b.chars().map(upcase))
}

fn find(ext: &[Extent], lb: u64) -> Option<u64> {
    let i = ext.partition_point(|e| e.end() <= lb);
    let e = ext.get(i)?;
    (u64::from(e.logical) <= lb).then(|| e.physical + (lb - u64::from(e.logical)))
}

/// How many of the logical blocks `from..to` `ext` maps.
fn mapped_in(ext: &[Extent], from: u64, to: u64) -> u64 {
    let i = ext.partition_point(|e| e.end() <= from);
    ext[i..].iter().take_while(|e| u64::from(e.logical) < to).map(|e| e.end().min(to) - u64::from(e.logical).max(from)).sum()
}

fn le64(b: &[u8], o: usize) -> u64 {
    let mut a = [0u8; 8];
    a.copy_from_slice(&b[o..o + 8]);
    u64::from_le_bytes(a)
}

/// The splitmix64 finaliser.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Reads a superblock whose layout is valid (its counters may not be: see
/// [`Opfs::mount`]).
fn read_super<D: Disk>(disk: &mut D, b: u64, buf: &mut [u8]) -> Result<Super> {
    cache::read_block(disk, b, buf)?;
    Super::decode_layout(buf)
}

/// True if `p` lies in one of the runs (start, length).
fn in_runs(runs: &[(u64, u64)], p: u64) -> bool {
    runs.iter().any(|&(s, k)| p >= s && p - s < k)
}

impl<D: Disk> Opfs<D> {
    // ------------------------------------------------------ mount, mkfs ----

    /// Formats `disk` and mounts the new volume.
    pub fn format(mut disk: D, opts: &FormatOptions, clock: fn() -> u64) -> Result<Self> {
        let ss = disk.sector_size() as usize;
        if !ss.is_power_of_two() || !(512..=BLOCK).contains(&ss) {
            return Err(Error::Unsupported);
        }
        let blocks = disk.sectors() / (BLOCK / ss) as u64;
        if blocks < 2048 {
            return Err(Error::NoSpace);
        }
        let journal_blocks =
            if opts.journal_blocks != 0 { opts.journal_blocks.max(journal::MIN_BLOCKS) } else { (blocks / 64).clamp(journal::MIN_BLOCKS, 8192) };
        if journal_blocks >= blocks {
            return Err(Error::NoSpace);
        }
        let inodes = if opts.inodes != 0 { opts.inodes } else { (blocks / 4).clamp(64, 1 << 24) as u32 };
        let inodes = inodes.checked_next_multiple_of(INODES_PER_BLOCK).ok_or(Error::InvalidArgument)?;
        let block_bitmap = 1 + journal_blocks;
        let block_bitmap_blocks = blocks.div_ceil(BITS_PER_BLOCK);
        let inode_bitmap = block_bitmap + block_bitmap_blocks;
        let inode_bitmap_blocks = u64::from(inodes).div_ceil(BITS_PER_BLOCK);
        let inode_table = inode_bitmap + inode_bitmap_blocks;
        let inode_table_blocks = u64::from(inodes).div_ceil(u64::from(INODES_PER_BLOCK));
        let data_start = inode_table + inode_table_blocks;
        if data_start + 64 >= blocks {
            return Err(Error::NoSpace);
        }
        let now = clock();
        let mut label = [0u8; 32];
        let l = opts.label.as_bytes();
        label[..l.len().min(32)].copy_from_slice(&l[..l.len().min(32)]);
        let sb = Super {
            blocks,
            inodes,
            free_inodes: inodes - 2,
            free_blocks: blocks - data_start - 1,
            journal_start: 1,
            journal_blocks,
            block_bitmap,
            block_bitmap_blocks,
            inode_bitmap,
            inode_bitmap_blocks,
            inode_table,
            inode_table_blocks,
            data_start,
            orphans: 0,
            mounts: 0,
            uuid: opts.uuid,
            label,
            created: now,
        };
        // The journal's first sequence number: unique per format, so that no
        // transaction an earlier volume left in the journal area can pass for
        // one of the new journal's. Mixes the uuid, the clock and what the
        // disk held before (an earlier volume's superblock and journal
        // superblock, which change with every mount).
        let mut entropy = le64(&opts.uuid, 0) ^ le64(&opts.uuid, 8).rotate_left(32) ^ now.rotate_left(17);
        let mut b = vec![0u8; BLOCK];
        for blk in [0u64, 1] {
            if cache::read_block(&mut disk, blk, &mut b).is_ok() {
                entropy = mix(entropy ^ le64(&b, 8) ^ le64(&b, 16).rotate_left(23) ^ (u64::from(crc32c(&b)) << 32));
            }
        }
        let seq = (mix(entropy) >> 2) | 1;
        // Block bitmap: the metadata area and the backup superblock are used.
        for i in 0..block_bitmap_blocks {
            b.fill(0);
            let first = i * BITS_PER_BLOCK;
            for bit in 0..BITS_PER_BLOCK {
                let blk = first + bit;
                if blk < data_start || blk >= blocks - 1 {
                    b[(bit / 8) as usize] |= 1 << (bit % 8);
                }
            }
            cache::write_block(&mut disk, block_bitmap + i, &b)?;
        }
        // Inode bitmap: inode 0 (never used) and the root.
        for i in 0..inode_bitmap_blocks {
            b.fill(0);
            let first = i * BITS_PER_BLOCK;
            for bit in 0..BITS_PER_BLOCK {
                let ino = first + bit;
                if ino <= u64::from(ROOT) || ino >= u64::from(inodes) {
                    b[(bit / 8) as usize] |= 1 << (bit % 8);
                }
            }
            cache::write_block(&mut disk, inode_bitmap + i, &b)?;
        }
        // The root directory (empty: no blocks yet).
        let mut root = Inode::new(KIND_DIR, now);
        root.parent = ROOT;
        root.attributes = 0x10; // FILE_ATTRIBUTE_DIRECTORY
        b.fill(0);
        root.encode(&mut b[INODE_SIZE * ROOT as usize..]);
        cache::write_block(&mut disk, inode_table, &b)?;
        Journal::format(&mut disk, 1, journal_blocks, seq)?;
        sb.encode(&mut b);
        cache::write_block(&mut disk, 0, &b)?;
        cache::write_block(&mut disk, blocks - 1, &b)?;
        disk.flush()?;
        Self::mount(disk, clock)
    }

    /// Mounts a volume: replays the journal, then finishes deleting any
    /// orphaned inodes.
    ///
    /// A superblock with a valid layout but impossible counters (free counts
    /// beyond the volume, an orphan list head that is no inode) is taken,
    /// and the counters are counted again from the bitmaps and inodes, as
    /// after mounting from the backup.
    pub fn mount(mut disk: D, clock: fn() -> u64) -> Result<Self> {
        let ss = disk.sector_size() as usize;
        if !ss.is_power_of_two() || !(512..=BLOCK).contains(&ss) {
            return Err(Error::Unsupported);
        }
        let disk_blocks = disk.sectors() / (BLOCK / ss) as u64;
        let mut b = vec![0u8; BLOCK];
        let layout = match read_super(&mut disk, 0, &mut b) {
            Ok(s) => s,
            // The backup has the same layout.
            Err(e) if disk_blocks >= 2 => read_super(&mut disk, disk_blocks - 1, &mut b).map_err(|_| e)?,
            Err(e) => return Err(e),
        };
        if layout.blocks > disk_blocks {
            return Err(Error::Corrupt("volume larger than the disk"));
        }
        let (journal, replayed) = Journal::recover(&mut disk, layout.journal_start, layout.journal_blocks, layout.blocks)?;
        // Replay may have rewritten either copy: read them again, and take
        // them only if they still describe the volume recovery worked on.
        let primary = read_super(&mut disk, 0, &mut b);
        let legacy = primary.is_ok() && Super::is_legacy(&b);
        let (mut sb, from_backup) = match primary {
            Ok(s) => (s, false),
            Err(_) => (read_super(&mut disk, layout.blocks - 1, &mut b).unwrap_or_else(|_| layout.clone()), true),
        };
        if !sb.same_layout(&layout) {
            return Err(Error::Corrupt("superblock does not match the journal's volume"));
        }
        sb.mounts = sb.mounts.wrapping_add(1);
        let mut fs = Opfs {
            disk,
            block_hint: sb.data_start,
            sb,
            sb_dirty: true,
            // An old-form primary (or none) is rewritten alone first, so a
            // torn write can never damage both copies at once.
            backup_in_txn: !(legacy || from_backup),
            cache: Cache::new(4096),
            journal,
            freed: BTreeMap::new(),
            freed_total: 0,
            inode_hint: ROOT + 1,
            open: BTreeMap::new(),
            clock,
            counters: Counters { replayed, ..Counters::default() },
            read_only: false,
            step: None,
        };
        if from_backup || !fs.sb.counters_valid() {
            let orphans = from_backup || !fs.sb.orphan_link_valid(fs.sb.orphans);
            fs.recount(orphans)?;
        }
        fs.clean_orphans()?;
        fs.commit()?;
        if !fs.backup_in_txn {
            fs.backup_in_txn = true;
            fs.sb_dirty = true;
            fs.commit()?;
        }
        Ok(fs)
    }

    /// After mounting from the backup superblock, whose counters may be
    /// stale, or from one whose counters are impossible: recounts free
    /// blocks and inodes from the bitmaps and, if `orphans`, rebuilds the
    /// orphan list from the inodes that have no links left.
    fn recount(&mut self, orphans: bool) -> Result<()> {
        let sb = self.sb.clone();
        self.sb.free_blocks = self.free_blocks_counted()?;
        self.sb.free_inodes = self.free_inodes_counted()?;
        self.sb_dirty = true;
        if !orphans {
            return Ok(());
        }
        self.sb.orphans = 0;
        for ino in ROOT + 1..sb.inodes {
            if !self.bit(sb.inode_bitmap, u64::from(ino))? {
                continue;
            }
            let Ok(mut n) = self.read_inode(ino) else { continue };
            if n.links != 0 {
                continue;
            }
            match self.link_orphan(ino, &mut n) {
                Ok(()) => self.end_step(),
                Err(e) if self.read_only => return Err(e),
                // Left out: fsck reports it.
                Err(_) => {
                    self.rollback_step();
                    break;
                }
            }
        }
        Ok(())
    }

    fn link_orphan(&mut self, ino: Ino, n: &mut Inode) -> Result<()> {
        self.begin(4)?;
        self.add_orphan(ino, n);
        self.write_inode(ino, n)
    }

    /// Finishes deleting orphans. One that cannot be deleted stays on the
    /// list (fsck reports it) and the volume mounts anyway; only a failed
    /// commit fails the mount.
    ///
    /// Only an allocated inode without links is deleted. A list that leads
    /// anywhere else (a free inode, one with links: a damaged or looping
    /// list) ends there, so no live file is ever deleted; whatever it led
    /// to stays allocated, and fsck reports it.
    fn clean_orphans(&mut self) -> Result<()> {
        for _ in 0..self.sb.inodes {
            let ino = self.sb.orphans;
            if ino == 0 {
                break;
            }
            match self.is_orphan(ino) {
                Ok(true) => {}
                Ok(false) => {
                    self.sb.orphans = 0;
                    self.sb_dirty = true;
                    break;
                }
                // Unreadable: left for the next mount.
                Err(_) => break,
            }
            match self.delete_inode(ino) {
                Ok(()) => {
                    self.end_step();
                    self.counters.orphans_cleaned += 1;
                }
                Err(e) if self.read_only => return Err(e),
                Err(_) => {
                    self.rollback_step();
                    break;
                }
            }
        }
        Ok(())
    }

    /// True if `ino` is allocated and has no links.
    fn is_orphan(&mut self, ino: Ino) -> Result<bool> {
        Ok(self.bit(self.sb.inode_bitmap, u64::from(ino))? && self.read_inode(ino)?.links == 0)
    }

    /// Commits everything and hands the disk back.
    pub fn unmount(mut self) -> Result<D> {
        self.commit()?;
        Ok(self.disk)
    }

    pub fn disk(&mut self) -> &mut D {
        &mut self.disk
    }

    /// Sets how many blocks the cache may hold (metadata of the running
    /// transaction always stays).
    pub fn set_cache_blocks(&mut self, n: usize) {
        self.cache.set_capacity(n);
    }

    pub fn counters(&self) -> Counters {
        Counters { commits: self.journal.commits, ..self.counters }
    }

    /// True after a failed commit: the volume takes no more changes until it
    /// is mounted again.
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub fn info(&self) -> VolumeInfo {
        VolumeInfo {
            blocks: self.sb.blocks,
            free_blocks: self.sb.free_blocks,
            inodes: self.sb.inodes,
            free_inodes: self.sb.free_inodes,
            label: String::from(self.sb.label()),
            uuid: self.sb.uuid,
        }
    }

    // ------------------------------------------------------ transactions ----

    /// Makes everything done so far durable. If this fails, the volume is
    /// read-only from then on (see the module documentation).
    pub fn commit(&mut self) -> Result<()> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        self.end_step();
        let r = self.write_transaction();
        if r.is_err() {
            self.go_read_only();
        }
        r
    }

    /// From now until the next mount nothing is written: not even file data
    /// the cache would write back when it evicts it.
    fn go_read_only(&mut self) {
        self.read_only = true;
        self.cache.frozen = true;
    }

    fn write_transaction(&mut self) -> Result<()> {
        if self.sb_dirty {
            // Never a superblock the next mount would have to count again
            // (the counters are kept in range where they change, so this
            // only guards against a mistake).
            if !self.sb.counters_valid() {
                return Err(Error::Corrupt("superblock counters"));
            }
            // Whole blocks: nothing needs reading first.
            let sb = self.sb.clone();
            sb.encode(self.cache.fresh(&mut self.disk, 0, State::Meta)?);
            if self.backup_in_txn {
                sb.encode(self.cache.fresh(&mut self.disk, sb.blocks - 1, State::Meta)?);
            }
            self.sb_dirty = false;
        }
        self.journal.commit(&mut self.disk, &mut self.cache)?;
        self.freed.clear();
        self.freed_total = 0;
        Ok(())
    }

    /// Starts a step that changes at most `reserve` metadata blocks,
    /// committing first if the running transaction could not take them.
    ///
    /// Also commits when free space is short only because blocks freed in
    /// this transaction cannot be reused before it commits.
    fn begin(&mut self, reserve: usize) -> Result<()> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        // The previous step, if any, is complete.
        self.end_step();
        let short = self.freed_total > 0 && self.sb.free_blocks.saturating_sub(self.freed_total) < WRITE_STEP + reserve as u64 + 16;
        if short || self.cache.count_in(State::Meta) + reserve + COMMIT_BLOCKS > journal::MAX_TXN {
            self.commit()?;
        }
        self.cache.begin_undo();
        self.step = Some(Step {
            sb: self.sb.clone(),
            sb_dirty: self.sb_dirty,
            freed_total: self.freed_total,
            freed_keys: Vec::new(),
            block_hint: self.block_hint,
            inode_hint: self.inode_hint,
        });
        Ok(())
    }

    /// Ends the running step: its changes stay in the transaction.
    fn end_step(&mut self) {
        self.cache.end_undo();
        self.step = None;
    }

    /// Undoes the running step.
    fn rollback_step(&mut self) {
        self.cache.rollback();
        if let Some(s) = self.step.take() {
            self.sb = s.sb;
            self.sb_dirty = s.sb_dirty;
            self.freed_total = s.freed_total;
            for k in s.freed_keys {
                self.freed.remove(&k);
            }
            self.block_hint = s.block_hint;
            self.inode_hint = s.inode_hint;
        }
    }

    /// Runs a changing operation: refused on a read-only volume, and its
    /// last step undone if it fails (also when the volume went read-only:
    /// what is in memory stays consistent for reading). An operation of
    /// several steps decides itself what a failure after its first step
    /// means (see [`step_failed`](Opfs::step_failed)).
    fn guarded<T>(&mut self, op: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        let r = op(self);
        if r.is_err() {
            self.rollback_step();
        }
        self.end_step();
        r
    }

    /// A step of an operation failed: undoes it, and if the operation is
    /// left half done (`half_done`: an earlier step of it is complete, or
    /// the failed step had already copied file data over old contents),
    /// makes the volume read-only, so that no later commit makes the half
    /// done operation permanent. Mounting again replays only what had
    /// committed.
    fn step_failed(&mut self, e: Error, half_done: bool) -> Error {
        self.rollback_step();
        if half_done {
            self.go_read_only();
        }
        e
    }

    fn now(&self) -> u64 {
        (self.clock)()
    }

    // ----------------------------------------------------------- bitmaps ----

    fn bit(&mut self, region: u64, i: u64) -> Result<bool> {
        let b = self.cache.read(&mut self.disk, region + i / BITS_PER_BLOCK)?;
        let o = (i % BITS_PER_BLOCK) as usize;
        Ok(b[o / 8] & (1 << (o % 8)) != 0)
    }

    fn set_bit(&mut self, region: u64, i: u64, v: bool) -> Result<bool> {
        let b = self.cache.meta(&mut self.disk, region + i / BITS_PER_BLOCK)?;
        let o = (i % BITS_PER_BLOCK) as usize;
        let old = b[o / 8] & (1 << (o % 8)) != 0;
        if v {
            b[o / 8] |= 1 << (o % 8);
        } else {
            b[o / 8] &= !(1 << (o % 8));
        }
        Ok(old)
    }

    /// Clear bits `from..to` of a bitmap.
    fn count_clear(&mut self, region: u64, from: u64, to: u64) -> Result<u64> {
        let mut n = 0;
        let mut i = from;
        while i < to {
            let seg = to.min((i / BITS_PER_BLOCK + 1) * BITS_PER_BLOCK);
            let b = self.cache.read(&mut self.disk, region + i / BITS_PER_BLOCK)?;
            while i < seg {
                let o = (i % BITS_PER_BLOCK) as usize;
                if o % 8 == 0 && i + 8 <= seg {
                    n += u64::from(b[o / 8].count_zeros());
                    i += 8;
                } else {
                    n += u64::from(b[o / 8] & (1 << (o % 8)) == 0);
                    i += 1;
                }
            }
        }
        Ok(n)
    }

    fn freed_recently(&self, b: u64) -> bool {
        self.freed.range(..=b).next_back().is_some_and(|(&s, &n)| b < s + n)
    }

    /// True if `start..start + len` lies in the data area.
    fn in_data_area(&self, start: u64, len: u64) -> bool {
        start >= self.sb.data_start && start.checked_add(len).is_some_and(|e| e < self.sb.blocks)
    }

    /// Allocates up to `want` contiguous blocks, preferably at `goal`.
    fn alloc_blocks(&mut self, goal: u64, want: u64) -> Result<(u64, u64)> {
        if self.sb.free_blocks == 0 || want == 0 {
            return Err(Error::NoSpace);
        }
        // The data area ends before the last block (the backup superblock),
        // whatever its bitmap bit says.
        let (lo, hi) = (self.sb.data_start, self.sb.blocks - 1);
        let goal = if (lo..hi).contains(&goal) { goal } else { self.block_hint.clamp(lo, hi - 1) };
        let mut b = goal;
        let mut scanned = 0;
        while scanned < hi - lo {
            // Skip full bitmap words quickly.
            if b % 64 == 0 && b + 64 <= hi {
                let blk = self.cache.read(&mut self.disk, self.sb.block_bitmap + b / BITS_PER_BLOCK)?;
                let o = ((b % BITS_PER_BLOCK) / 8) as usize;
                if blk[o..o + 8] == [0xFF; 8] {
                    b += 64;
                    scanned += 64;
                    if b >= hi {
                        b = lo;
                    }
                    continue;
                }
            }
            if !self.bit(self.sb.block_bitmap, b)? && !self.freed_recently(b) {
                let mut n = 1;
                while n < want && b + n < hi && !self.bit(self.sb.block_bitmap, b + n)? && !self.freed_recently(b + n) {
                    n += 1;
                }
                for i in 0..n {
                    self.set_bit(self.sb.block_bitmap, b + i, true)?;
                }
                self.sb.free_blocks = self.sb.free_blocks.saturating_sub(n);
                self.sb_dirty = true;
                self.block_hint = b + n;
                return Ok((b, n));
            }
            b += 1;
            scanned += 1;
            if b >= hi {
                b = lo;
            }
        }
        Err(Error::NoSpace)
    }

    /// Frees `start..start + n`, one bitmap block at a time.
    fn free_blocks(&mut self, start: u64, n: u64) -> Result<()> {
        if n == 0 {
            return Ok(());
        }
        if !self.in_data_area(start, n) {
            return Err(Error::Corrupt("freeing a block outside the data area"));
        }
        let end = start + n;
        let mut b = start;
        while b < end {
            let seg = end.min((b / BITS_PER_BLOCK + 1) * BITS_PER_BLOCK);
            let map = self.cache.meta(&mut self.disk, self.sb.block_bitmap + b / BITS_PER_BLOCK)?;
            let at = |x: u64| (((x % BITS_PER_BLOCK) / 8) as usize, 1u8 << (x % 8));
            if (b..seg).any(|x| {
                let (o, m) = at(x);
                map[o] & m == 0
            }) {
                return Err(Error::Corrupt("freeing a free block"));
            }
            for x in b..seg {
                let (o, m) = at(x);
                map[o] &= !m;
            }
            b = seg;
        }
        self.cache.forget_range(start, end);
        self.sb.free_blocks = match self.sb.free_blocks.checked_add(n) {
            Some(f) if f <= self.sb.data_blocks() => f,
            // The count was wrong (more was free than it said): count again
            // rather than store a value the next mount would refuse.
            _ => self.free_blocks_counted()?,
        };
        self.sb_dirty = true;
        self.freed.insert(start, n);
        self.freed_total += n;
        if let Some(s) = &mut self.step {
            s.freed_keys.push(start);
        }
        Ok(())
    }

    fn alloc_inode(&mut self) -> Result<Ino> {
        let n = self.sb.inodes;
        if self.sb.free_inodes == 0 || n <= ROOT + 1 {
            return Err(Error::NoSpace);
        }
        let mut i = self.inode_hint.clamp(ROOT + 1, n - 1);
        for _ in 0..n {
            if !self.bit(self.sb.inode_bitmap, u64::from(i))? {
                self.set_bit(self.sb.inode_bitmap, u64::from(i), true)?;
                self.sb.free_inodes -= 1;
                self.sb_dirty = true;
                self.inode_hint = i + 1;
                return Ok(i);
            }
            i = if i + 1 >= n { ROOT + 1 } else { i + 1 };
        }
        Err(Error::NoSpace)
    }

    fn free_inode(&mut self, ino: Ino) -> Result<()> {
        if ino <= ROOT || ino >= self.sb.inodes {
            return Err(Error::Corrupt("freeing an invalid inode"));
        }
        if !self.set_bit(self.sb.inode_bitmap, u64::from(ino), false)? {
            return Err(Error::Corrupt("freeing a free inode"));
        }
        self.sb.free_inodes = if self.sb.free_inodes < self.sb.inodes - 2 {
            self.sb.free_inodes + 1
        } else {
            // The count was wrong: count again (see free_blocks).
            self.free_inodes_counted()?
        };
        self.sb_dirty = true;
        self.inode_hint = self.inode_hint.min(ino);
        Ok(())
    }

    /// Free data blocks according to the block bitmap.
    fn free_blocks_counted(&mut self) -> Result<u64> {
        self.count_clear(self.sb.block_bitmap, self.sb.data_start, self.sb.blocks - 1)
    }

    /// Free inodes according to the inode bitmap.
    fn free_inodes_counted(&mut self) -> Result<u32> {
        let n = self.count_clear(self.sb.inode_bitmap, u64::from(ROOT) + 1, u64::from(self.sb.inodes))?;
        u32::try_from(n).map_err(|_| Error::Corrupt("inode bitmap"))
    }

    // ------------------------------------------------------------ inodes ----

    fn inode_at(&self, ino: Ino) -> Result<(u64, usize)> {
        if ino == 0 || ino >= self.sb.inodes {
            return Err(Error::Corrupt("inode number out of range"));
        }
        Ok((self.sb.inode_table + u64::from(ino / INODES_PER_BLOCK), (ino % INODES_PER_BLOCK) as usize * INODE_SIZE))
    }

    fn read_inode(&mut self, ino: Ino) -> Result<Inode> {
        let (b, o) = self.inode_at(ino)?;
        Inode::decode(&self.cache.read(&mut self.disk, b)?[o..o + INODE_SIZE])
    }

    fn write_inode(&mut self, ino: Ino, inode: &Inode) -> Result<()> {
        let (b, o) = self.inode_at(ino)?;
        inode.encode(&mut self.cache.meta(&mut self.disk, b)?[o..o + INODE_SIZE]);
        Ok(())
    }

    /// The file's extents, in logical order, each checked to be non-empty
    /// and inside the data area.
    fn extents(&mut self, ino: Ino, inode: &Inode) -> Result<Vec<Extent>> {
        let index = &inode.entries[..usize::from(inode.count)];
        let out = if inode.depth == 0 {
            index.to_vec()
        } else {
            let mut out = Vec::new();
            for e in index {
                if !self.in_data_area(e.physical, 1) {
                    return Err(Error::Corrupt("extent block outside the data area"));
                }
                let blk = self.cache.read(&mut self.disk, e.physical)?;
                let part = decode_extent_block(blk, ino)?;
                if part.len() != e.len as usize || part.first().is_none_or(|f| f.logical != e.logical) {
                    return Err(Error::Corrupt("extent block count mismatch"));
                }
                out.extend(part);
            }
            out
        };
        let mut prev_end = 0;
        for e in &out {
            if e.len == 0 || u64::from(e.logical) < prev_end || !self.in_data_area(e.physical, u64::from(e.len)) {
                return Err(Error::Corrupt("extents out of order or outside the data area"));
            }
            prev_end = e.end();
        }
        Ok(out)
    }

    /// Stores `ext` as the file's extents, moving between the inline and
    /// the extent-block form as needed. Every new extent block is allocated
    /// before any existing one is rewritten, so a failure (no space) leaves
    /// the old map intact.
    fn store_extents(&mut self, ino: Ino, inode: &mut Inode, ext: &[Extent]) -> Result<()> {
        let old: Vec<u64> = if inode.depth == 1 { inode.entries[..usize::from(inode.count)].iter().map(|e| e.physical).collect() } else { Vec::new() };
        let mut entries = [Extent::default(); INLINE_EXTENTS];
        if ext.len() <= INLINE_EXTENTS {
            entries[..ext.len()].copy_from_slice(ext);
            for &b in &old {
                self.free_blocks(b, 1)?;
                inode.blocks = inode.blocks.saturating_sub(1);
            }
            inode.depth = 0;
            inode.count = ext.len() as u16;
        } else {
            let chunks: Vec<&[Extent]> = ext.chunks(EXTENTS_PER_BLOCK).collect();
            if chunks.len() > INLINE_EXTENTS {
                return Err(Error::TooLarge);
            }
            let mut blocks = old.clone();
            while blocks.len() < chunks.len() {
                let goal = chunks[blocks.len()][0].physical;
                match self.alloc_blocks(goal, 1) {
                    Ok((b, _)) => blocks.push(b),
                    Err(e) => {
                        for &b in &blocks[old.len()..] {
                            let _ = self.free_blocks(b, 1);
                        }
                        return Err(e);
                    }
                }
            }
            inode.blocks += (blocks.len() - old.len()) as u64;
            for (i, chunk) in chunks.iter().enumerate() {
                encode_extent_block(self.cache.fresh(&mut self.disk, blocks[i], State::Meta)?, ino, chunk);
                entries[i] = Extent { logical: chunk[0].logical, len: chunk.len() as u32, physical: blocks[i] };
            }
            for &b in &blocks[chunks.len()..] {
                self.free_blocks(b, 1)?;
                inode.blocks = inode.blocks.saturating_sub(1);
            }
            inode.depth = 1;
            inode.count = chunks.len() as u16;
        }
        inode.entries = entries;
        Ok(())
    }

    fn insert_extent(ext: &mut Vec<Extent>, new: Extent) {
        let i = ext.partition_point(|e| e.logical < new.logical);
        if i > 0 {
            let p = &mut ext[i - 1];
            if p.end() == u64::from(new.logical) && p.physical + u64::from(p.len) == new.physical && u64::from(p.len) + u64::from(new.len) <= u64::from(u32::MAX) {
                p.len += new.len;
                return;
            }
        }
        ext.insert(i, new);
    }

    fn goal_for(&self, ino: Ino, ext: &[Extent], lb: u64) -> u64 {
        let i = ext.partition_point(|e| e.end() <= lb);
        if i > 0 {
            let e = &ext[i - 1];
            return e.physical + u64::from(e.len) + (lb - e.end());
        }
        // Spread new files over the volume a little by inode number.
        let span = self.sb.blocks - self.sb.data_start;
        self.sb.data_start + (u64::from(ino) * 4099) % span.max(1)
    }

    // ------------------------------------------------------------- files ----

    pub fn stat(&mut self, ino: Ino) -> Result<Stat> {
        let n = self.read_inode(ino)?;
        Ok(Stat {
            ino,
            kind: Kind::from_code(n.kind)?,
            size: n.size,
            links: n.links,
            attributes: n.attributes,
            created: n.created,
            accessed: n.accessed,
            written: n.written,
            changed: n.changed,
            blocks: n.blocks,
        })
    }

    /// Changes attributes and timestamps (None keeps a value).
    pub fn set_info(&mut self, ino: Ino, attributes: Option<u32>, times: [Option<u64>; 4]) -> Result<()> {
        self.guarded(|fs| {
            fs.begin(4)?;
            let mut n = fs.read_inode(ino)?;
            if let Some(a) = attributes {
                n.attributes = a;
            }
            let [c, a, w, ch] = times;
            n.created = c.unwrap_or(n.created);
            n.accessed = a.unwrap_or(n.accessed);
            n.written = w.unwrap_or(n.written);
            n.changed = ch.unwrap_or_else(|| fs.now());
            fs.write_inode(ino, &n)
        })
    }

    /// Reads up to `buf.len()` bytes at `offset`; returns how many.
    pub fn read(&mut self, ino: Ino, offset: u64, buf: &mut [u8]) -> Result<usize> {
        let n = self.read_inode(ino)?;
        if n.kind != KIND_FILE {
            return Err(Error::IsADirectory);
        }
        if offset >= n.size {
            return Ok(0);
        }
        let len = (n.size - offset).min(buf.len() as u64) as usize;
        let ext = self.extents(ino, &n)?;
        let mut done = 0;
        while done < len {
            let pos = offset + done as u64;
            let in_block = (pos % BLOCK as u64) as usize;
            let take = (BLOCK - in_block).min(len - done);
            match find(&ext, pos / BLOCK as u64) {
                Some(p) => {
                    let b = self.cache.read(&mut self.disk, p)?;
                    buf[done..done + take].copy_from_slice(&b[in_block..in_block + take]);
                }
                None => buf[done..done + take].fill(0),
            }
            done += take;
        }
        Ok(len)
    }

    /// Writes `data` at `offset`, growing the file as needed.
    ///
    /// Fails with NoSpace before writing anything if the volume cannot hold
    /// the new blocks and the extent blocks they may need; any other failure
    /// of a write of one step (up to WRITE_STEP blocks) changes nothing
    /// either, short of running out of memory or failing to write back other
    /// blocks after data went over old contents. A write that fails part
    /// way (in a later step, or in that last case) makes the volume
    /// read-only, unless the file was too fragmented to map more of it
    /// (TooLarge, which no check can foresee): then the steps before stay
    /// written and the volume stays writable.
    pub fn write(&mut self, ino: Ino, offset: u64, data: &[u8]) -> Result<usize> {
        self.guarded(|fs| fs.do_write(ino, offset, data))
    }

    fn do_write(&mut self, ino: Ino, offset: u64, data: &[u8]) -> Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        let end = offset.checked_add(data.len() as u64).filter(|&e| e <= MAX_FILE).ok_or(Error::TooLarge)?;
        let first = offset / BLOCK as u64;
        let last = (end - 1) / BLOCK as u64;
        let mut lb = first;
        while lb <= last {
            let mut st = WriteStep { new: Vec::new(), overwrote: false };
            match self.write_step(ino, offset, data, lb, &mut st) {
                Ok(next) => lb = next,
                Err(e) => {
                    let provoked = matches!(e, Error::NoSpace | Error::TooLarge);
                    let e = self.step_failed(e, st.overwrote || (lb > first && !provoked));
                    // The blocks the step took are free again: drop what was
                    // copied into them.
                    for &(p, k) in &st.new {
                        self.cache.forget_range(p, p + k);
                    }
                    return Err(e);
                }
            }
        }
        Ok(data.len())
    }

    /// The most blocks a write of logical blocks `first..=last` can
    /// allocate: its holes, and the extent blocks the file needs if every
    /// hole block became an extent of its own.
    fn blocks_needed(n: &Inode, ext: &[Extent], first: u64, last: u64) -> u64 {
        let holes = (last + 1 - first) - mapped_in(ext, first, last + 1);
        let extents = (ext.len() as u64).saturating_add(holes);
        let after = if extents <= INLINE_EXTENTS as u64 { 0 } else { extents.div_ceil(EXTENTS_PER_BLOCK as u64).min(INLINE_EXTENTS as u64) };
        let now = if n.depth == 1 { u64::from(n.count) } else { 0 };
        holes + after.saturating_sub(now)
    }

    /// One step of a write, from logical block `lb`: at most WRITE_STEP
    /// blocks, and fewer when allocating on a fragmented volume would dirty
    /// more bitmap blocks than a step may. Returns where the next step
    /// starts.
    ///
    /// The holes are mapped and the inode updated before any data is
    /// copied, and old contents that a partial block needs are read before
    /// that, so a step that fails for lack of space, too many extents or a
    /// failed read is undone completely. Only allocating memory or writing
    /// back other blocks to make room can fail after data went over old
    /// contents (`st.overwrote`).
    fn write_step(&mut self, ino: Ino, offset: u64, data: &[u8], lb: u64, st: &mut WriteStep) -> Result<u64> {
        self.begin(STEP_RESERVE)?;
        let end = offset + data.len() as u64;
        let first = offset / BLOCK as u64;
        let last = (end - 1) / BLOCK as u64;
        let mut n = self.read_inode(ino)?;
        if n.kind != KIND_FILE {
            return Err(Error::IsADirectory);
        }
        let mut ext = self.extents(ino, &n)?;
        // The old last block, if the write starts past it: the bytes after
        // the old end must read as zeros, whatever an earlier failed or
        // interrupted write left there.
        let mut stale = None;
        if lb == first {
            if Self::blocks_needed(&n, &ext, first, last) > self.sb.free_blocks {
                return Err(Error::NoSpace);
            }
            let tail = (n.size % BLOCK as u64) as usize;
            if offset > n.size && tail != 0 {
                stale = find(&ext, n.size / BLOCK as u64).map(|p| (p, tail));
            }
        }

        // Map the holes.
        let mut step_end = (lb + WRITE_STEP).min(last + 1);
        let meta0 = self.cache.count_in(State::Meta);
        let mut b = lb;
        while b < step_end {
            if find(&ext, b).is_some() {
                b += 1;
                continue;
            }
            if b > lb && self.cache.count_in(State::Meta).saturating_sub(meta0) >= STEP_BITMAP_BLOCKS {
                step_end = b;
                break;
            }
            let mut run = 1;
            while b + run < step_end && find(&ext, b + run).is_none() {
                run += 1;
            }
            let goal = self.goal_for(ino, &ext, b);
            let (p, got) = self.alloc_blocks(goal, run)?;
            st.new.push((p, got));
            Self::insert_extent(&mut ext, Extent { logical: b as u32, len: got as u32, physical: p });
            n.blocks += got;
            b += got;
        }
        if !st.new.is_empty() {
            self.store_extents(ino, &mut n, &ext)?;
        }
        let now = self.now();
        n.size = n.size.max(end.min(step_end * BLOCK as u64));
        n.written = now;
        n.changed = now;
        self.write_inode(ino, &n)?;

        // Then the data. A block written in part keeps the rest of its old
        // contents (an old block) or zeros (a new one).
        let partial = |b: u64| (b == first && offset % BLOCK as u64 != 0) || (b == last && end % BLOCK as u64 != 0);
        let mut old = [None; 3];
        old[0] = stale.map(|(p, _)| p);
        for (i, b) in [lb, step_end - 1].into_iter().enumerate() {
            let p = find(&ext, b).ok_or(Error::Corrupt("unmapped block"))?;
            if partial(b) && !in_runs(&st.new, p) {
                old[i + 1] = Some(p);
            }
        }
        for p in old.into_iter().flatten() {
            self.cache.read(&mut self.disk, p)?;
        }
        if let Some((p, tail)) = stale {
            self.cache.data(&mut self.disk, p)?[tail..].fill(0);
        }
        // The partial blocks first, while they are surely still cached.
        for b in (lb..step_end).filter(|&b| partial(b)).chain((lb..step_end).filter(|&b| !partial(b))) {
            let bstart = b * BLOCK as u64;
            let from = offset.max(bstart);
            let to = end.min(bstart + BLOCK as u64);
            let src = &data[(from - offset) as usize..(to - offset) as usize];
            let at = (from - bstart) as usize;
            let p = find(&ext, b).ok_or(Error::Corrupt("unmapped block"))?;
            let new = in_runs(&st.new, p);
            let buf = if new || src.len() == BLOCK { self.cache.fresh(&mut self.disk, p, State::Data)? } else { self.cache.data(&mut self.disk, p)? };
            buf[at..at + src.len()].copy_from_slice(src);
            st.overwrote |= !new;
        }
        Ok(step_end)
    }

    /// Zeroes the block holding byte `size` from there to its end (if it is
    /// mapped), so bytes past the end of a file never come back when it
    /// grows.
    fn zero_from(&mut self, ext: &[Extent], size: u64) -> Result<()> {
        let tail = (size % BLOCK as u64) as usize;
        if tail != 0 {
            if let Some(p) = find(ext, size / BLOCK as u64) {
                self.cache.data(&mut self.disk, p)?[tail..].fill(0);
            }
        }
        Ok(())
    }

    /// Sets the file's size. Growing leaves a hole that reads as zeros;
    /// shrinking frees the blocks past the end, in steps for large files.
    /// If a step after the first fails, the volume goes read-only (the file
    /// would be left at a size between the old and the new one).
    pub fn truncate(&mut self, ino: Ino, size: u64) -> Result<()> {
        self.guarded(|fs| fs.do_truncate(ino, size))
    }

    fn do_truncate(&mut self, ino: Ino, size: u64) -> Result<()> {
        if size > MAX_FILE {
            return Err(Error::TooLarge);
        }
        let keep = size.div_ceil(BLOCK as u64);
        let mut steps = 0;
        loop {
            match self.truncate_step(ino, size, keep) {
                Ok(true) => return Ok(()),
                Ok(false) => steps += 1,
                Err(e) => return Err(self.step_failed(e, steps > 0)),
            }
        }
    }

    /// One step of a truncate; true when the file has its new size.
    ///
    /// Only growing writes data: it zeroes the bytes past the old end in
    /// its last block (they are past the end in both the old and the new
    /// file, so neither an undo nor a crash before the commit can leave
    /// zeros inside the file). Shrinking writes no data at all: the bytes
    /// past the new end stay on disk unreadable, and every way of growing
    /// zeroes them first.
    fn truncate_step(&mut self, ino: Ino, size: u64, keep: u64) -> Result<bool> {
        self.begin(STEP_RESERVE)?;
        let mut n = self.read_inode(ino)?;
        if n.kind != KIND_FILE {
            return Err(Error::IsADirectory);
        }
        let now = self.now();
        let mut ext = self.extents(ino, &n)?;
        n.written = now;
        n.attributes |= ATTR_ARCHIVE;
        n.changed = now;
        if size >= n.size {
            let old = n.size;
            n.size = size;
            self.write_inode(ino, &n)?;
            if size > old {
                self.zero_from(&ext, old)?;
            }
            return Ok(true);
        }
        if self.free_tail_step(ino, &mut n, &mut ext, keep)? {
            n.size = size;
            self.write_inode(ino, &n)?;
            return Ok(true);
        }
        // An intermediate size that matches the blocks still mapped.
        n.size = n.size.min(ext.last().map_or(0, |e| e.end()) * BLOCK as u64).max(size);
        self.write_inode(ino, &n)?;
        Ok(false)
    }

    /// Frees the blocks mapped from logical block `keep` on, as many as one
    /// step may: at most TRUNCATE_STEP extents and STEP_BITMAP_BLOCKS bitmap
    /// blocks (a long extent is cut at a bitmap block boundary). Returns
    /// true when nothing past `keep` is left.
    fn free_tail_step(&mut self, ino: Ino, n: &mut Inode, ext: &mut Vec<Extent>, keep: u64) -> Result<bool> {
        let mut touched: Vec<u64> = Vec::new();
        let mut changed = false;
        let mut extents = 0;
        while let Some(e) = ext.last().copied() {
            if e.end() <= keep || extents == TRUNCATE_STEP {
                break;
            }
            let lo = e.physical + keep.saturating_sub(u64::from(e.logical));
            let hi = e.physical + u64::from(e.len);
            // From the end, one bitmap block's worth at a time.
            let mut cut = hi;
            while cut > lo {
                let bb = (cut - 1) / BITS_PER_BLOCK;
                if !touched.contains(&bb) {
                    if touched.len() == STEP_BITMAP_BLOCKS {
                        break;
                    }
                    touched.push(bb);
                }
                cut = lo.max(bb * BITS_PER_BLOCK);
            }
            if cut == hi {
                break;
            }
            self.free_blocks(cut, hi - cut)?;
            n.blocks = n.blocks.saturating_sub(hi - cut);
            changed = true;
            if cut == e.physical {
                ext.pop();
            } else if let Some(l) = ext.last_mut() {
                l.len = (cut - e.physical) as u32;
            }
            extents += 1;
            if cut > lo {
                break; // this step's bitmap blocks are used up
            }
        }
        if changed {
            self.store_extents(ino, n, ext)?;
        }
        Ok(ext.last().is_none_or(|e| e.end() <= keep))
    }

    // ------------------------------------------------------- directories ----

    /// A directory's extents and block count. Its blocks must be exactly
    /// 0..size/BLOCK, without holes and without a disk block used twice, so
    /// a damaged size cannot make a walk long or allocate anything.
    fn dir_geometry(&mut self, ino: Ino, n: &Inode) -> Result<(Vec<Extent>, u64)> {
        let ext = self.extents(ino, n)?;
        let mapped: u64 = ext.iter().map(|e| u64::from(e.len)).sum();
        let end = ext.last().map_or(0, |e| e.end());
        let mut overlap = false;
        if ext.len() > 1 {
            let mut phys: Vec<(u64, u64)> = ext.iter().map(|e| (e.physical, u64::from(e.len))).collect();
            phys.sort_unstable();
            overlap = phys.windows(2).any(|w| w[0].0 + w[0].1 > w[1].0);
        }
        if n.size % BLOCK as u64 != 0 || n.size / BLOCK as u64 != mapped || end != mapped || overlap {
            return Err(Error::Corrupt("directory size"));
        }
        Ok((ext, mapped))
    }

    /// Walks the entries of a directory block; calls `f(offset, ino, rec_len,
    /// name, kind)` and stops when it returns true. Returns that offset.
    fn scan_block(b: &[u8], mut f: impl FnMut(usize, u32, usize, &[u8], u8) -> bool) -> Result<Option<usize>> {
        let mut o = 0;
        while o < BLOCK {
            let (ino, rec, nl, kind) = read_dirent(b, o);
            if rec < DIRENT_HEADER || rec % 8 != 0 || o + rec > BLOCK || (ino != 0 && DIRENT_HEADER + nl > rec) {
                return Err(Error::Corrupt("directory entry"));
            }
            if f(o, ino, rec, &b[o + DIRENT_HEADER..o + DIRENT_HEADER + if ino != 0 { nl } else { 0 }], kind) {
                return Ok(Some(o));
            }
            o += rec;
        }
        Ok(None)
    }

    /// Finds `name` in `dir`: (inode, kind code, block, offset).
    fn find_entry(&mut self, dir: Ino, name: &str) -> Result<Option<(Ino, u8, u64, usize)>> {
        let n = self.read_inode(dir)?;
        if n.kind != KIND_DIR {
            return Err(Error::NotADirectory);
        }
        let (ext, count) = self.dir_geometry(dir, &n)?;
        for lb in 0..count {
            let blk = find(&ext, lb).ok_or(Error::Corrupt("hole in a directory"))?;
            let b = self.cache.read(&mut self.disk, blk)?;
            let mut hit = None;
            Self::scan_block(b, |o, ino, _, nm, kind| {
                if ino != 0 && core::str::from_utf8(nm).is_ok_and(|s| names_equal(s, name)) {
                    hit = Some((ino, kind, blk, o));
                    true
                } else {
                    false
                }
            })?;
            if hit.is_some() {
                return Ok(hit);
            }
        }
        Ok(None)
    }

    /// Looks `name` up in `dir`.
    pub fn lookup(&mut self, dir: Ino, name: &str) -> Result<Option<(Ino, Kind)>> {
        match self.find_entry(dir, name)? {
            Some((ino, kind, _, _)) => Ok(Some((ino, Kind::from_code(u16::from(kind))?))),
            None => Ok(None),
        }
    }

    /// [`lookup`](Self::lookup), with the name as it is stored.
    pub fn lookup_stored(&mut self, dir: Ino, name: &str) -> Result<Option<(Ino, String)>> {
        let Some((ino, _, blk, off)) = self.find_entry(dir, name)? else { return Ok(None) };
        let mut stored = String::new();
        Self::scan_block(self.cache.read(&mut self.disk, blk)?, |o, _, _, nm, _| {
            if o == off {
                stored.push_str(core::str::from_utf8(nm).unwrap_or("?"));
            }
            o == off
        })?;
        Ok(Some((ino, stored)))
    }

    fn add_entry(&mut self, dir: Ino, name: &str, ino: Ino, kind: Kind) -> Result<()> {
        let need = dirent_size(name.len());
        let mut n = self.read_inode(dir)?;
        let (mut ext, count) = self.dir_geometry(dir, &n)?;
        for lb in 0..count {
            let blk = find(&ext, lb).ok_or(Error::Corrupt("hole in a directory"))?;
            let b = self.cache.read(&mut self.disk, blk)?;
            let mut slot = None;
            Self::scan_block(b, |o, eino, rec, nm, _| {
                if eino == 0 && rec >= need {
                    slot = Some((o, rec, 0));
                } else if eino != 0 && rec - dirent_size(nm.len()) >= need {
                    slot = Some((o, rec, dirent_size(nm.len())));
                }
                slot.is_some()
            })?;
            if let Some((o, rec, used)) = slot {
                let b = self.cache.meta(&mut self.disk, blk)?;
                if used == 0 {
                    write_dirent(b, o, ino, rec, name.as_bytes(), kind.code() as u8);
                } else {
                    set_dirent_len(b, o, used);
                    write_dirent(b, o + used, ino, rec - used, name.as_bytes(), kind.code() as u8);
                }
                return Ok(());
            }
        }
        // A new block at the end of the directory.
        if count >= u64::from(u32::MAX) {
            return Err(Error::NoSpace);
        }
        let goal = self.goal_for(dir, &ext, count);
        let (p, _) = self.alloc_blocks(goal, 1)?;
        Self::insert_extent(&mut ext, Extent { logical: count as u32, len: 1, physical: p });
        n.blocks += 1;
        if let Err(e) = self.store_extents(dir, &mut n, &ext) {
            let _ = self.free_blocks(p, 1);
            return Err(e);
        }
        let b = self.cache.fresh(&mut self.disk, p, State::Meta)?;
        write_dirent(b, 0, ino, BLOCK, name.as_bytes(), kind.code() as u8);
        n.size += BLOCK as u64;
        self.write_inode(dir, &n)
    }

    fn remove_entry(&mut self, blk: u64, off: usize) -> Result<()> {
        let b = self.cache.read(&mut self.disk, blk)?;
        let mut prev = None;
        let found = Self::scan_block(b, |o, _, rec, _, _| {
            if o == off {
                return true;
            }
            prev = Some((o, rec));
            false
        })?;
        if found.is_none() {
            return Err(Error::Corrupt("directory entry vanished"));
        }
        let b = self.cache.meta(&mut self.disk, blk)?;
        let (_, rec, _, _) = read_dirent(b, off);
        match prev {
            Some((po, prec)) => set_dirent_len(b, po, prec + rec),
            None => set_dirent_ino(b, off, 0),
        }
        Ok(())
    }

    /// The record length of the entry at `off` in directory block `blk`.
    fn dirent_rec(&mut self, blk: u64, off: usize) -> Result<usize> {
        Ok(read_dirent(self.cache.read(&mut self.disk, blk)?, off).1)
    }

    /// The entry at or after position `cookie` in `dir`, and the position of
    /// the next one. Positions stay valid while entries are added or removed.
    pub fn readdir(&mut self, dir: Ino, cookie: u64) -> Result<Option<(DirEntry, u64)>> {
        let n = self.read_inode(dir)?;
        if n.kind != KIND_DIR {
            return Err(Error::NotADirectory);
        }
        let (ext, count) = self.dir_geometry(dir, &n)?;
        let mut lb = cookie / BLOCK as u64;
        let mut from = (cookie % BLOCK as u64) as usize;
        while lb < count {
            let blk = find(&ext, lb).ok_or(Error::Corrupt("hole in a directory"))?;
            let b = self.cache.read(&mut self.disk, blk)?;
            let mut found = None;
            Self::scan_block(b, |o, ino, rec, nm, kind| {
                if o >= from && ino != 0 {
                    found = Some((ino, String::from(core::str::from_utf8(nm).unwrap_or("?")), kind, o + rec));
                    true
                } else {
                    false
                }
            })?;
            if let Some((ino, name, kind, next)) = found {
                let next = lb * BLOCK as u64 + next as u64;
                return Ok(Some((DirEntry { name, ino, kind: Kind::from_code(u16::from(kind))? }, next)));
            }
            lb += 1;
            from = 0;
        }
        Ok(None)
    }

    fn dir_is_empty(&mut self, dir: Ino) -> Result<bool> {
        Ok(self.readdir(dir, 0)?.is_none())
    }

    /// The directory containing `dir` (the root is its own parent).
    pub fn parent(&mut self, dir: Ino) -> Result<Ino> {
        let n = self.read_inode(dir)?;
        if n.kind != KIND_DIR {
            return Err(Error::NotADirectory);
        }
        Ok(n.parent)
    }

    // ------------------------------------------------- names and inodes ----

    /// Creates `name` in `dir`.
    pub fn create(&mut self, dir: Ino, name: &str, kind: Kind) -> Result<Ino> {
        self.guarded(|fs| fs.do_create(dir, name, kind))
    }

    fn do_create(&mut self, dir: Ino, name: &str, kind: Kind) -> Result<Ino> {
        check_name(name)?;
        self.begin(STEP_RESERVE)?;
        let d = self.read_inode(dir)?;
        if d.kind != KIND_DIR {
            return Err(Error::NotADirectory);
        }
        if d.links == 0 {
            // Deleted while open: nothing may be created in it.
            return Err(Error::NotFound);
        }
        if self.find_entry(dir, name)?.is_some() {
            return Err(Error::AlreadyExists);
        }
        let ino = self.alloc_inode()?;
        let now = self.now();
        let mut n = Inode::new(kind.code(), now);
        if kind == Kind::Dir {
            n.parent = dir;
            n.attributes = 0x10;
        } else {
            n.attributes = ATTR_ARCHIVE;
        }
        self.write_inode(ino, &n)?;
        self.add_entry(dir, name, ino, kind)?;
        let mut d = self.read_inode(dir)?;
        d.written = now;
        d.changed = now;
        self.write_inode(dir, &d)?;
        Ok(ino)
    }

    fn add_orphan(&mut self, ino: Ino, n: &mut Inode) {
        n.next_orphan = self.sb.orphans;
        self.sb.orphans = ino;
        self.sb_dirty = true;
    }

    fn remove_orphan(&mut self, ino: Ino) -> Result<()> {
        let n = self.read_inode(ino)?;
        // The rest of the list. A link that is no inode after the root (or
        // that leads back here) is damage: the list ends instead, and
        // whatever it was meant to lead to stays allocated for fsck to
        // report; the superblock never gets a head the next mount refuses.
        let next = if n.next_orphan != ino && self.sb.orphan_link_valid(n.next_orphan) { n.next_orphan } else { 0 };
        if self.sb.orphans == ino {
            self.sb.orphans = next;
            self.sb_dirty = true;
            return Ok(());
        }
        let mut cur = self.sb.orphans;
        let mut guard = 0;
        while cur != 0 && guard <= self.sb.inodes {
            let mut c = self.read_inode(cur)?;
            if c.next_orphan == ino {
                c.next_orphan = next;
                return self.write_inode(cur, &c);
            }
            cur = c.next_orphan;
            guard += 1;
        }
        Err(Error::Corrupt("orphan list"))
    }

    /// Frees an orphaned inode and everything it owns, in bounded steps.
    fn delete_inode(&mut self, ino: Ino) -> Result<()> {
        loop {
            self.begin(STEP_RESERVE)?;
            let mut n = self.read_inode(ino)?;
            let mut ext = self.extents(ino, &n)?;
            if ext.is_empty() && n.depth == 0 {
                break;
            }
            let done = self.free_tail_step(ino, &mut n, &mut ext, 0)?;
            // Sizes that match the blocks still mapped (a directory's must).
            n.size = n.size.min(ext.last().map_or(0, |e| e.end()) * BLOCK as u64);
            self.write_inode(ino, &n)?;
            if done {
                break;
            }
        }
        self.begin(8)?;
        self.remove_orphan(ino)?;
        self.free_inode(ino)
    }

    /// Deletes an inode whose last name just went. If that fails while the
    /// volume stays writable, the failed step is undone and the inode stays
    /// on the orphan list for the next mount: the name is gone either way.
    fn reap(&mut self, ino: Ino) -> Result<()> {
        match self.delete_inode(ino) {
            Err(e) if self.read_only => Err(e),
            Err(_) => {
                self.rollback_step();
                Ok(())
            }
            Ok(()) => Ok(()),
        }
    }

    /// Drops one link of `ino`; at zero it is deleted (now, or when its last
    /// open handle closes).
    fn drop_link(&mut self, ino: Ino) -> Result<bool> {
        if ino == ROOT {
            return Err(Error::Corrupt("a second link to the root"));
        }
        let mut n = self.read_inode(ino)?;
        if n.links == 0 {
            return Err(Error::Corrupt("link count"));
        }
        n.links -= 1;
        n.changed = self.now();
        if n.links > 0 {
            self.write_inode(ino, &n)?;
            return Ok(false);
        }
        self.add_orphan(ino, &mut n);
        self.write_inode(ino, &n)?;
        Ok(!self.open.contains_key(&ino))
    }

    /// Removes `name` from `dir`. A directory must be empty.
    pub fn unlink(&mut self, dir: Ino, name: &str) -> Result<()> {
        self.guarded(|fs| fs.do_unlink(dir, name))
    }

    fn do_unlink(&mut self, dir: Ino, name: &str) -> Result<()> {
        self.begin(STEP_RESERVE)?;
        let (ino, kind, blk, off) = self.find_entry(dir, name)?.ok_or(Error::NotFound)?;
        if ino == ROOT {
            return Err(Error::AccessDenied);
        }
        // The checks below go by the entry's kind: it must be the inode's.
        if self.read_inode(ino)?.kind != u16::from(kind) {
            return Err(Error::Corrupt("directory entry kind"));
        }
        if u16::from(kind) == KIND_DIR && !self.dir_is_empty(ino)? {
            return Err(Error::DirectoryNotEmpty);
        }
        self.remove_entry(blk, off)?;
        let now = self.now();
        let mut d = self.read_inode(dir)?;
        d.written = now;
        d.changed = now;
        self.write_inode(dir, &d)?;
        if self.drop_link(ino)? {
            self.reap(ino)?;
        }
        Ok(())
    }

    /// Moves `from_dir/from` to `to_dir/to`. An existing target is replaced
    /// if `replace` is set (a directory only by an empty directory).
    ///
    /// The new name is added before an old one is removed, and a replaced
    /// target loses its link only after that, so a failure (a full directory
    /// on a full volume, say) leaves both names as they were.
    pub fn rename(&mut self, from_dir: Ino, from: &str, to_dir: Ino, to: &str, replace: bool) -> Result<()> {
        self.guarded(|fs| fs.do_rename(from_dir, from, to_dir, to, replace))
    }

    fn do_rename(&mut self, from_dir: Ino, from: &str, to_dir: Ino, to: &str, replace: bool) -> Result<()> {
        check_name(to)?;
        self.begin(2 * STEP_RESERVE)?;
        let (src, skind, sblk, soff) = self.find_entry(from_dir, from)?.ok_or(Error::NotFound)?;
        let src_kind = Kind::from_code(u16::from(skind))?;
        if self.read_inode(src)?.kind != u16::from(skind) {
            return Err(Error::Corrupt("directory entry kind"));
        }
        let td = self.read_inode(to_dir)?;
        if td.kind != KIND_DIR {
            return Err(Error::NotADirectory);
        }
        if td.links == 0 {
            return Err(Error::NotFound);
        }
        if src_kind == Kind::Dir {
            // Not into itself or below itself.
            let mut d = to_dir;
            let mut guard = 0;
            loop {
                if d == src {
                    return Err(Error::InvalidArgument);
                }
                if d == ROOT || guard > self.sb.inodes {
                    break;
                }
                d = self.parent(d)?;
                guard += 1;
            }
        }
        let mut victim = None;
        if let Some((dst, dkind, dblk, doff)) = self.find_entry(to_dir, to)? {
            if dst == src {
                // Both names already lead to it: nothing to do, unless this
                // is the same entry under another spelling (renamed below).
                if from_dir != to_dir || from == to {
                    return Ok(());
                }
            } else {
                if !replace {
                    return Err(Error::AlreadyExists);
                }
                if dst == ROOT {
                    return Err(Error::AccessDenied);
                }
                if self.read_inode(dst)?.kind != u16::from(dkind) {
                    return Err(Error::Corrupt("directory entry kind"));
                }
                match (src_kind, u16::from(dkind)) {
                    (Kind::File, KIND_DIR) => return Err(Error::IsADirectory),
                    (Kind::Dir, KIND_FILE) => return Err(Error::NotADirectory),
                    (Kind::Dir, _) if !self.dir_is_empty(dst)? => return Err(Error::DirectoryNotEmpty),
                    _ => {}
                }
                victim = Some((dst, dblk, doff));
            }
        }
        // The new name first: in the replaced entry or the source's own (same
        // directory) if it fits there, else wherever add_entry finds room.
        let need = dirent_size(to.len());
        let mut placed = None;
        if let Some((_, dblk, doff)) = victim {
            if self.dirent_rec(dblk, doff)? >= need {
                placed = Some((dblk, doff));
            }
        }
        if placed.is_none() && from_dir == to_dir && self.dirent_rec(sblk, soff)? >= need {
            placed = Some((sblk, soff));
        }
        match placed {
            Some((blk, off)) => {
                let b = self.cache.meta(&mut self.disk, blk)?;
                let rec = read_dirent(b, off).1;
                write_dirent(b, off, src, rec, to.as_bytes(), src_kind.code() as u8);
            }
            None => self.add_entry(to_dir, to, src, src_kind)?,
        }
        // Then the old names (add_entry never moves an entry, so their
        // positions still hold).
        if placed != Some((sblk, soff)) {
            self.remove_entry(sblk, soff)?;
        }
        let mut doomed = None;
        if let Some((dst, dblk, doff)) = victim {
            if placed != Some((dblk, doff)) {
                self.remove_entry(dblk, doff)?;
            }
            if self.drop_link(dst)? {
                doomed = Some(dst);
            }
        }
        let now = self.now();
        if src_kind == Kind::Dir && from_dir != to_dir {
            let mut n = self.read_inode(src)?;
            n.parent = to_dir;
            n.changed = now;
            self.write_inode(src, &n)?;
        }
        for d in [from_dir, to_dir] {
            let mut n = self.read_inode(d)?;
            n.written = now;
            n.changed = now;
            self.write_inode(d, &n)?;
        }
        if let Some(v) = doomed {
            self.reap(v)?;
        }
        Ok(())
    }

    /// Notes an open handle to `ino` (keeps it alive after its last name is
    /// removed).
    pub fn open(&mut self, ino: Ino) {
        *self.open.entry(ino).or_insert(0) += 1;
    }

    /// Drops an open handle; deletes the inode if it was the last handle of
    /// a file whose names are all gone.
    pub fn close(&mut self, ino: Ino) -> Result<()> {
        let left = match self.open.get_mut(&ino) {
            Some(c) => {
                *c -= 1;
                *c
            }
            None => return Ok(()),
        };
        if left == 0 {
            self.open.remove(&ino);
            if self.read_inode(ino)?.links == 0 {
                return self.guarded(|fs| fs.delete_inode(ino));
            }
        }
        Ok(())
    }

    /// Resolves a path of `/`-separated names from the root.
    pub fn resolve(&mut self, path: &str) -> Result<Ino> {
        let mut ino = ROOT;
        for part in path.split(['/', '\\']).filter(|p| !p.is_empty()) {
            ino = match part {
                "." => ino,
                ".." => self.parent(ino)?,
                _ => self.lookup(ino, part)?.ok_or(Error::NotFound)?.0,
            };
        }
        Ok(ino)
    }
}
