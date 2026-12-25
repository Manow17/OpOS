//! Volumes, open files and paths.
//!
//! At boot every disk's GPT is read and the OpFS and FAT partitions (EFI
//! system and basic data) on it are mounted. OpFS and FAT data volumes get
//! drive letters, the OpFS volume on the disk OpOS booted from being `C:`.
//! EFI system partitions, and partitions marked "no drive letter" or
//! hidden, get none, as on Windows, so programs cannot reach the boot
//! files. Each volume sits behind a sleeping lock, so operations on one
//! volume run one at a time.
//!
//! All handles to one file share a [`Node`]: its current path (a rename
//! through any handle updates it for all), its delete-pending flag and its
//! share access. A file marked for deletion is removed when its last handle
//! closes and cannot be opened again until then; a rename never replaces
//! an open file and never moves a directory with files open below it.
//! These are the Windows rules.
//!
//! Paths inside a volume use `\` between names. The system-call layer turns
//! NT paths (`\??\C:\dir\file`) into (volume, path).

pub mod install;
pub mod locks;
pub mod system;
mod watch;

use crate::drivers::block::{self, BlockDevice};
use crate::sched::Mutex;
use crate::sync::SpinLock;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use opos_storage::fat::{self, EntryRef, Fat, FatType};
use opos_storage::gpt::{self, Guid};
use opos_storage::opfs::{self, Ino, Opfs};
use opos_storage::{Disk, Error, Part, Result};
use watch::Action;

/// A block device as seen by the storage crate.
///
/// The file systems may hand it any buffer (FAT writes whole sectors
/// straight from a caller's data, at any offset), but controllers need
/// DMA buffers aligned (NVMe to 4 bytes, AHCI to 2): unaligned ones go
/// through an aligned bounce buffer, at most 64 KiB at a time.
pub struct KernelDisk(pub Arc<dyn BlockDevice>);

/// Alignment that every disk driver accepts for a DMA buffer.
const DMA_ALIGN: usize = 8;
/// Largest bounce buffer.
const BOUNCE: usize = 64 * 1024;

impl KernelDisk {
    /// An 8-byte-aligned buffer of `len` bytes (as u64 words).
    fn bounce(len: usize) -> Result<Vec<u64>> {
        let mut v = Vec::new();
        v.try_reserve_exact(len.div_ceil(8)).map_err(|_| Error::NoMemory)?;
        v.resize(len.div_ceil(8), 0);
        Ok(v)
    }

    /// Whole sectors per bounce piece.
    fn piece(&self, len: usize) -> usize {
        let ss = self.0.sector_size().max(1) as usize;
        len.min((BOUNCE / ss).max(1) * ss)
    }
}

fn as_bytes(v: &mut [u64]) -> &mut [u8] {
    // SAFETY: u64 has no invalid bit patterns and no padding; the length
    // covers exactly the words' bytes.
    unsafe { core::slice::from_raw_parts_mut(v.as_mut_ptr().cast(), v.len() * 8) }
}

impl Disk for KernelDisk {
    fn sector_size(&self) -> u32 {
        self.0.sector_size()
    }
    fn sectors(&self) -> u64 {
        self.0.sectors()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()> {
        if (buf.as_ptr() as usize).is_multiple_of(DMA_ALIGN) {
            return self.0.read(lba, buf).map_err(|_| Error::Io);
        }
        let ss = self.0.sector_size().max(1) as u64;
        let piece = self.piece(buf.len());
        let mut words = Self::bounce(piece)?;
        let tmp = as_bytes(&mut words);
        let mut done = 0;
        while done < buf.len() {
            let n = piece.min(buf.len() - done);
            self.0.read(lba + done as u64 / ss, &mut tmp[..n]).map_err(|_| Error::Io)?;
            buf[done..done + n].copy_from_slice(&tmp[..n]);
            done += n;
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<()> {
        if (buf.as_ptr() as usize).is_multiple_of(DMA_ALIGN) {
            return self.0.write(lba, buf).map_err(|_| Error::Io);
        }
        let ss = self.0.sector_size().max(1) as u64;
        let piece = self.piece(buf.len());
        let mut words = Self::bounce(piece)?;
        let tmp = as_bytes(&mut words);
        let mut done = 0;
        while done < buf.len() {
            let n = piece.min(buf.len() - done);
            tmp[..n].copy_from_slice(&buf[done..done + n]);
            self.0.write(lba + done as u64 / ss, &tmp[..n]).map_err(|_| Error::Io)?;
            done += n;
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        self.0.flush().map_err(|_| Error::Io)
    }
}

pub type PartDisk = Part<KernelDisk>;

pub enum FsKind {
    Opfs(Opfs<PartDisk>),
    Fat(Fat<PartDisk>),
    /// The system's own files, in memory and read-only ([`system`]).
    System,
}

// NT access rights and share modes that decide sharing.
pub const READ_DATA: u32 = 0x0001;
pub const WRITE_DATA: u32 = 0x0002;
pub const APPEND_DATA: u32 = 0x0004;
pub const EXECUTE: u32 = 0x0020;
pub const DELETE: u32 = 0x0001_0000;
pub const SHARE_READ: u32 = 1;
pub const SHARE_WRITE: u32 = 2;
pub const SHARE_DELETE: u32 = 4;
pub const SHARE_ALL: u32 = SHARE_READ | SHARE_WRITE | SHARE_DELETE;

/// The rights an open asks for and what it lets other opens do.
#[derive(Clone, Copy, Debug)]
pub struct Access {
    /// NT access mask (generic rights already mapped).
    pub rights: u32,
    /// FILE_SHARE_* bits.
    pub share: u32,
    /// An open by a program: the read-only attribute is enforced.
    pub nt: bool,
    /// MAXIMUM_ALLOWED was asked for: rights a read-only file refuses are
    /// dropped instead of failing the open.
    pub max_allowed: bool,
}

impl Access {
    /// What the kernel itself uses: every right, sharing everything.
    pub const KERNEL: Access = Access { rights: 0x001F_01FF, share: SHARE_ALL, nt: false, max_allowed: false };

    /// (reads, writes, deletes) for share-access accounting.
    fn kinds(&self) -> (bool, bool, bool) {
        (self.rights & (READ_DATA | EXECUTE) != 0, self.rights & (WRITE_DATA | APPEND_DATA) != 0, self.rights & DELETE != 0)
    }
}

/// FILE_ATTRIBUTE_READONLY.
const ATTR_READONLY: u32 = 0x01;
const ATTR_ARCHIVE: u32 = 0x20;

/// The key of a node that no longer names a file (after a FAT rename that
/// failed half-way): it finds nothing on either file system.
const DETACHED: u64 = u64::MAX;

/// Share-access state of a file, as IoCheckShareAccess keeps it.
#[derive(Default)]
struct Share {
    opens: u32,
    readers: u32,
    writers: u32,
    deleters: u32,
    shared_read: u32,
    shared_write: u32,
    shared_delete: u32,
}

impl Share {
    fn allows(&self, a: &Access) -> bool {
        let (r, w, d) = a.kinds();
        if !(r || w || d) {
            return true; // attribute-only opens take part in no sharing
        }
        let (sr, sw, sd) = (a.share & SHARE_READ != 0, a.share & SHARE_WRITE != 0, a.share & SHARE_DELETE != 0);
        !((r && self.shared_read < self.opens)
            || (w && self.shared_write < self.opens)
            || (d && self.shared_delete < self.opens)
            || (self.readers > 0 && !sr)
            || (self.writers > 0 && !sw)
            || (self.deleters > 0 && !sd))
    }

    fn update(&mut self, a: &Access, add: bool) {
        let (r, w, d) = a.kinds();
        if !(r || w || d) {
            return;
        }
        let f = |v: &mut u32, on: bool| {
            if on {
                *v = if add { *v + 1 } else { v.saturating_sub(1) };
            }
        };
        f(&mut self.opens, true);
        f(&mut self.readers, r);
        f(&mut self.writers, w);
        f(&mut self.deleters, d);
        f(&mut self.shared_read, a.share & SHARE_READ != 0);
        f(&mut self.shared_write, a.share & SHARE_WRITE != 0);
        f(&mut self.shared_delete, a.share & SHARE_DELETE != 0);
    }
}

/// What every handle to one file or directory shares.
pub struct Node {
    /// The file's identity on its volume: its inode (OpFS) or the key of
    /// its directory entry (FAT; 0 for the root). A FAT rename moves the
    /// entry and so changes it.
    key: AtomicU64,
    /// Volume-relative path, kept current by renames (at most
    /// MAX_PATH_UNITS units; shared, so reading it copies a pointer). On FAT
    /// it holds the names as stored, whichever alias (8.3 name, other case)
    /// was opened.
    path: SpinLock<Arc<str>>,
    /// Set by FileDispositionInformation, or when a delete-on-close handle
    /// closes: the file goes when its last handle closes.
    delete_pending: AtomicBool,
    share: SpinLock<Share>,
    handles: AtomicU32,
    /// Appends to the file run one at a time.
    append: Mutex<()>,
    /// Orders writes, size changes and the reads that bring pages of a
    /// mapped file into memory, so a page read in can never miss a write.
    data: Mutex<()>,
    /// The file's pages in memory while sections map it (one segment per
    /// file, shared by all its sections, as on Windows): reads and writes
    /// through handles go through it too, so they agree with the views.
    mapped: SpinLock<Option<Arc<crate::mm::section::Segment>>>,
    /// Byte-range locks.
    locks: Arc<locks::Locks>,
}

impl Node {
    fn new(key: u64, path: Arc<str>) -> Self {
        Node {
            key: AtomicU64::new(key),
            path: SpinLock::new(path),
            delete_pending: AtomicBool::new(false),
            share: SpinLock::new(Share::default()),
            handles: AtomicU32::new(0),
            append: Mutex::new(()),
            data: Mutex::new(()),
            mapped: SpinLock::new(None),
            locks: locks::Locks::new(),
        }
    }
}

pub struct Volume {
    /// None for EFI system partitions and partitions marked "no drive
    /// letter" or hidden.
    pub letter: Option<char>,
    pub disk: usize,
    /// The partition's index in its disk's GPT.
    pub index: usize,
    pub partition: Guid,
    pub label: String,
    pub sector_size: u32,
    pub fat: bool,
    /// Bytes of memory the FAT volume's allocation table keeps (0 for
    /// OpFS), counted in the budget of all FAT volumes.
    table_bytes: u64,
    pub fs: Mutex<FsKind>,
    /// Open files by identity. Used only with `fs` held; a sleeping lock,
    /// so walking it never keeps interrupts off.
    nodes: Mutex<BTreeMap<u64, Arc<Node>>>,
    /// The directories watched for changes.
    pub watches: watch::Watches,
}

impl Drop for Volume {
    fn drop(&mut self) {
        FAT_TABLES.fetch_sub(self.table_bytes, Ordering::AcqRel);
    }
}

/// Memory kept by the allocation tables of all mounted FAT volumes.
static FAT_TABLES: AtomicU64 = AtomicU64::new(0);

/// How much more table memory a FAT volume may take: all FAT volumes
/// together keep at most an eighth of RAM, and never more than half of
/// what is free (an untrusted disk can list hundreds of partitions).
fn fat_budget() -> u64 {
    let st = crate::mm::pmm::stats();
    (st.managed / 8).saturating_sub(FAT_TABLES.load(Ordering::Acquire)).min(st.free / 2)
}

/// Memory the allocation tables of mounted FAT volumes keep (tests).
pub fn fat_table_bytes() -> u64 {
    FAT_TABLES.load(Ordering::Acquire)
}

/// Most volumes mounted from one disk.
const MAX_VOLUMES_PER_DISK: usize = 128;
/// Longest volume-relative path kept for an open file (UTF-16 units, as
/// NT allows).
const MAX_PATH_UNITS: usize = 32_767;

impl Volume {
    /// "C:", or "disk0#1" for a volume without a letter.
    pub fn name(&self) -> String {
        match self.letter {
            Some(l) => format!("{l}:"),
            None => format!("disk{}#{}", self.disk, self.index),
        }
    }

    pub fn kind_name(&self) -> &'static str {
        match &*self.fs.lock() {
            FsKind::Opfs(_) => "OpFS",
            FsKind::Fat(f) => match f.kind {
                FatType::Fat12 => "FAT12",
                FatType::Fat16 => "FAT16",
                FatType::Fat32 => "FAT32",
            },
            FsKind::System => "OpFS",
        }
    }

    /// (total, free) bytes.
    pub fn space(&self) -> (u64, u64) {
        match &*self.fs.lock() {
            FsKind::Opfs(f) => {
                let i = f.info();
                (i.blocks * opfs::BLOCK as u64, i.free_blocks * opfs::BLOCK as u64)
            }
            FsKind::Fat(f) => {
                let c = u64::from(f.cluster_bytes());
                (u64::from(f.total_clusters()) * c, u64::from(f.free_clusters()) * c)
            }
            FsKind::System => (system::size(), 0),
        }
    }

    /// Makes everything written so far durable.
    pub fn flush(&self) -> Result<()> {
        match &mut *self.fs.lock() {
            FsKind::Opfs(f) => f.commit(),
            FsKind::Fat(f) => f.flush(),
            FsKind::System => Ok(()),
        }
    }

    /// Fails if an existing file `key` cannot be opened with `a` now.
    fn check_open(&self, key: u64, a: &Access) -> Result<()> {
        if let Some(n) = self.nodes.lock().get(&key) {
            if n.delete_pending.load(Ordering::Acquire) {
                return Err(Error::DeletePending);
            }
            if !n.share.lock().allows(a) {
                return Err(Error::SharingViolation);
            }
        }
        Ok(())
    }

    fn is_open(&self, key: u64) -> bool {
        self.nodes.lock().contains_key(&key)
    }

    /// Fails if directory `key` is marked for deletion (nothing may be
    /// created or moved into it).
    fn check_parent(&self, key: u64) -> Result<()> {
        match self.nodes.lock().get(&key) {
            Some(n) if n.delete_pending.load(Ordering::Acquire) => Err(Error::DeletePending),
            _ => Ok(()),
        }
    }
}

static VOLUMES: SpinLock<Vec<Arc<Volume>>> = SpinLock::new(Vec::new());

pub fn volumes() -> Vec<Arc<Volume>> {
    VOLUMES.lock().clone()
}

pub fn volume(letter: char) -> Option<Arc<Volume>> {
    let l = letter.to_ascii_uppercase();
    VOLUMES.lock().iter().find(|v| v.letter == Some(l)).cloned()
}

/// The volume whose partition has the GUID `text`. One without a letter is
/// not told: programs cannot reach it.
pub fn volume_by_guid(text: &str) -> Option<Arc<Volume>> {
    VOLUMES.lock().iter().find(|v| v.letter.is_some() && format!("{}", v.partition).eq_ignore_ascii_case(text)).cloned()
}

/// The clock the file systems stamp files with.
pub fn clock() -> u64 {
    crate::time::now_filetime()
}

fn next_letter(taken: &[char]) -> Option<char> {
    ('C'..='Z').find(|c| !taken.contains(c))
}

/// GPT attributes of basic data partitions (as Windows reads them).
const GPT_NO_DRIVE_LETTER: u64 = 1 << 63;
const GPT_HIDDEN: u64 = 1 << 62;

/// Mounts one partition, if it holds a file system OpOS understands.
fn mount_partition(disk: usize, dev: &Arc<dyn BlockDevice>, p: &gpt::Partition) -> Option<(FsKind, String)> {
    let part = || Part { disk: KernelDisk(dev.clone()), start: p.first_lba, len: p.sectors() };
    if p.type_guid == gpt::OPFS {
        match Opfs::mount(part(), clock) {
            Ok(f) => {
                let label = f.info().label;
                return Some((FsKind::Opfs(f), label));
            }
            Err(e) => kwarn!("disk{disk}: OpFS partition {}: {:?}", p.unique_guid, e),
        }
    } else if p.type_guid == gpt::ESP || p.type_guid == gpt::BASIC_DATA {
        match Fat::mount_limited(part(), clock, fat_budget()) {
            Ok(f) => {
                let label = f.label.clone();
                return Some((FsKind::Fat(f), label));
            }
            Err(e) => {
                if p.type_guid == gpt::ESP {
                    kwarn!("disk{disk}: EFI system partition: {:?}", e);
                }
            }
        }
    }
    None
}

/// Mounts the volumes of `disk` that are not mounted yet. OpFS volumes come
/// first (the boot disk's gets `C:`), FAT volumes after.
pub fn mount_disk(disk: usize) -> usize {
    let Some(dev) = block::disks().get(disk).cloned() else { return 0 };
    let table = match gpt::read(&mut KernelDisk(dev.clone())) {
        Ok(Some(t)) => t,
        Ok(None) => return 0,
        Err(e) => {
            kwarn!("disk{disk}: reading the partition table: {:?}", e);
            return 0;
        }
    };
    if table.used_backup {
        kwarn!("disk{disk}: primary GPT damaged, using the backup");
    }
    let mut parts: Vec<(usize, gpt::Partition)> = table.partitions.iter().cloned().enumerate().collect();
    parts.sort_by_key(|(_, p)| u8::from(p.type_guid != gpt::OPFS));
    let mut n = 0;
    let mut ranges: Vec<(u64, u64)> = Vec::new();
    for (index, p) in &parts {
        if VOLUMES.lock().iter().any(|v| v.partition == p.unique_guid) {
            continue;
        }
        if n >= MAX_VOLUMES_PER_DISK {
            kwarn!("disk{disk}: more than {MAX_VOLUMES_PER_DISK} volumes; the rest are not mounted");
            break;
        }
        // A partition that overlaps one already mounted is damage (or an
        // attack): skip it.
        if ranges.iter().any(|&(a, b)| p.first_lba <= b && a <= p.last_lba) {
            kwarn!("disk{disk}: partition {} overlaps another; not mounted", p.unique_guid);
            continue;
        }
        if let Some((fs, label)) = mount_partition(disk, &dev, p) {
            ranges.push((p.first_lba, p.last_lba));
            let lettered = p.type_guid != gpt::ESP && p.attributes & (GPT_NO_DRIVE_LETTER | GPT_HIDDEN) == 0;
            let fat = matches!(fs, FsKind::Fat(_));
            let table_bytes = if let FsKind::Fat(f) = &fs { f.table_bytes() } else { 0 };
            FAT_TABLES.fetch_add(table_bytes, Ordering::AcqRel);
            let mut vols = VOLUMES.lock();
            let taken: Vec<char> = vols.iter().filter_map(|v| v.letter).collect();
            vols.push(Arc::new(Volume {
                letter: if lettered { next_letter(&taken) } else { None },
                disk,
                index: *index,
                partition: p.unique_guid,
                label,
                sector_size: dev.sector_size(),
                fat,
                table_bytes,
                fs: Mutex::new(fs),
                nodes: Mutex::new(BTreeMap::new()),
                watches: watch::Watches::new(),
            }));
            n += 1;
        }
    }
    n
}

/// Mounts every volume: the boot disk first, so its OpFS volume is `C:`.
pub fn mount_all() -> usize {
    let disks = block::disks();
    let boot = Guid(crate::boot::data().boot_partition_guid);
    let mut order: Vec<usize> = (0..disks.len()).collect();
    if !boot.is_zero() {
        if let Some(i) = order.iter().position(|&d| {
            matches!(gpt::read(&mut KernelDisk(disks[d].clone())), Ok(Some(t)) if t.partitions.iter().any(|p| p.unique_guid == boot))
        }) {
            let d = order.remove(i);
            order.insert(0, d);
        }
    }
    order.into_iter().map(mount_disk).sum()
}

/// Unmounts every volume of `disk` (they must not be in use). Returns false
/// if one is still open.
pub fn unmount_disk(disk: usize) -> bool {
    let mut vols = VOLUMES.lock();
    if vols.iter().any(|v| v.disk == disk && Arc::strong_count(v) > 1) {
        return false;
    }
    let gone: Vec<Arc<Volume>> = vols.iter().filter(|v| v.disk == disk).cloned().collect();
    vols.retain(|v| v.disk != disk);
    drop(vols);
    for v in gone {
        let _ = v.flush();
    }
    true
}

/// Takes the volumes of a disk that went away (a USB disk unplugged) out
/// of the list, even while files are open on them: their drive letters
/// are free again, and handles still open fail. Returns how many.
pub fn forget_disk(disk: usize) -> usize {
    let mut vols = VOLUMES.lock();
    let gone: Vec<Arc<Volume>> = vols.iter().filter(|v| v.disk == disk).cloned().collect();
    vols.retain(|v| v.disk != disk);
    drop(vols);
    gone.len()
}

// ------------------------------------------------------------- paths ----

/// Names of a volume-relative path ("" or "\" is the root). "." is
/// dropped and ".." takes back a level (never above the root).
pub fn components(path: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for c in path.split(['\\', '/']) {
        match c {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// A directory on the way that is missing (or a file) is a different
/// error from a missing last name.
fn on_the_way(e: Error) -> Error {
    match e {
        Error::NotFound | Error::NotADirectory => Error::PathNotFound,
        e => e,
    }
}

/// The directory at `names` below directory `start` (every name must be a
/// directory).
fn opfs_walk(f: &mut Opfs<PartDisk>, start: Ino, names: &[&str]) -> Result<Ino> {
    let mut ino = start;
    for n in names {
        ino = match f.lookup(ino, n)? {
            Some((x, opfs::Kind::Dir)) => x,
            Some(_) => return Err(Error::NotADirectory),
            None => return Err(Error::NotFound),
        };
    }
    Ok(ino)
}

/// The directory at `names` below directory `start` (every name must be a
/// directory). `stored` gets each directory's name as stored, whichever
/// alias was given; `units` counts the length of the path they make, and
/// the walk stops once it would pass MAX_PATH_UNITS (8.3 aliases can make
/// a short path name a very long one).
fn fat_walk(f: &mut Fat<PartDisk>, start: fat::Node, names: &[&str], stored: &mut Vec<String>, units: &mut usize) -> Result<fat::Node> {
    let mut n = start;
    for name in names {
        n = f.lookup(&n, name)?.ok_or(Error::NotFound)?;
        if !n.dir {
            return Err(Error::NotADirectory);
        }
        *units += n.name.encode_utf16().count() + 1;
        if *units > MAX_PATH_UNITS {
            return Err(Error::InvalidName);
        }
        stored.push(n.name.clone());
    }
    Ok(n)
}

/// `prefix` and `names` joined with `\`, at most MAX_PATH_UNITS units,
/// allocated fallibly.
fn join_path<S: AsRef<str>>(prefix: &str, names: &[S]) -> Result<String> {
    let mut units = prefix.encode_utf16().count();
    let mut bytes = prefix.len();
    for n in names {
        units += n.as_ref().encode_utf16().count() + 1;
        bytes += n.as_ref().len() + 1;
    }
    if units > MAX_PATH_UNITS + 1 {
        return Err(Error::InvalidName);
    }
    let mut out = String::new();
    out.try_reserve_exact(bytes).map_err(|_| Error::NoMemory)?;
    out.push_str(prefix);
    for n in names {
        if !out.is_empty() {
            out.push('\\');
        }
        out.push_str(n.as_ref());
    }
    Ok(out)
}

/// A path a program's open file will keep: refused when it would eat into
/// the kernel's reserve.
fn check_kept(path: &str, access: &Access) -> Result<()> {
    if access.nt && !crate::mm::pmm::user_headroom(path.len().div_ceil(crate::mm::PAGE_SIZE as usize) * 2 + 2) {
        return Err(Error::NoMemory);
    }
    Ok(())
}

fn fat_key(n: &fat::Node) -> u64 {
    n.entry.map_or(0, EntryRef::key)
}

fn fat_entry(key: u64) -> EntryRef {
    let k = key - 1;
    EntryRef { dir: (k >> 32) as u32, index: k as u32 }
}

/// Whether `path` lies below the directory whose names are `dir` (without
/// allocating).
fn is_below(path: &str, dir: &[&str]) -> bool {
    let mut it = path.split('\\').filter(|c| !c.is_empty());
    dir.iter().all(|d| it.next().is_some_and(|a| opfs::names_equal(a, d))) && it.next().is_some()
}

// ------------------------------------------------------------- files ----

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Disposition {
    /// Open an existing file.
    Open,
    /// Create a new file; fail if it exists.
    Create,
    /// Open, or create if missing.
    OpenIf,
    /// Open and truncate; fail if missing.
    Overwrite,
    /// Open and truncate, or create.
    OverwriteIf,
    /// Replace an existing file with a new one, or create.
    Supersede,
}

/// What [`open`] did.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Opened {
    Opened,
    Created,
    Overwritten,
    Superseded,
}

#[derive(Clone, Debug)]
pub struct Info {
    pub dir: bool,
    pub size: u64,
    pub allocated: u64,
    pub attributes: u32,
    pub created: u64,
    pub accessed: u64,
    pub written: u64,
    pub changed: u64,
    pub links: u32,
}

#[derive(Clone, Debug)]
pub struct DirEntry {
    pub name: String,
    pub info: Info,
}

/// State of a directory enumeration through a handle.
pub struct Scan {
    pub cookie: u64,
    pub pattern: String,
    /// "." and ".." still to report (2, 1, then 0).
    pub dots: u8,
    pub returned: bool,
}

pub struct File {
    pub volume: Arc<Volume>,
    node: Arc<Node>,
    pub dir: bool,
    pub position: AtomicU64,
    /// FILE_DELETE_ON_CLOSE: closing this handle marks the file for
    /// deletion.
    pub delete_on_close: AtomicBool,
    /// Delete-on-close set with FILE_DISPOSITION_IGNORE_READONLY_ATTRIBUTE.
    pub delete_ignore_readonly: AtomicBool,
    /// Access granted to the handle (NT access mask).
    pub access: AtomicU32,
    /// FileModeInformation flags (set by the system-call layer).
    pub mode: AtomicU32,
    /// The access and sharing this handle counts in its node.
    counted: Access,
    pub scan: SpinLock<Option<Scan>>,
    /// Held across a read or write through this handle, so its file
    /// position is used and moved by one operation at a time.
    pub io: Mutex<()>,
    /// The file object's I/O state (its event, completion port).
    pub fio: crate::io::FileIo,
    /// This handle changed the file system (FAT volumes are flushed when
    /// such a handle closes).
    modified: AtomicBool,
    /// This handle wrote to the file, which is marked for archiving when the
    /// handle is flushed or closed, unless attributes are set before (as NTFS
    /// does; pages written through a mapping mark nothing).
    archive_due: AtomicBool,
    /// What was written through this handle and those who watch the directory
    /// do not know yet (FILE_NOTIFY_CHANGE_ bits).
    untold: AtomicU32,
    /// What this handle watches, if it is a directory's.
    watch: Mutex<Option<Arc<watch::Watch>>>,
    closed: AtomicBool,
    /// The last write time this handle keeps (0: none): set explicitly
    /// through it (FileBasicInformation, a time or -1), writes and size
    /// changes through it leave the time as it is, as NTFS does.
    pub kept_write_time: AtomicU64,
}

impl Drop for File {
    fn drop(&mut self) {
        let _ = self.close_inner();
    }
}

fn opfs_info(s: &opfs::Stat) -> Info {
    Info {
        dir: s.kind == opfs::Kind::Dir,
        size: s.size,
        allocated: s.blocks * opfs::BLOCK as u64,
        attributes: s.attributes,
        created: s.created,
        accessed: s.accessed,
        written: s.written,
        changed: s.changed,
        links: u32::from(s.links),
    }
}

fn fat_info(f: &Fat<PartDisk>, n: &fat::Node) -> Info {
    let c = u64::from(f.cluster_bytes());
    Info {
        dir: n.dir,
        size: u64::from(n.size),
        allocated: u64::from(n.size).div_ceil(c) * c,
        attributes: u32::from(n.attributes) & 0x37,
        created: n.created,
        accessed: n.accessed,
        written: n.written,
        changed: n.written,
        links: 1,
    }
}

/// Opens or creates `path` on `vol` for the kernel's own use (every right,
/// sharing everything, the read-only attribute not enforced). `dir`:
/// Some(true) requires a directory, Some(false) a file; `create_dir` makes
/// new objects directories.
pub fn open(vol: &Arc<Volume>, path: &str, disp: Disposition, dir: Option<bool>, create_dir: bool) -> Result<(Arc<File>, Opened)> {
    open_as(vol, path, disp, dir, create_dir, Access::KERNEL)
}

/// [`open`] with the rights and sharing of an NT open. Before anything is
/// truncated it fails:
/// - with SharingViolation when other handles exclude the open, counting
///   the write or delete that overwriting or superseding implies, as
///   Windows does;
/// - with DeletePending when the file, or the directory it would be
///   created in, is marked for deletion;
/// - with AccessDenied, for programs, when it would write to or overwrite
///   a read-only file.
pub fn open_as(vol: &Arc<Volume>, path: &str, disp: Disposition, dir: Option<bool>, create_dir: bool, access: Access) -> Result<(Arc<File>, Opened)> {
    open_at(vol, None, path, disp, dir, create_dir, access)
}

/// [`open_as`] relative to the open file `root` when one is given (NT's
/// RootDirectory): the walk starts at that file itself, found by its
/// identity under the volume lock, so a rename in between cannot send it
/// elsewhere. An empty `path` opens `root`'s own file again (ReOpenFile).
pub fn open_at(vol: &Arc<Volume>, root: Option<&File>, path: &str, disp: Disposition, dir: Option<bool>, create_dir: bool, access: Access) -> Result<(Arc<File>, Opened)> {
    open_with(vol, root, path, disp, dir, create_dir, access, 0)
}

/// [`open_at`] with the attributes the caller gives a file it makes: with
/// [`Disposition::OverwriteIf`] an existing hidden or system file is not
/// overwritten unless they say so too (Windows's ERROR_ACCESS_DENIED for
/// CREATE_ALWAYS).
#[allow(clippy::too_many_arguments)]
pub fn open_with(vol: &Arc<Volume>, root: Option<&File>, path: &str, disp: Disposition, dir: Option<bool>, create_dir: bool, access: Access, attributes: u32) -> Result<(Arc<File>, Opened)> {
    let names = components(path);
    let mut guard = vol.fs.lock();
    let base: Option<(u64, Arc<str>)> = match root {
        None => None,
        Some(r) => {
            if !Arc::ptr_eq(&r.volume, vol) {
                return Err(Error::InvalidArgument);
            }
            let k = r.node.key.load(Ordering::Acquire);
            if k == DETACHED {
                return Err(Error::PathNotFound);
            }
            if !names.is_empty() && !r.dir {
                return Err(Error::InvalidArgument);
            }
            Some((k, r.node.path.lock().clone()))
        }
    };
    let prefix: &str = base.as_ref().map_or("", |b| &b.1);
    let check_kind = |is_dir: bool| match dir {
        Some(true) if !is_dir => Err(Error::NotADirectory),
        Some(false) if is_dir => Err(Error::IsADirectory),
        _ => Ok(()),
    };
    let truncates = matches!(disp, Disposition::Overwrite | Disposition::OverwriteIf | Disposition::Supersede);
    // HIDDEN and SYSTEM that CREATE_ALWAYS must repeat to overwrite.
    let kept_from = |old: u32| if disp == Disposition::OverwriteIf && old & 0x6 & !attributes != 0 { Err(Error::AccessDenied) } else { Ok(()) };
    // A new object must be what was asked for: a directory is never made
    // as a file.
    let may_create = || if dir == Some(true) && !create_dir { Err(Error::InvalidName) } else { Ok(()) };
    let opened_as = |disp| if disp == Disposition::Supersede { Opened::Superseded } else { Opened::Overwritten };
    let implied = match disp {
        Disposition::Supersede => DELETE,
        Disposition::Overwrite | Disposition::OverwriteIf => WRITE_DATA,
        _ => 0,
    };
    let mut access = access;
    // May the existing file `key` be opened (and truncated) now?
    let admit = |key: u64, is_dir: bool, readonly: bool, access: &mut Access| -> Result<()> {
        // Sections link and unlink a file's pages with the volume locked,
        // as it is here: a mapped file is never cut short (Windows refuses
        // with STATUS_USER_MAPPED_FILE, also once only views are left).
        if truncates && vol.nodes.lock().get(&key).is_some_and(|n| n.mapped.lock().is_some()) {
            return Err(Error::Mapped);
        }
        if readonly && !is_dir && access.nt {
            if truncates {
                return Err(Error::AccessDenied);
            }
            if access.rights & (WRITE_DATA | APPEND_DATA) != 0 {
                if !access.max_allowed {
                    return Err(Error::AccessDenied);
                }
                access.rights &= !(WRITE_DATA | APPEND_DATA);
            }
        }
        vol.check_open(key, &Access { rights: access.rights | implied, ..*access })
    };
    let (key, is_dir, opened, stored) = match &mut *guard {
        FsKind::Opfs(f) => {
            let start = base.as_ref().map_or(opfs::ROOT, |b| b.0 as Ino);
            let (parent, existing) = match names.split_last() {
                None => (start, Some((start, f.stat(start)?.kind == opfs::Kind::Dir))),
                Some((last, up)) => {
                    let p = opfs_walk(f, start, up).map_err(on_the_way)?;
                    (p, f.lookup(p, last)?.map(|(i, k)| (i, k == opfs::Kind::Dir)))
                }
            };
            let stored = join_path(prefix, &names)?;
            check_kept(&stored, &access)?;
            match (existing, disp) {
                (Some(_), Disposition::Create) => return Err(Error::AlreadyExists),
                (None, Disposition::Open | Disposition::Overwrite) => return Err(Error::NotFound),
                (Some((ino, d)), _) => {
                    check_kind(d)?;
                    let old = f.stat(ino)?.attributes;
                    if !d {
                        kept_from(old)?;
                    }
                    admit(u64::from(ino), d, old & ATTR_READONLY != 0, &mut access)?;
                    let opened = if truncates {
                        if d {
                            return Err(Error::IsADirectory);
                        }
                        f.truncate(ino, 0)?;
                        opened_as(disp)
                    } else {
                        Opened::Opened
                    };
                    (u64::from(ino), d, opened, stored)
                }
                (None, _) => {
                    may_create()?;
                    vol.check_parent(u64::from(parent))?;
                    let kind = if create_dir { opfs::Kind::Dir } else { opfs::Kind::File };
                    let ino = f.create(parent, names[names.len() - 1], kind)?;
                    (u64::from(ino), create_dir, Opened::Created, stored)
                }
            }
        }
        FsKind::Fat(f) => {
            let start = match base.as_ref().map(|b| b.0) {
                None | Some(0) => f.root(),
                Some(k) => f.node_at(fat_entry(k))?,
            };
            let mut walked = Vec::new();
            let mut units = prefix.encode_utf16().count();
            let (parent, existing) = match names.split_last() {
                None => (start.clone(), Some(start)),
                Some((last, up)) => {
                    let p = fat_walk(f, start, up, &mut walked, &mut units).map_err(on_the_way)?;
                    let e = f.lookup(&p, last)?;
                    (p, e)
                }
            };
            // The last name as stored (a new one is stored as given).
            if let Some(last) = names.last() {
                walked.push(existing.as_ref().map_or_else(|| String::from(*last), |n| n.name.clone()));
            }
            let stored = join_path(prefix, &walked)?;
            check_kept(&stored, &access)?;
            match (existing, disp) {
                (Some(_), Disposition::Create) => return Err(Error::AlreadyExists),
                (None, Disposition::Open | Disposition::Overwrite) => return Err(Error::NotFound),
                (Some(mut n), _) => {
                    check_kind(n.dir)?;
                    if !n.dir {
                        kept_from(u32::from(n.attributes))?;
                    }
                    admit(fat_key(&n), n.dir, u32::from(n.attributes) & ATTR_READONLY != 0, &mut access)?;
                    let opened = if truncates {
                        if n.dir {
                            return Err(Error::IsADirectory);
                        }
                        f.truncate(&mut n, 0)?;
                        opened_as(disp)
                    } else {
                        Opened::Opened
                    };
                    (fat_key(&n), n.dir, opened, stored)
                }
                (None, _) => {
                    may_create()?;
                    vol.check_parent(fat_key(&parent))?;
                    let n = f.create(&parent, names[names.len() - 1], create_dir)?;
                    (fat_key(&n), create_dir, Opened::Created, stored)
                }
            }
        }
        FsKind::System => {
            let key = match &base {
                Some((k, _)) if names.is_empty() => *k,
                Some(_) => return Err(Error::NotFound),
                None => system::find(&names).ok_or(Error::NotFound)?,
            };
            check_kind(false)?;
            if disp == Disposition::Create {
                return Err(Error::AlreadyExists);
            }
            system::admit(&mut access, truncates)?;
            admit(key, false, false, &mut access)?;
            (key, false, Opened::Opened, join_path(prefix, &names)?)
        }
    };
    let node = {
        let mut nodes = vol.nodes.lock();
        if opened == Opened::Created {
            // A new file: a node still at its key belonged to one that is
            // gone, and must not be shared with it.
            if let Some(stale) = nodes.remove(&key) {
                stale.key.store(DETACHED, Ordering::Release);
            }
        }
        nodes.entry(key).or_insert_with(|| Arc::new(Node::new(key, Arc::from(stored)))).clone()
    };
    node.share.lock().update(&access, true);
    node.handles.fetch_add(1, Ordering::AcqRel);
    if let FsKind::Opfs(f) = &mut *guard {
        f.open(key as Ino);
    }
    let file = Arc::new(File {
        volume: vol.clone(),
        node,
        dir: is_dir,
        position: AtomicU64::new(0),
        delete_on_close: AtomicBool::new(false),
        delete_ignore_readonly: AtomicBool::new(false),
        access: AtomicU32::new(access.rights),
        mode: AtomicU32::new(0),
        counted: access,
        scan: SpinLock::new(None),
        io: Mutex::new(()),
        fio: crate::io::FileIo::new(true),
        modified: AtomicBool::new(opened != Opened::Opened),
        archive_due: AtomicBool::new(false),
        untold: AtomicU32::new(0),
        watch: Mutex::new(None),
        closed: AtomicBool::new(false),
        kept_write_time: AtomicU64::new(0),
    });
    match opened {
        Opened::Opened => {}
        Opened::Created => file.note(&mut guard, Action::Added, watch::name_bit(is_dir)),
        Opened::Overwritten | Opened::Superseded => file.note(&mut guard, Action::Modified, watch::ATTRIBUTES | watch::SIZE | watch::LAST_WRITE | watch::LAST_ACCESS),
    }
    drop(guard);
    if opened != Opened::Opened {
        vol.watches.tell();
    }
    Ok((file, opened))
}

/// Unlinks `path` if it still names inode `ino`.
fn opfs_unlink_ino(f: &mut Opfs<PartDisk>, path: &str, ino: Ino) -> Result<()> {
    let names = components(path);
    let Some((last, up)) = names.split_last() else { return Err(Error::CannotDelete) };
    let d = opfs_walk(f, opfs::ROOT, up)?;
    match f.lookup(d, last)? {
        Some((i, _)) if i == ino => f.unlink(d, last),
        _ => Err(Error::NotFound),
    }
}

impl File {
    /// Releases the handle: drops its share access and, if it was the last
    /// handle of a file marked for deletion, deletes the file. Returns
    /// what deleting or flushing reported. Runs once.
    fn close_inner(&self) -> Result<()> {
        if self.closed.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        self.drop_locks();
        self.drop_watch();
        let result = self.release();
        self.volume.watches.tell();
        result
    }

    /// [`File::close_inner`] with the volume locked.
    fn release(&self) -> Result<()> {
        let mut fs = self.volume.fs.lock();
        let node = &self.node;
        // Delete-on-close marks the file only if it may be deleted (not the
        // root, not read-only, not a directory that has filled up).
        if self.delete_on_close.load(Ordering::Acquire) && self.may_delete(&mut fs, self.delete_ignore_readonly.load(Ordering::Acquire)).is_ok() {
            node.delete_pending.store(true, Ordering::Release);
        }
        node.share.lock().update(&self.counted, false);
        let key = node.key.load(Ordering::Acquire);
        let last = node.handles.fetch_sub(1, Ordering::AcqRel) == 1;
        if last {
            let mut nodes = self.volume.nodes.lock();
            if nodes.get(&key).is_some_and(|n| Arc::ptr_eq(n, node)) {
                nodes.remove(&key);
            }
        }
        let delete = last && key != DETACHED && node.delete_pending.load(Ordering::Acquire);
        let path = node.path.lock().clone();
        let seen = if delete { self.seen_as(&mut fs) } else { None };
        let mut result = Ok(());
        match &mut *fs {
            FsKind::Opfs(f) => {
                result = if delete { opfs_unlink_ino(f, &path, key as Ino) } else { self.mark_archive(f) };
                let r = f.close(key as Ino);
                if result.is_ok() {
                    result = r;
                }
            }
            FsKind::Fat(f) => {
                if delete {
                    result = if key == 0 { Err(Error::CannotDelete) } else { f.node_at(fat_entry(key)).and_then(|n| f.remove(&n)) };
                }
                if delete || self.modified.load(Ordering::Acquire) {
                    let r = f.flush();
                    if result.is_ok() {
                        result = r;
                    }
                }
            }
            FsKind::System => {}
        }
        if !delete {
            self.note_written(&mut fs);
        } else if let Some(path) = seen && result.is_ok() {
            self.note_removed(&path);
        }
        result
    }

    /// Marks the file for archiving if this handle wrote to it.
    fn mark_archive(&self, f: &mut Opfs<PartDisk>) -> Result<()> {
        if !self.archive_due.swap(false, Ordering::AcqRel) {
            return Ok(());
        }
        let attributes = f.stat(self.ino())?.attributes;
        if attributes & ATTR_ARCHIVE != 0 {
            return Ok(());
        }
        self.untold.fetch_or(watch::ATTRIBUTES, Ordering::AcqRel);
        f.set_info(self.ino(), Some(attributes | ATTR_ARCHIVE), [None; 4])
    }

    /// Writes everything of the file's volume to its disk.
    pub fn flush(&self) -> Result<()> {
        {
            let mut fs = self.volume.fs.lock();
            if let FsKind::Opfs(f) = &mut *fs {
                self.mark_archive(f)?;
            }
            self.note_written(&mut fs);
        }
        self.volume.watches.tell();
        self.volume.flush()
    }

    /// Whether the file may be marked for deletion: not a volume's root,
    /// not read-only (unless `ignore_readonly`), not a directory with
    /// anything in it. Takes the volume's file system, already locked.
    fn may_delete(&self, fs: &mut FsKind, ignore_readonly: bool) -> Result<()> {
        if self.node.path.lock().is_empty() {
            return Err(Error::CannotDelete);
        }
        let key = self.node.key.load(Ordering::Acquire);
        let (readonly, filled) = match fs {
            FsKind::Opfs(f) => {
                let ino = key as Ino;
                let st = f.stat(ino)?;
                (st.attributes & ATTR_READONLY != 0, self.dir && f.readdir(ino, 0)?.is_some())
            }
            FsKind::Fat(f) => {
                let n = if key == 0 { f.root() } else { f.node_at(fat_entry(key))? };
                (u32::from(n.attributes) & ATTR_READONLY != 0, n.dir && f.readdir(&n, 0)?.is_some())
            }
            FsKind::System => return Err(Error::CannotDelete),
        };
        if readonly && !ignore_readonly {
            return Err(Error::CannotDelete);
        }
        if filled {
            return Err(Error::DirectoryNotEmpty);
        }
        Ok(())
    }

    /// Marks the file for deletion when its last handle closes (after the
    /// same checks as Windows: see [`File::may_delete`]), or clears the
    /// mark.
    pub fn set_delete_pending(&self, delete: bool, ignore_readonly: bool) -> Result<()> {
        {
            let mut fs = self.volume.fs.lock();
            if delete {
                self.may_delete(&mut fs, ignore_readonly)?;
            }
            self.node.delete_pending.store(delete, Ordering::Release);
        }
        // (Those who watch the directory itself are told.)
        self.volume.watches.tell();
        Ok(())
    }

    /// The checks FILE_DELETE_ON_CLOSE needs when a file is opened (or
    /// FILE_DISPOSITION_ON_CLOSE when it is set).
    pub fn check_deletable(&self, ignore_readonly: bool) -> Result<()> {
        let mut fs = self.volume.fs.lock();
        self.may_delete(&mut fs, ignore_readonly)
    }

    /// The path below the volume's root, as last opened or renamed.
    pub fn path(&self) -> Arc<str> {
        self.node.path.lock().clone()
    }

    /// Whether the file is marked for deletion (through any handle).
    pub fn delete_pending(&self) -> bool {
        self.node.delete_pending.load(Ordering::Acquire)
    }

    /// Identifies the file while this handle is open: every handle to one
    /// file shares its node, so handles with the same id name the same file
    /// (also after renames). The id may be reused once all are closed.
    pub fn file_id(&self) -> usize {
        Arc::as_ptr(&self.node) as usize
    }

    /// A new handle to this handle's file with `access` (ReOpenFile).
    pub fn reopen(&self, access: Access) -> Result<Arc<File>> {
        open_at(&self.volume, Some(self), "", Disposition::Open, Some(false), false, access).map(|(f, _)| f)
    }

    /// A number that identifies the file on its volume, for
    /// FileInternalInformation: the inode (OpFS) or the directory entry's
    /// position (FAT, as Windows' FAT driver reports it).
    pub fn index(&self) -> u64 {
        match self.node.key.load(Ordering::Acquire) {
            0 if self.volume.fat => 1 << 62,
            k => k,
        }
    }

    fn fat_node(&self, f: &mut Fat<PartDisk>) -> Result<fat::Node> {
        match self.node.key.load(Ordering::Acquire) {
            0 => Ok(f.root()),
            k => f.node_at(fat_entry(k)),
        }
    }

    fn ino(&self) -> Ino {
        self.node.key.load(Ordering::Acquire) as Ino
    }

    /// Reads from the file. Pages of it that sections hold in memory are
    /// newer than the disk (views write them there), so they are read from
    /// memory.
    pub fn read(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        // While sections map the file, the last of them could write its
        // pages back and unlink them between the read and the overlay,
        // which would leave the disk's older bytes in `buf`: the data lock
        // keeps the two apart.
        let _order = self.mapping().is_some().then(|| self.node.data.lock());
        let n = self.read_direct(offset, buf)?;
        if let Some(seg) = self.mapping() {
            seg.overlay(offset, &mut buf[..n]);
        }
        Ok(n)
    }

    /// Writes to the file, and to its pages in memory if sections hold
    /// some, so views see the data at once.
    pub fn write(&self, offset: u64, data: &[u8]) -> Result<usize> {
        let _order = self.node.data.lock();
        let grows = self.volume.watches.any() && self.info().is_ok_and(|i| offset.saturating_add(data.len() as u64) > i.size);
        let n = self.write_direct(offset, data)?;
        self.archive_due.store(true, Ordering::Release);
        self.untold.fetch_or(watch::LAST_WRITE | watch::LAST_ACCESS | if grows { watch::SIZE } else { 0 }, Ordering::AcqRel);
        if let Some(seg) = self.mapping() {
            seg.update(offset, &data[..n]);
        }
        Ok(n)
    }

    /// Reads the file system's data, leaving out pages held in memory (for
    /// the sections that bring those pages in).
    pub fn read_direct(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        match &mut *self.volume.fs.lock() {
            FsKind::Opfs(f) => f.read(self.ino(), offset, buf),
            FsKind::Fat(f) => {
                let n = self.fat_node(f)?;
                f.read(&n, offset, buf)
            }
            FsKind::System => system::read(self.node.key.load(Ordering::Acquire), offset, buf),
        }
    }

    /// Writes to the file system only (for the sections that write their
    /// pages back, holding [`File::data_lock`]).
    pub fn write_direct(&self, offset: u64, data: &[u8]) -> Result<usize> {
        self.modified.store(true, Ordering::Release);
        let mut fs = self.volume.fs.lock();
        let n = match &mut *fs {
            FsKind::Opfs(f) => f.write(self.ino(), offset, data),
            FsKind::Fat(f) => {
                let mut n = self.fat_node(f)?;
                f.write(&mut n, offset, data)
            }
            FsKind::System => Err(Error::AccessDenied),
        }?;
        self.keep_write_time(&mut fs)?;
        Ok(n)
    }

    /// Puts back the write time this handle keeps, if it keeps one, after
    /// the file system changed it (a write or a size change).
    fn keep_write_time(&self, fs: &mut FsKind) -> Result<()> {
        let t = self.kept_write_time.load(Ordering::Acquire);
        if t == 0 {
            return Ok(());
        }
        let times = [None, None, Some(t), None];
        match fs {
            FsKind::Opfs(f) => f.set_info(self.ino(), None, times),
            FsKind::Fat(f) => {
                let mut n = self.fat_node(f)?;
                f.set_info(&mut n, None, None, None, Some(t))
            }
            FsKind::System => Err(Error::AccessDenied),
        }
    }

    /// Appends `len` bytes at the end of the file. Appends to one file run
    /// one at a time, so they never land on each other; the volume is
    /// locked only for each piece. `check(offset)` may refuse the append,
    /// `fill(chunk, done)` provides the bytes at `done` into `chunk` (and may
    /// stop it). Returns the offset the data went to.
    pub fn append<E>(&self, len: usize, buf: &mut [u8], check: impl FnOnce(u64) -> core::result::Result<(), E>, mut fill: impl FnMut(&mut [u8], usize) -> core::result::Result<(), E>, fs_error: impl Fn(Error) -> E) -> core::result::Result<u64, E> {
        self.modified.store(true, Ordering::Release);
        let _one_at_a_time = self.node.append.lock();
        let start = self.info().map_err(&fs_error)?.size;
        check(start)?;
        let mut done = 0;
        while done < len {
            let n = (len - done).min(buf.len());
            fill(&mut buf[..n], done)?;
            self.write(start + done as u64, &buf[..n]).map_err(&fs_error)?;
            done += n;
        }
        Ok(start)
    }

    pub fn info(&self) -> Result<Info> {
        match &mut *self.volume.fs.lock() {
            FsKind::Opfs(f) => Ok(opfs_info(&f.stat(self.ino())?)),
            FsKind::Fat(f) => {
                let n = self.fat_node(f)?;
                Ok(fat_info(f, &n))
            }
            FsKind::System => system::info(self.node.key.load(Ordering::Acquire)),
        }
    }

    /// The lock that orders writes and size changes of the file with the
    /// reads that bring its pages into memory.
    pub fn data_lock(&self) -> crate::sched::MutexGuard<'_, ()> {
        self.node.data.lock()
    }

    /// The file's pages in memory, while sections map it.
    pub fn mapping(&self) -> Option<Arc<crate::mm::section::Segment>> {
        self.node.mapped.lock().clone()
    }

    /// Links (or with None unlinks) the file's segment; returns the one it
    /// replaced, to be dropped by the caller outside any lock. Called with
    /// [`File::data_lock`] held. The volume is locked meanwhile, so an open
    /// that truncates (which checks for a segment with the volume locked)
    /// never cuts a file that has just been mapped.
    pub fn set_mapping(&self, seg: Option<Arc<crate::mm::section::Segment>>) -> Option<Arc<crate::mm::section::Segment>> {
        let _volume = self.volume.fs.lock();
        core::mem::replace(&mut *self.node.mapped.lock(), seg)
    }

    /// Whether setting the size to `size` would cut into a file mapped by a
    /// section: Windows refuses that (STATUS_USER_MAPPED_FILE).
    pub fn shrink_blocked(&self, size: u64) -> bool {
        self.mapping().is_some() && self.info().is_ok_and(|i| size < i.size)
    }

    /// A kernel handle to this handle's file that takes no part in share
    /// access (a section's own handle for its reads and writes).
    pub fn twin(&self) -> Arc<File> {
        let mut fs = self.volume.fs.lock();
        self.node.handles.fetch_add(1, Ordering::AcqRel);
        if let FsKind::Opfs(f) = &mut *fs {
            f.open(self.ino());
        }
        drop(fs);
        Arc::new(File {
            volume: self.volume.clone(),
            node: self.node.clone(),
            dir: self.dir,
            position: AtomicU64::new(0),
            delete_on_close: AtomicBool::new(false),
            delete_ignore_readonly: AtomicBool::new(false),
            access: AtomicU32::new(0),
            mode: AtomicU32::new(0),
            counted: Access { rights: 0, share: SHARE_ALL, nt: false, max_allowed: false },
            scan: SpinLock::new(None),
            io: Mutex::new(()),
            fio: crate::io::FileIo::new(true),
            modified: AtomicBool::new(false),
            archive_due: AtomicBool::new(false),
            untold: AtomicU32::new(0),
            watch: Mutex::new(None),
            closed: AtomicBool::new(false),
            kept_write_time: AtomicU64::new(0),
        })
    }

    pub fn set_size(&self, size: u64) -> Result<()> {
        {
            let _order = self.node.data.lock();
            // While sections map the file it may grow, not shrink (checked
            // under the data lock, which a new section takes to link itself).
            if self.mapping().is_some() && size < self.info()?.size {
                return Err(Error::Mapped);
            }
            self.set_size_locked(size)?;
        }
        self.volume.watches.tell();
        Ok(())
    }

    /// Sets the size, for a caller that holds [`File::data_lock`] (a
    /// section that extends the file it maps) and has the change told
    /// ([`watch::Watches::tell`]) once it does not. The file is marked for
    /// archiving at once, as on NTFS.
    pub fn set_size_locked(&self, size: u64) -> Result<()> {
        self.modified.store(true, Ordering::Release);
        let mut fs = self.volume.fs.lock();
        let old = match &mut *fs {
            FsKind::Opfs(f) => {
                let old = f.stat(self.ino())?.size;
                f.truncate(self.ino(), size)?;
                self.archive_due.store(true, Ordering::Release);
                self.mark_archive(f)?;
                old
            }
            FsKind::Fat(f) => {
                let mut n = self.fat_node(f)?;
                let old = u64::from(n.size);
                f.truncate(&mut n, u32::try_from(size).map_err(|_| Error::TooLarge)?)?;
                old
            }
            FsKind::System => return Err(Error::AccessDenied),
        };
        self.keep_write_time(&mut fs)?;
        self.untold.fetch_or(watch::LAST_WRITE | if old != size { watch::SIZE | watch::LAST_ACCESS } else { 0 }, Ordering::AcqRel);
        self.note_written(&mut fs);
        Ok(())
    }

    /// Sets attributes and times [created, accessed, written, changed]
    /// (None keeps a value; FAT keeps no change time).
    pub fn set_basic(&self, attributes: Option<u32>, times: [Option<u64>; 4]) -> Result<()> {
        let before = if attributes.is_some() && self.volume.watches.any() { self.info().ok() } else { None };
        self.set_basic_untold(attributes, times)?;
        let mut bits = 0;
        if before.is_some_and(|b| self.info().is_ok_and(|i| i.attributes != b.attributes)) {
            bits |= watch::ATTRIBUTES;
        }
        for (time, bit) in times.iter().zip([watch::CREATION, watch::LAST_ACCESS, watch::LAST_WRITE]) {
            if time.is_some() {
                bits |= bit;
            }
        }
        self.note(&mut self.volume.fs.lock(), Action::Modified, bits);
        self.volume.watches.tell();
        Ok(())
    }

    /// [`File::set_basic`] for a file being made or overwritten, which was
    /// told already.
    pub fn set_basic_untold(&self, attributes: Option<u32>, times: [Option<u64>; 4]) -> Result<()> {
        self.modified.store(true, Ordering::Release);
        if attributes.is_some() {
            self.archive_due.store(false, Ordering::Release);
        }
        match &mut *self.volume.fs.lock() {
            FsKind::Opfs(f) => {
                let keep_dir = if self.dir { 0x10 } else { 0 };
                f.set_info(self.ino(), attributes.map(|a| (a & 0x3_7FA7) | keep_dir), times)
            }
            FsKind::Fat(f) => {
                let mut n = self.fat_node(f)?;
                f.set_info(&mut n, attributes.map(|a| a as u8), times[0], times[1], times[2])
            }
            FsKind::System => Err(Error::AccessDenied),
        }
    }

    /// The directory entry at or after `cookie`, and the next cookie.
    pub fn readdir(&self, cookie: u64) -> Result<Option<(DirEntry, u64)>> {
        match &mut *self.volume.fs.lock() {
            FsKind::Opfs(f) => match f.readdir(self.ino(), cookie)? {
                Some((e, next)) => {
                    let info = opfs_info(&f.stat(e.ino)?);
                    Ok(Some((DirEntry { name: e.name, info }, next)))
                }
                None => Ok(None),
            },
            FsKind::Fat(f) => {
                let d = self.fat_node(f)?;
                match f.readdir(&d, u32::try_from(cookie).unwrap_or(u32::MAX))? {
                    Some((n, next)) => {
                        let info = fat_info(f, &n);
                        Ok(Some((DirEntry { name: n.name.clone(), info }, u64::from(next))))
                    }
                    None => Ok(None),
                }
            }
            FsKind::System => Ok(None),
        }
    }

    /// Renames the file to `to` (volume-relative) on the same volume. As on
    /// Windows, an existing target is replaced only if `replace`, it is not
    /// open and not read-only; nothing moves into a directory marked for
    /// deletion; and a directory with files open below it is not moved.
    pub fn rename(&self, to: &str, replace: bool) -> Result<()> {
        let result = {
            let mut fs = self.volume.fs.lock();
            let from = if self.volume.watches.any() { watch::stored_path(&mut fs, &self.path()) } else { None };
            // (A file that only changes its case finds itself there, and
            // Windows tells that as a file replaced.)
            let there = if from.is_some() { watch::stored_path(&mut fs, to) } else { None };
            let result = self.rename_locked(&mut fs, to, replace);
            if let Some(from) = from && result.is_ok() {
                self.note_renamed(&mut fs, &from, there.as_deref());
                self.note_written(&mut fs);
            }
            result
        };
        self.volume.watches.tell();
        result
    }

    fn rename_locked(&self, fs: &mut FsKind, to: &str, replace: bool) -> Result<()> {
        let from = self.node.path.lock().clone();
        let fnames = components(&from);
        let tnames = components(to);
        let (Some((fname, fp)), Some((tname, tp))) = (fnames.split_last(), tnames.split_last()) else {
            return Err(Error::AccessDenied); // a volume's root
        };
        let key = self.node.key.load(Ordering::Acquire);
        if key == DETACHED {
            return Err(Error::NotFound);
        }
        if self.dir && self.volume.nodes.lock().values().any(|n| is_below(&n.path.lock(), &fnames)) {
            return Err(Error::AccessDenied);
        }
        // Windows never replaces a file that is open.
        let open_target = || if replace { Error::AccessDenied } else { Error::AlreadyExists };
        match fs {
            FsKind::Opfs(f) => {
                let fd = opfs_walk(f, opfs::ROOT, fp)?;
                let td = opfs_walk(f, opfs::ROOT, tp).map_err(on_the_way)?;
                match f.lookup(fd, fname)? {
                    Some((i, _)) if u64::from(i) == key => {}
                    _ => return Err(Error::NotFound),
                }
                self.volume.check_parent(u64::from(td))?;
                if let Some((t, kind)) = f.lookup(td, tname)? {
                    if u64::from(t) != key {
                        if self.volume.is_open(u64::from(t)) {
                            return Err(open_target());
                        }
                        // Windows never replaces a directory or a read-only
                        // file.
                        if replace && (kind == opfs::Kind::Dir || f.stat(t)?.attributes & ATTR_READONLY != 0) {
                            return Err(Error::AccessDenied);
                        }
                    }
                }
                let new_path: Arc<str> = Arc::from(join_path("", &tnames)?);
                f.rename(fd, fname, td, tname, replace)?;
                *self.node.path.lock() = new_path;
                // A file renamed is marked for archiving, as NTFS does (a
                // directory is not).
                if !self.dir {
                    self.archive_due.store(true, Ordering::Release);
                    self.mark_archive(f)?;
                }
                Ok(())
            }
            FsKind::Fat(f) => {
                let root = f.root();
                let fd = fat_walk(f, root.clone(), fp, &mut Vec::new(), &mut 0)?;
                let mut stored = Vec::new();
                let mut units = 0;
                let td = fat_walk(f, root, tp, &mut stored, &mut units).map_err(on_the_way)?;
                stored.push(String::from(*tname));
                let new_path: Arc<str> = Arc::from(join_path("", &stored)?);
                match f.lookup(&fd, fname)? {
                    Some(s) if fat_key(&s) == key => {}
                    _ => return Err(Error::NotFound),
                }
                self.volume.check_parent(fat_key(&td))?;
                if let Some(t) = f.lookup(&td, tname)? {
                    if fat_key(&t) != key && self.volume.is_open(fat_key(&t)) {
                        return Err(open_target());
                    }
                }
                match f.rename(&fd, fname, &td, tname, replace) {
                    Ok(new) => {
                        let new = new.key();
                        {
                            let mut nodes = self.volume.nodes.lock();
                            if let Some(n) = nodes.remove(&key) {
                                if let Some(old) = nodes.insert(new, n) {
                                    old.key.store(DETACHED, Ordering::Release);
                                }
                            }
                        }
                        self.node.key.store(new, Ordering::Release);
                        *self.node.path.lock() = new_path;
                        // The rename is done; a failed flush is reported,
                        // but the handle already follows the file.
                        f.flush()
                    }
                    Err(e) => {
                        // If the old entry is gone anyway (undoing failed),
                        // the node must not name whatever takes its place.
                        if f.node_at(fat_entry(key)).is_err() {
                            let mut nodes = self.volume.nodes.lock();
                            if nodes.get(&key).is_some_and(|n| Arc::ptr_eq(n, &self.node)) {
                                nodes.remove(&key);
                            }
                            self.node.key.store(DETACHED, Ordering::Release);
                        }
                        Err(e)
                    }
                }
            }
            FsKind::System => Err(Error::AccessDenied),
        }
    }
}

/// Deletes `path` (a file, or an empty directory; read-only files too: the
/// kernel's own use). A file still open elsewhere (with delete sharing)
/// goes when its last handle closes.
pub fn delete(vol: &Arc<Volume>, path: &str) -> Result<()> {
    if components(path).is_empty() {
        return Err(Error::CannotDelete);
    }
    let (f, _) = open_as(vol, path, Disposition::Open, None, false, Access { rights: DELETE, share: SHARE_ALL, nt: false, max_allowed: false })?;
    f.set_delete_pending(true, true)?;
    f.close_inner()
}

/// Reads a whole file of at most 64 MiB (kernel use: tests, the shell).
pub fn read_all(vol: &Arc<Volume>, path: &str) -> Result<Vec<u8>> {
    const LIMIT: u64 = 64 << 20;
    let (f, _) = open(vol, path, Disposition::Open, Some(false), false)?;
    let size = f.info()?.size;
    if size > LIMIT {
        return Err(Error::TooLarge);
    }
    let mut buf = Vec::new();
    buf.try_reserve_exact(size as usize).map_err(|_| Error::NoMemory)?;
    buf.resize(size as usize, 0);
    let n = f.read(0, &mut buf)?;
    buf.truncate(n);
    Ok(buf)
}

/// Parses `X:\path` into the volume and the volume-relative path.
pub fn parse_dos_path(p: &str) -> Option<(Arc<Volume>, String)> {
    let b = p.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        let v = volume(b[0] as char)?;
        return Some((v, String::from(&p[2..])));
    }
    None
}

/// A one-line description of a volume, for logs and the shell.
pub fn describe(v: &Volume) -> String {
    let (total, free) = v.space();
    format!(
        "{:<8} {:<6} {:>8} MiB, {:>8} MiB free, disk{} ({}-byte sectors) \"{}\"",
        v.name(),
        v.kind_name(),
        total >> 20,
        free >> 20,
        v.disk,
        v.sector_size,
        v.label
    )
}
