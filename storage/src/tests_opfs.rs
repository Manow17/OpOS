//! OpFS, journal and GPT tests added with the Phase 3 review fixes.
//!
//! Most build a volume through the normal API, unmount it and then edit the
//! raw image (with the layout encoders) to get the damaged, crafted or
//! interrupted states the fixes are about.

use crate::crc::{crc32, crc32c, crc32c_parts};
use crate::opfs::cache::{read_block, write_block};
use crate::opfs::layout::{self, BITS_PER_BLOCK, DIRENT_HEADER, Extent, INODE_SIZE, INODES_PER_BLOCK, Inode, KIND_DIR, Super};
use crate::opfs::{BLOCK, FormatOptions, Ino, Kind, Opfs, ROOT, journal};
use crate::{Disk, Error, MemDisk, Result, gpt};
use std::collections::BTreeMap;
use std::string::String;
use std::vec::Vec;
use std::{format, vec};

fn clock() -> u64 {
    crate::time::filetime(2026, 11, 13, 12, 0, 0)
}

fn opts() -> FormatOptions<'static> {
    FormatOptions { label: "TEST", uuid: [7; 16], journal_blocks: 0, inodes: 0 }
}

/// A tiny deterministic PRNG.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

fn assert_clean<D: Disk>(fs: &mut Opfs<D>) {
    let errors = fs.fsck().unwrap();
    assert!(errors.is_empty(), "fsck: {errors:#?}");
}

fn copy(d: &MemDisk) -> MemDisk {
    MemDisk::from_vec(d.data.clone(), d.sector_size())
}

/// Takes the disk out of a mounted volume without committing (a "crash").
fn crash<D: Disk>(fs: &mut Opfs<D>, empty: D) -> D {
    std::mem::replace(fs.disk(), empty)
}

// ------------------------------------------------------- raw image access ----

fn rd<D: Disk>(d: &mut D, b: u64) -> Vec<u8> {
    let mut v = vec![0u8; BLOCK];
    read_block(d, b, &mut v).unwrap();
    v
}

fn wr<D: Disk>(d: &mut D, b: u64, v: &[u8]) {
    write_block(d, b, v).unwrap();
}

fn sb_of<D: Disk>(d: &mut D) -> Super {
    Super::decode(&rd(d, 0)).unwrap()
}

/// Writes `sb` as both the primary and the backup superblock.
fn put_sb<D: Disk>(d: &mut D, sb: &Super) {
    let mut b = vec![0u8; BLOCK];
    sb.encode(&mut b);
    wr(d, 0, &b);
    wr(d, sb.blocks - 1, &b);
}

fn inode_loc(sb: &Super, ino: Ino) -> (u64, usize) {
    (sb.inode_table + u64::from(ino / INODES_PER_BLOCK), (ino % INODES_PER_BLOCK) as usize * INODE_SIZE)
}

fn get_inode<D: Disk>(d: &mut D, ino: Ino) -> Inode {
    let sb = sb_of(d);
    let (b, o) = inode_loc(&sb, ino);
    Inode::decode(&rd(d, b)[o..o + INODE_SIZE]).unwrap()
}

fn put_inode<D: Disk>(d: &mut D, ino: Ino, n: &Inode) {
    let sb = sb_of(d);
    let (b, o) = inode_loc(&sb, ino);
    let mut blk = rd(d, b);
    n.encode(&mut blk[o..o + INODE_SIZE]);
    wr(d, b, &blk);
}

/// Sets bits `from..to` of the bitmap at `region` to `v`.
fn set_bits<D: Disk>(d: &mut D, region: u64, from: u64, to: u64, v: bool) {
    let mut i = from;
    while i < to {
        let blk = region + i / BITS_PER_BLOCK;
        let seg = to.min((i / BITS_PER_BLOCK + 1) * BITS_PER_BLOCK);
        let mut b = rd(d, blk);
        if (i % BITS_PER_BLOCK) == 0 && seg - i == BITS_PER_BLOCK {
            b.fill(if v { 0xFF } else { 0 });
        } else {
            for x in i..seg {
                let o = (x % BITS_PER_BLOCK) as usize;
                if v {
                    b[o / 8] |= 1 << (o % 8);
                } else {
                    b[o / 8] &= !(1 << (o % 8));
                }
            }
        }
        wr(d, blk, &b);
        i = seg;
    }
}

/// The (block, offset) of `name`'s entry in directory `dir` on a raw image.
fn find_dirent<D: Disk>(d: &mut D, dir: Ino, name: &str) -> (u64, usize) {
    let n = get_inode(d, dir);
    assert_eq!(n.depth, 0);
    for e in &n.entries[..usize::from(n.count)] {
        for k in 0..u64::from(e.len) {
            let blk = e.physical + k;
            let b = rd(d, blk);
            let mut o = 0;
            while o < BLOCK {
                let (ino, rec, nl, _) = layout::read_dirent(&b, o);
                if ino != 0 && &b[o + DIRENT_HEADER..o + DIRENT_HEADER + nl] == name.as_bytes() {
                    return (blk, o);
                }
                o += rec;
            }
        }
    }
    panic!("{name} not found");
}

/// Every name, kind (true: directory), size and content below the root.
fn tree<D: Disk>(fs: &mut Opfs<D>) -> Vec<(String, bool, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![(String::new(), ROOT)];
    while let Some((path, ino)) = stack.pop() {
        let mut cookie = 0;
        while let Some((e, next)) = fs.readdir(ino, cookie).unwrap() {
            cookie = next;
            let p = format!("{path}/{}", e.name);
            let mut content = Vec::new();
            if e.kind == Kind::Dir {
                stack.push((p.clone(), e.ino));
            } else {
                content = vec![0u8; fs.stat(e.ino).unwrap().size as usize];
                fs.read(e.ino, 0, &mut content).unwrap();
            }
            out.push((p, e.kind == Kind::Dir, content));
        }
    }
    out.sort();
    out
}

// ------------------------------------------------------------ fault disks ----

/// An in-memory disk that fails chosen operations (each only once).
struct FailDisk {
    d: MemDisk,
    reads: u64,
    writes: u64,
    flushes: u64,
    /// Fail the read, write or flush with this index.
    read_at: Option<u64>,
    write_at: Option<u64>,
    flush_at: Option<u64>,
    /// Fail every read touching this sector.
    bad_lba: Option<u64>,
}

impl FailDisk {
    fn new(d: MemDisk) -> Self {
        FailDisk { d, reads: 0, writes: 0, flushes: 0, read_at: None, write_at: None, flush_at: None, bad_lba: None }
    }
}

impl Disk for FailDisk {
    fn sector_size(&self) -> u32 {
        self.d.sector_size()
    }
    fn sectors(&self) -> u64 {
        self.d.sectors()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()> {
        let i = self.reads;
        self.reads += 1;
        let n = (buf.len() / self.sector_size() as usize) as u64;
        if self.read_at == Some(i) || self.bad_lba.is_some_and(|b| (lba..lba + n).contains(&b)) {
            return Err(Error::Io);
        }
        self.d.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<()> {
        let i = self.writes;
        self.writes += 1;
        if self.write_at == Some(i) {
            return Err(Error::Io);
        }
        self.d.write(lba, buf)
    }
    fn flush(&mut self) -> Result<()> {
        let i = self.flushes;
        self.flushes += 1;
        if self.flush_at == Some(i) {
            return Err(Error::Io);
        }
        self.d.flush()
    }
}

/// A disk of 4 KiB sectors that stores only what was written, for volumes
/// of tens of GiB.
struct SparseDisk {
    sectors: u64,
    data: BTreeMap<u64, Vec<u8>>,
}

impl SparseDisk {
    fn new(sectors: u64) -> Self {
        SparseDisk { sectors, data: BTreeMap::new() }
    }
}

impl Disk for SparseDisk {
    fn sector_size(&self) -> u32 {
        4096
    }
    fn sectors(&self) -> u64 {
        self.sectors
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()> {
        let n = (buf.len() / 4096) as u64;
        if buf.len() % 4096 != 0 || lba.checked_add(n).is_none_or(|e| e > self.sectors) {
            return Err(Error::InvalidArgument);
        }
        for (i, chunk) in buf.chunks_mut(4096).enumerate() {
            match self.data.get(&(lba + i as u64)) {
                Some(s) => chunk.copy_from_slice(s),
                None => chunk.fill(0),
            }
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<()> {
        let n = (buf.len() / 4096) as u64;
        if buf.len() % 4096 != 0 || lba.checked_add(n).is_none_or(|e| e > self.sectors) {
            return Err(Error::InvalidArgument);
        }
        for (i, chunk) in buf.chunks(4096).enumerate() {
            if chunk.iter().all(|&b| b == 0) {
                self.data.remove(&(lba + i as u64));
            } else {
                self.data.insert(lba + i as u64, chunk.to_vec());
            }
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

// ------------------------------------------------------------------- GPT ----

fn gpt_disk() -> MemDisk {
    let mut d = MemDisk::new(64 << 20, 512);
    let mut seed = 5;
    let parts = [
        gpt::NewPartition { type_guid: gpt::ESP, unique_guid: gpt::Guid::random(&mut seed), sectors: 16384, name: "EFI" },
        gpt::NewPartition { type_guid: gpt::OPFS, unique_guid: gpt::Guid::random(&mut seed), sectors: 0, name: "OpOS" },
    ];
    gpt::write(&mut d, gpt::Guid::random(&mut seed), &parts).unwrap();
    d
}

/// Changes the GPT header at `lba` and seals it again (a crafted header).
fn patch_header(d: &mut MemDisk, lba: u64, f: impl Fn(&mut [u8])) {
    let o = lba as usize * 512;
    let h = &mut d.data[o..o + 512];
    f(h);
    h[16..20].fill(0);
    let c = crc32(&h[..92]);
    h[16..20].copy_from_slice(&c.to_le_bytes());
}

#[test]
fn gpt_rejects_crafted_headers_and_falls_back_to_the_backup() {
    let last = gpt_disk().sectors() - 1;
    let cases: Vec<(&str, std::boxed::Box<dyn Fn(&mut [u8])>)> = vec![
        ("huge entry size", std::boxed::Box::new(|h: &mut [u8]| h[84..88].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes()))),
        ("entry size not a power of two", std::boxed::Box::new(|h: &mut [u8]| h[84..88].copy_from_slice(&0xFFFF_FF80u32.to_le_bytes()))),
        ("4 MiB of entries", std::boxed::Box::new(|h: &mut [u8]| {
            h[80..84].copy_from_slice(&1024u32.to_le_bytes());
            h[84..88].copy_from_slice(&4096u32.to_le_bytes());
        })),
        ("no entries", std::boxed::Box::new(|h: &mut [u8]| h[80..84].copy_from_slice(&0u32.to_le_bytes()))),
        ("entries past the end", std::boxed::Box::new(move |h: &mut [u8]| h[72..80].copy_from_slice(&(last - 4).to_le_bytes()))),
        ("entry position wraps", std::boxed::Box::new(|h: &mut [u8]| h[72..80].copy_from_slice(&(u64::MAX - 3).to_le_bytes()))),
        ("entries over the header", std::boxed::Box::new(|h: &mut [u8]| h[72..80].copy_from_slice(&1u64.to_le_bytes()))),
        ("last usable past the disk", std::boxed::Box::new(move |h: &mut [u8]| h[48..56].copy_from_slice(&(last + 1).to_le_bytes()))),
        ("last usable is u64::MAX", std::boxed::Box::new(|h: &mut [u8]| h[48..56].copy_from_slice(&u64::MAX.to_le_bytes()))),
        ("first usable after last", std::boxed::Box::new(|h: &mut [u8]| h[40..48].copy_from_slice(&(u64::MAX - 1).to_le_bytes()))),
    ];
    for (what, f) in &cases {
        let mut d = gpt_disk();
        patch_header(&mut d, 1, f);
        let t = gpt::read(&mut d).unwrap_or_else(|e| panic!("{what}: {e:?}")).unwrap_or_else(|| panic!("{what}: no table"));
        assert!(t.used_backup, "{what}");
        assert_eq!(t.partitions.len(), 2, "{what}");
        assert!(t.partitions.iter().all(|p| p.last_lba < last), "{what}");
        // Both copies crafted: no table, and no panic.
        patch_header(&mut d, last, f);
        assert!(gpt::read(&mut d).unwrap().is_none(), "{what}: both copies");
    }
    // A partition reaching past the disk (with a matching entry CRC) is refused too.
    let mut d = gpt_disk();
    let o = 2 * 512 + 128 + 40;
    d.data[o..o + 8].copy_from_slice(&u64::MAX.to_le_bytes());
    let c = crc32(&d.data[2 * 512..2 * 512 + 128 * 128]);
    patch_header(&mut d, 1, |h| {
        h[48..56].copy_from_slice(&u64::MAX.to_le_bytes());
        h[88..92].copy_from_slice(&c.to_le_bytes());
    });
    assert!(gpt::read(&mut d).unwrap().unwrap().used_backup);
    // Sizes never wrap.
    let p = gpt::Partition { type_guid: gpt::OPFS, unique_guid: gpt::Guid::default(), first_lba: 0, last_lba: u64::MAX, attributes: 0, name: String::new() };
    assert_eq!(p.sectors(), u64::MAX);
    let p = gpt::Partition { first_lba: 10, last_lba: 5, ..p };
    assert_eq!(p.sectors(), 0);
}

#[test]
fn gpt_uses_the_backup_when_the_primary_cannot_be_read() {
    let mut d = FailDisk::new(gpt_disk());
    d.bad_lba = Some(1);
    let t = gpt::read(&mut d).unwrap().unwrap();
    assert!(t.used_backup);
    assert_eq!(t.partitions.len(), 2);
    // An unreadable primary entry array as well.
    let mut d = FailDisk::new(gpt_disk());
    d.bad_lba = Some(5);
    assert!(gpt::read(&mut d).unwrap().unwrap().used_backup);
    // Neither copy readable: the error is reported.
    let mut d = FailDisk::new(gpt_disk());
    d.read_at = Some(0);
    d.bad_lba = Some(d.sectors() - 1);
    assert_eq!(gpt::read(&mut d).unwrap_err(), Error::Io);
}

// ------------------------------------------------------- superblock checks ----

/// A superblock with a consistent layout for the given sizes.
fn layout_for(blocks: u64, inodes: u32, journal_blocks: u64) -> Super {
    let block_bitmap = 1 + journal_blocks;
    let block_bitmap_blocks = blocks.div_ceil(BITS_PER_BLOCK);
    let inode_bitmap = block_bitmap + block_bitmap_blocks;
    let inode_bitmap_blocks = u64::from(inodes).div_ceil(BITS_PER_BLOCK);
    let inode_table = inode_bitmap + inode_bitmap_blocks;
    let inode_table_blocks = u64::from(inodes).div_ceil(u64::from(INODES_PER_BLOCK));
    let data_start = inode_table + inode_table_blocks;
    Super {
        blocks,
        inodes,
        free_inodes: inodes.saturating_sub(2),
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
        uuid: [1; 16],
        label: [0; 32],
        created: 0,
    }
}

#[test]
fn superblock_validation_rejects_impossible_values() {
    let good = layout_for(8192, 2048, journal::MIN_BLOCKS);
    good.validate().unwrap();
    let bad: Vec<(&str, Super)> = vec![
        ("two inodes", layout_for(8192, 2, journal::MIN_BLOCKS)),
        ("small journal", layout_for(8192, 2048, 64)),
        ("free inodes include the root", Super { free_inodes: 2047, ..good.clone() }),
        ("free blocks include the backup", Super { free_blocks: good.free_blocks + 1, ..good.clone() }),
        ("orphan list starts at the root", Super { orphans: ROOT, ..good.clone() }),
        ("orphan list past the inodes", Super { orphans: 2048, ..good.clone() }),
        ("journal wraps the block numbers", Super { journal_blocks: u64::MAX, ..good.clone() }),
        ("bitmaps wrap the block numbers", Super { block_bitmap_blocks: u64::MAX - 5, ..good.clone() }),
        ("data area past the end", Super { blocks: good.data_start + 1, block_bitmap_blocks: 1, ..good.clone() }),
    ];
    for (what, sb) in bad {
        assert!(sb.validate().is_err(), "{what}");
    }
    // A crafted volume with two inodes (whose alloc_inode used to panic in
    // clamp) does not mount at all.
    let mut d = MemDisk::new(32 << 20, 4096);
    let mut sb = layout_for(8192, 2, journal::MIN_BLOCKS);
    sb.free_inodes = 1;
    let mut b = vec![0u8; BLOCK];
    sb.encode(&mut b);
    let c = layout::sealed(&b);
    assert!(c);
    wr(&mut d, 0, &b);
    wr(&mut d, sb.blocks - 1, &b);
    assert!(matches!(Opfs::mount(d, clock), Err(Error::Corrupt(_))));
}

/// A journal transaction written by hand at the journal superblock's start.
fn craft_txn<D: Disk>(d: &mut D, writes: &[(u64, Vec<u8>)]) {
    let jsb = rd(d, 1);
    let seq = u64::from_le_bytes(jsb[8..16].try_into().unwrap());
    let start = u64::from_le_bytes(jsb[16..24].try_into().unwrap());
    let mut desc = vec![0u8; BLOCK];
    desc[0..8].copy_from_slice(b"OPOSJDSC");
    desc[8..16].copy_from_slice(&seq.to_le_bytes());
    desc[16..20].copy_from_slice(&(writes.len() as u32).to_le_bytes());
    for (i, (t, _)) in writes.iter().enumerate() {
        desc[24 + 8 * i..32 + 8 * i].copy_from_slice(&t.to_le_bytes());
    }
    layout::seal(&mut desc);
    let mut parts: Vec<&[u8]> = vec![&desc];
    parts.extend(writes.iter().map(|(_, b)| &b[..]));
    let mut commit = vec![0u8; BLOCK];
    commit[0..8].copy_from_slice(b"OPOSJCMT");
    commit[8..16].copy_from_slice(&seq.to_le_bytes());
    commit[16..20].copy_from_slice(&(writes.len() as u32).to_le_bytes());
    commit[20..24].copy_from_slice(&crc32c_parts(&parts).to_le_bytes());
    layout::seal(&mut commit);
    wr(d, 1 + start, &desc);
    for (i, (_, b)) in writes.iter().enumerate() {
        wr(d, 1 + start + 1 + i as u64, b);
    }
    wr(d, 1 + start + 1 + writes.len() as u64, &commit);
}

#[test]
fn superblock_is_checked_again_after_replay() {
    let base = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap().unmount().unwrap();
    // A journal that installs a superblock for a volume larger than the disk.
    let mut d = copy(&base);
    let mut sb = sb_of(&mut d);
    sb.blocks *= 4;
    sb.block_bitmap_blocks = sb.blocks.div_ceil(BITS_PER_BLOCK);
    let mut img = vec![0u8; BLOCK];
    let mut grown = layout_for(sb.blocks, sb.inodes, sb.journal_blocks);
    grown.uuid = sb.uuid;
    grown.encode(&mut img);
    craft_txn(&mut d, &[(0, img)]);
    assert!(matches!(Opfs::mount(d, clock), Err(Error::Corrupt(_))));
    // A journal that writes past the volume: not replayed, and no panic.
    let mut d = copy(&base);
    craft_txn(&mut d, &[(u64::MAX >> 1, vec![1u8; BLOCK])]);
    let mut fs = Opfs::mount(d, clock).unwrap();
    assert_eq!(fs.counters().replayed, 0);
    assert_clean(&mut fs);
}

// ----------------------------------------------------- torn superblocks ----

fn jsb_is_current(b: &[u8]) -> bool {
    u32::from_le_bytes(b[24..28].try_into().unwrap()) == crc32c(&b[..24])
}

#[test]
fn torn_journal_superblock_still_mounts() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    let a = fs.create(ROOT, "a", Kind::File).unwrap();
    fs.write(a, 0, b"first").unwrap();
    fs.commit().unwrap();
    let old = rd(fs.disk(), 1);
    let b = fs.create(ROOT, "b", Kind::File).unwrap();
    fs.write(b, 0, b"second").unwrap();
    fs.commit().unwrap();
    let new = rd(fs.disk(), 1);
    assert_ne!(old[..24], new[..24]);
    assert!(jsb_is_current(&old) && jsb_is_current(&new));
    let disk = fs.unmount().unwrap();
    // Every way the 4 KiB write of `new` over `old` can tear (sectors 0
    // and 7 are the ones that differ).
    for mask in 0u8..=255 {
        let mut torn = old.clone();
        for s in 0..8 {
            if mask & (1 << s) != 0 {
                torn[s * 512..(s + 1) * 512].copy_from_slice(&new[s * 512..(s + 1) * 512]);
            }
        }
        let mut d = copy(&disk);
        wr(&mut d, 1, &torn);
        let mut fs = Opfs::mount(d, clock).unwrap_or_else(|e| panic!("mask {mask:#x}: {e:?}"));
        assert!(fs.lookup(ROOT, "a").unwrap().is_some() && fs.lookup(ROOT, "b").unwrap().is_some());
        assert_clean(&mut fs);
    }
}

#[test]
fn torn_superblock_still_mounts() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    fs.create(ROOT, "a", Kind::File).unwrap();
    fs.commit().unwrap();
    let old = rd(fs.disk(), 0);
    let old_jsb = rd(fs.disk(), 1);
    fs.create(ROOT, "b", Kind::File).unwrap();
    fs.commit().unwrap();
    let new = rd(fs.disk(), 0);
    assert_ne!(old[..176], new[..176]);
    let disk = fs.unmount().unwrap();
    let last = disk.sectors() / 8 - 1;
    // Power lost while the second transaction went home: both copies of the
    // superblock torn the same way, and the journal superblock not moved.
    for mask in [0x01u8, 0x80, 0x7F, 0xFE, 0x3C] {
        let mut torn = old.clone();
        for s in 0..8 {
            if mask & (1 << s) != 0 {
                torn[s * 512..(s + 1) * 512].copy_from_slice(&new[s * 512..(s + 1) * 512]);
            }
        }
        let mut d = copy(&disk);
        wr(&mut d, 0, &torn);
        wr(&mut d, last, &torn);
        wr(&mut d, 1, &old_jsb);
        let mut fs = Opfs::mount(d, clock).unwrap_or_else(|e| panic!("mask {mask:#x}: {e:?}"));
        assert_eq!(fs.counters().replayed, 1);
        assert!(fs.lookup(ROOT, "a").unwrap().is_some() && fs.lookup(ROOT, "b").unwrap().is_some());
        assert_clean(&mut fs);
    }
}

#[test]
fn old_format_superblocks_are_accepted_and_rewritten() {
    let mut disk = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap().unmount().unwrap();
    // The superblocks and journal superblock as the code before the
    // first-sector CRCs wrote them: zeros there, only the full seal.
    let last = disk.sectors() / 8 - 1;
    for blk in [0, last] {
        let mut b = rd(&mut disk, blk);
        b[176..180].fill(0);
        layout::seal(&mut b);
        assert!(Super::is_legacy(&b));
        wr(&mut disk, blk, &b);
    }
    let mut j = rd(&mut disk, 1);
    j[24..28].fill(0);
    layout::seal(&mut j);
    assert!(!jsb_is_current(&j));
    wr(&mut disk, 1, &j);
    let mut fs = Opfs::mount(disk, clock).unwrap();
    assert_clean(&mut fs);
    let mut disk = fs.unmount().unwrap();
    assert!(!Super::is_legacy(&rd(&mut disk, 0)));
    assert!(!Super::is_legacy(&rd(&mut disk, last)));
    assert!(jsb_is_current(&rd(&mut disk, 1)));
}

// ---------------------------------------------------- crafted bad images ----

#[test]
fn crafted_images_give_errors_not_panics() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    let f = fs.create(ROOT, "f", Kind::File).unwrap();
    fs.write(f, 0, &[3u8; 9000]).unwrap();
    let base = fs.unmount().unwrap();
    let sb = sb_of(&mut copy(&base));

    // A root directory claiming a terabyte: refused before any walk or
    // allocation (this used to collect a Vec of size/4096 block numbers).
    let mut d = copy(&base);
    let mut root = get_inode(&mut d, ROOT);
    root.size = 1 << 40;
    put_inode(&mut d, ROOT, &root);
    let mut fs = Opfs::mount(d, clock).unwrap();
    assert!(matches!(fs.lookup(ROOT, "f"), Err(Error::Corrupt(_))));
    assert!(matches!(fs.readdir(ROOT, 0), Err(Error::Corrupt(_))));
    assert!(matches!(fs.create(ROOT, "g", Kind::File), Err(Error::Corrupt(_))));
    assert!(matches!(fs.resolve("/f/x"), Err(Error::Corrupt(_))));
    assert!(!fs.is_read_only());
    assert!(!fs.fsck().unwrap().is_empty());

    // The same with one extent of 2^32 - 1 blocks.
    let mut d = copy(&base);
    let mut root = get_inode(&mut d, ROOT);
    root.size = u64::from(u32::MAX) * BLOCK as u64;
    root.entries[0] = Extent { logical: 0, len: u32::MAX, physical: sb.data_start };
    root.count = 1;
    put_inode(&mut d, ROOT, &root);
    let mut fs = Opfs::mount(d, clock).unwrap();
    assert!(matches!(fs.lookup(ROOT, "f"), Err(Error::Corrupt(_))));
    assert!(matches!(fs.readdir(ROOT, 0), Err(Error::Corrupt(_))));

    // A directory whose blocks overlap each other.
    let mut d = copy(&base);
    let mut root = get_inode(&mut d, ROOT);
    let p = root.entries[0].physical;
    root.entries[1] = Extent { logical: 1, len: 1, physical: p };
    root.count = 2;
    root.size = 2 * BLOCK as u64;
    put_inode(&mut d, ROOT, &root);
    let mut fs = Opfs::mount(d, clock).unwrap();
    assert!(matches!(fs.lookup(ROOT, "zzz"), Err(Error::Corrupt(_))));

    // A file whose extent points at the superblock, or past the volume, or
    // whose extents are out of order.
    for (what, e) in [
        ("metadata", vec![Extent { logical: 0, len: 3, physical: 0 }]),
        ("past the end", vec![Extent { logical: 0, len: 3, physical: sb.blocks - 2 }]),
        ("wrapping", vec![Extent { logical: 0, len: 3, physical: u64::MAX - 1 }]),
        ("out of order", vec![Extent { logical: 2, len: 1, physical: sb.data_start + 10 }, Extent { logical: 0, len: 3, physical: sb.data_start + 20 }]),
        ("empty", vec![Extent { logical: 0, len: 0, physical: sb.data_start + 10 }]),
    ] {
        let mut d = copy(&base);
        let mut n = get_inode(&mut d, f);
        n.entries[..e.len()].copy_from_slice(&e);
        n.count = e.len() as u16;
        put_inode(&mut d, f, &n);
        let mut fs = Opfs::mount(d, clock).unwrap();
        let mut buf = [0u8; 100];
        assert!(matches!(fs.read(f, 0, &mut buf), Err(Error::Corrupt(_))), "{what}");
        assert!(matches!(fs.write(f, 0, b"x"), Err(Error::Corrupt(_))), "{what}");
        assert!(matches!(fs.truncate(f, 0), Err(Error::Corrupt(_))), "{what}");
        assert!(matches!(fs.unlink(ROOT, "f"), Ok(()) | Err(Error::Corrupt(_))), "{what}");
        assert!(!fs.is_read_only(), "{what}");
        fs.commit().unwrap();
    }

    // A file size beyond what extents can map.
    let mut d = copy(&base);
    let (b, o) = inode_loc(&sb, f);
    let mut blk = rd(&mut d, b);
    blk[o + 8..o + 16].copy_from_slice(&u64::MAX.to_le_bytes());
    layout::seal(&mut blk[o..o + INODE_SIZE]);
    wr(&mut d, b, &blk);
    let mut fs = Opfs::mount(d, clock).unwrap();
    assert!(matches!(fs.stat(f), Err(Error::Corrupt(_))));

    // An orphan list that loops: the mount ends, the volume is usable.
    let mut d = copy(&base);
    let mut n = get_inode(&mut d, f);
    n.links = 0;
    n.next_orphan = f;
    put_inode(&mut d, f, &n);
    let mut s = sb_of(&mut d);
    s.orphans = f;
    put_sb(&mut d, &s);
    let mut fs = Opfs::mount(d, clock).unwrap();
    fs.create(ROOT, "after", Kind::File).unwrap();
    fs.commit().unwrap();
}

#[test]
fn an_orphan_that_cannot_be_deleted_does_not_stop_the_mount() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    let f = fs.create(ROOT, "f", Kind::File).unwrap();
    fs.write(f, 0, &[1u8; 20_000]).unwrap();
    fs.open(f);
    fs.unlink(ROOT, "f").unwrap();
    fs.commit().unwrap();
    let mut d = crash(&mut fs, MemDisk::new(0, 512));
    // Damage the orphan's inode.
    let sb = sb_of(&mut d);
    let (b, o) = inode_loc(&sb, f);
    let mut blk = rd(&mut d, b);
    blk[o + 100] ^= 0xFF;
    wr(&mut d, b, &blk);
    let mut fs = Opfs::mount(d, clock).unwrap();
    assert_eq!(fs.counters().orphans_cleaned, 0);
    assert!(!fs.fsck().unwrap().is_empty());
    let g = fs.create(ROOT, "g", Kind::File).unwrap();
    fs.write(g, 0, b"still writable").unwrap();
    fs.unmount().unwrap();
}

// ------------------------------------------------------- stored names ----

#[test]
fn a_name_is_found_as_it_is_stored() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    // (Several blocks of the folder.)
    let all: Vec<Ino> = (0..500).map(|i| fs.create(ROOT, &format!("Long Name of File {i}.TXT"), Kind::File).unwrap()).collect();
    for i in [0, 1, 250, 499] {
        let (ino, name) = fs.lookup_stored(ROOT, &format!("long name OF file {i}.txt")).unwrap().unwrap();
        assert_eq!((ino, name), (all[i], format!("Long Name of File {i}.TXT")));
    }
    assert_eq!(fs.lookup_stored(ROOT, "long name of file 500.txt").unwrap(), None);
}

// ------------------------------------------------------- reformatting ----

#[test]
fn reformatting_with_the_same_uuid_does_not_replay_the_old_journal() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    let a = fs.create(ROOT, "old.txt", Kind::File).unwrap();
    fs.write(a, 0, b"from the old volume").unwrap();
    fs.create(ROOT, "old dir", Kind::Dir).unwrap();
    fs.commit().unwrap();
    let disk = fs.unmount().unwrap();
    // Same uuid, same clock: still a different first sequence number.
    let mut fs = Opfs::format(disk, &opts(), clock).unwrap();
    assert_eq!(fs.counters().replayed, 0);
    assert_eq!(fs.lookup(ROOT, "old.txt").unwrap(), None);
    assert_eq!(fs.readdir(ROOT, 0).unwrap(), None);
    assert_clean(&mut fs);
    let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
    assert_eq!(fs.counters().replayed, 0);
    assert_eq!(fs.readdir(ROOT, 0).unwrap(), None);
    assert_clean(&mut fs);
}

// ------------------------------------------------- rename and extents ----

/// Writes to a new file until the volume is full, to the last block.
fn fill<D: Disk>(fs: &mut Opfs<D>, name: &str) -> Ino {
    let f = fs.create(ROOT, name, Kind::File).unwrap();
    let mut off = 0;
    for chunk in [1usize << 20, 4096] {
        let data = vec![0x5Au8; chunk];
        loop {
            match fs.write(f, off, &data) {
                Ok(_) => off += chunk as u64,
                Err(Error::NoSpace) => break,
                Err(e) => panic!("{e:?}"),
            }
        }
    }
    fs.commit().unwrap();
    f
}

#[test]
fn rename_that_cannot_add_the_name_changes_nothing() {
    let mut fs = Opfs::format(MemDisk::new(12 << 20, 512), &opts(), clock).unwrap();
    let d1 = fs.create(ROOT, "d1", Kind::Dir).unwrap();
    let d2 = fs.create(ROOT, "d2", Kind::Dir).unwrap();
    let a = fs.create(d1, "a", Kind::File).unwrap();
    fs.write(a, 0, b"precious").unwrap();
    // Fill d2's only block exactly: a 16-byte entry, 19 of 208 bytes and 8
    // more of 16 bytes make 4096.
    fs.create(d2, "ssssssss", Kind::File).unwrap();
    for i in 0..19 {
        fs.create(d2, &format!("{i:02}{}", "x".repeat(198)), Kind::File).unwrap();
    }
    for i in 0..8 {
        fs.create(d2, &format!("tail{i:04}"), Kind::File).unwrap();
    }
    assert_eq!(fs.stat(d2).unwrap().size, BLOCK as u64);
    fill(&mut fs, "fill");
    assert_eq!(fs.info().free_blocks, 0);
    let before = tree(&mut fs);
    // The new name needs a new directory block, and there is none.
    assert_eq!(fs.rename(d1, "a", d2, &"n".repeat(100), false), Err(Error::NoSpace));
    // Replacing an entry whose slot is too small for the new spelling
    // ("ſ" is "S" too, but two bytes): the victim must survive as well.
    assert_eq!(fs.rename(d1, "a", d2, "ſſſſſſſſ", true), Err(Error::NoSpace));
    assert!(!fs.is_read_only());
    assert_eq!(tree(&mut fs), before);
    assert_clean(&mut fs);
    let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
    assert_eq!(tree(&mut fs), before);
    assert_clean(&mut fs);
    // With room (the victim's own slot), replacing works and keeps the file.
    fs.rename(d1, "a", d2, "SSSSSSSS", true).unwrap();
    let (x, _) = fs.lookup(d2, "ssssssss").unwrap().unwrap();
    assert_eq!(x, a);
    let mut buf = [0u8; 8];
    fs.read(x, 0, &mut buf).unwrap();
    assert_eq!(&buf, b"precious");
    assert_clean(&mut fs);
}

#[test]
fn writes_needing_an_extent_block_are_refused_before_allocating() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 4096), &opts(), clock).unwrap();
    let a = fs.create(ROOT, "a", Kind::File).unwrap();
    let b = fs.create(ROOT, "b", Kind::File).unwrap();
    // 510 one-block extents (two extent blocks), with a hole after each.
    for i in 0..510u64 {
        fs.write(a, 2 * i * 4096, &[i as u8 | 1; 4096]).unwrap();
        fs.write(b, i * 4096, &[0xBB; 4096]).unwrap();
    }
    assert_eq!(fs.stat(a).unwrap().blocks, 512);
    let c = fill(&mut fs, "c");
    // Exactly one free block.
    let size = fs.stat(c).unwrap().size;
    fs.truncate(c, size - 4096).unwrap();
    fs.commit().unwrap();
    assert_eq!(fs.info().free_blocks, 1);
    let before = tree(&mut fs);
    // Filling the hole at block 1 takes the last block for the data and
    // then needs a third extent block.
    assert_eq!(fs.write(a, 4096, &[0xEE; 4096]), Err(Error::NoSpace));
    // The same over block 0 too: refused before block 0 changes (its new
    // contents used to be copied in before the extent block was missed,
    // and the next commit wrote them).
    assert_eq!(fs.write(a, 0, &[0xEE; 8192]), Err(Error::NoSpace));
    assert_eq!(fs.write(a, 100, &[0xEE; 8000]), Err(Error::NoSpace));
    assert!(!fs.is_read_only());
    assert_eq!(fs.info().free_blocks, 1);
    assert_eq!(tree(&mut fs), before);
    assert_clean(&mut fs);
    let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
    assert_eq!(tree(&mut fs), before);
    assert_clean(&mut fs);
}

// ---------------------------------------------------------- stale tails ----

#[test]
fn growing_a_file_never_exposes_bytes_past_its_old_end() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    let f = fs.create(ROOT, "f", Kind::File).unwrap();
    fs.write(f, 0, &[0x11; 100]).unwrap();
    let mut base = fs.unmount().unwrap();
    // What an interrupted write past the end can leave on disk.
    let p = get_inode(&mut base, f).entries[0].physical;
    let mut blk = rd(&mut base, p);
    blk[100..].fill(0xEE);
    wr(&mut base, p, &blk);

    let check = |fs: &mut Opfs<MemDisk>, size: usize| {
        let mut buf = vec![0x77u8; size];
        assert_eq!(fs.read(f, 0, &mut buf).unwrap(), size);
        assert!(buf[..100].iter().all(|&x| x == 0x11));
        assert!(!buf[100..].contains(&0xEE), "stale bytes came back");
    };
    // Truncating up.
    let mut fs = Opfs::mount(copy(&base), clock).unwrap();
    fs.truncate(f, 8192).unwrap();
    check(&mut fs, 8192);
    // Writing past the end, in the same block and in a later one.
    for at in [3000u64, 5000] {
        let mut fs = Opfs::mount(copy(&base), clock).unwrap();
        fs.write(f, at, b"x").unwrap();
        check(&mut fs, at as usize);
        // And it lasts.
        let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
        check(&mut fs, at as usize);
    }
}

// ------------------------------------------------------ deleted dirs ----

#[test]
fn nothing_can_be_added_to_a_deleted_directory() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    let d = fs.create(ROOT, "d", Kind::Dir).unwrap();
    let f = fs.create(ROOT, "f", Kind::File).unwrap();
    fs.open(d);
    fs.unlink(ROOT, "d").unwrap();
    assert_eq!(fs.create(d, "x", Kind::File), Err(Error::NotFound));
    assert_eq!(fs.create(d, "y", Kind::Dir), Err(Error::NotFound));
    assert_eq!(fs.rename(ROOT, "f", d, "f", false), Err(Error::NotFound));
    assert_eq!(fs.lookup(ROOT, "f").unwrap(), Some((f, Kind::File)));
    fs.close(d).unwrap();
    assert_clean(&mut fs);
}

#[test]
fn shrinking_the_cache_keeps_uncommitted_metadata() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    fs.set_cache_blocks(4096);
    for i in 0..100 {
        let f = fs.create(ROOT, &format!("f{i}"), Kind::File).unwrap();
        fs.write(f, 0, format!("file {i}").as_bytes()).unwrap();
    }
    fs.set_cache_blocks(64);
    let g = fs.create(ROOT, "g", Kind::File).unwrap();
    fs.write(g, 0, &vec![9u8; 1 << 20]).unwrap();
    assert_clean(&mut fs);
    let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
    for i in 0..100 {
        let (f, _) = fs.lookup(ROOT, &format!("f{i}")).unwrap().unwrap();
        let mut buf = vec![0u8; 16];
        let n = fs.read(f, 0, &mut buf).unwrap();
        assert_eq!(&buf[..n], format!("file {i}").as_bytes());
    }
    assert_clean(&mut fs);
}

// ------------------------------------------------- backup superblock ----

#[test]
fn the_backup_superblock_stays_current_and_a_mount_from_it_recounts() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    for i in 0..20u32 {
        let f = fs.create(ROOT, &format!("f{i}"), Kind::File).unwrap();
        fs.write(f, 0, &vec![i as u8; 1000 * i as usize + 1]).unwrap();
    }
    let o = fs.create(ROOT, "orphan", Kind::File).unwrap();
    fs.write(o, 0, &[7u8; 50_000]).unwrap();
    fs.open(o);
    fs.unlink(ROOT, "orphan").unwrap();
    fs.commit().unwrap();
    let before = tree(&mut fs);
    let mut d = crash(&mut fs, MemDisk::new(0, 512));
    let sb = sb_of(&mut d);
    let last = sb.blocks - 1;
    // Journaled together with the primary: identical.
    assert_eq!(rd(&mut d, 0), rd(&mut d, last));
    assert_eq!(sb.orphans, o);
    // A stale backup (all the old code ever wrote) and a primary that is gone.
    let mut stale = sb.clone();
    stale.free_blocks = sb.blocks - sb.data_start - 1;
    stale.free_inodes = sb.inodes - 2;
    stale.orphans = 0;
    let mut b = vec![0u8; BLOCK];
    stale.encode(&mut b);
    wr(&mut d, last, &b);
    wr(&mut d, 0, &vec![0u8; BLOCK]);
    let mut fs = Opfs::mount(d, clock).unwrap();
    assert_eq!(fs.counters().orphans_cleaned, 1);
    assert_eq!(tree(&mut fs), before);
    assert_clean(&mut fs);
    let mut d = fs.unmount().unwrap();
    assert_eq!(rd(&mut d, 0), rd(&mut d, last));
    assert_eq!(sb_of(&mut d).orphans, 0);
}

// ----------------------------------------- failed commits, failed steps ----

#[test]
fn failed_commit_makes_the_volume_read_only_until_remounted() {
    let mut fs = Opfs::format(FailDisk::new(MemDisk::new(16 << 20, 512)), &opts(), clock).unwrap();
    let d = fs.create(ROOT, "dir", Kind::Dir).unwrap();
    let a = fs.create(d, "a", Kind::File).unwrap();
    fs.write(a, 0, &[1u8; 10_000]).unwrap();
    let base = fs.unmount().unwrap().d;
    let content: Vec<u8> = (0..50_000u32).map(|i| (i * 7 + i / 300) as u8).collect();
    // [neither change made it, both did]
    let mut outcomes = [0usize; 2];
    for flush in [false, true] {
        for k in 0.. {
            let mut fs = Opfs::mount(FailDisk::new(copy(&base)), clock).unwrap();
            let n = fs.create(d, "new", Kind::File).unwrap();
            fs.write(n, 0, &content).unwrap();
            fs.unlink(d, "a").unwrap();
            let disk = fs.disk();
            if flush {
                disk.flush_at = Some(disk.flushes + k);
            } else {
                disk.write_at = Some(disk.writes + k);
            }
            match fs.commit() {
                Ok(()) => break,
                Err(e) => assert_eq!(e, Error::Io),
            }
            assert!(fs.is_read_only());
            assert_eq!(fs.commit(), Err(Error::ReadOnly));
            assert_eq!(fs.create(ROOT, "x", Kind::File), Err(Error::ReadOnly));
            assert_eq!(fs.write(n, 0, b"x"), Err(Error::ReadOnly));
            assert_eq!(fs.truncate(n, 0), Err(Error::ReadOnly));
            assert_eq!(fs.unlink(d, "new"), Err(Error::ReadOnly));
            assert_eq!(fs.rename(d, "new", ROOT, "y", false), Err(Error::ReadOnly));
            assert_eq!(fs.set_info(n, Some(0), [None; 4]), Err(Error::ReadOnly));
            // What is in memory can still be read.
            assert!(fs.lookup(d, "new").unwrap().is_some());
            let disk = crash(&mut fs, FailDisk::new(MemDisk::new(0, 512)));
            // Mounting again replays what reached the journal: the whole
            // transaction or none of it.
            let mut fs = Opfs::mount(disk.d, clock).unwrap();
            assert_clean(&mut fs);
            match fs.lookup(d, "new").unwrap() {
                Some((n, _)) => {
                    let mut buf = vec![0u8; content.len()];
                    assert_eq!(fs.read(n, 0, &mut buf).unwrap(), content.len());
                    assert!(buf == content, "flush {flush} k {k}");
                    assert_eq!(fs.lookup(d, "a").unwrap(), None);
                    outcomes[1] += 1;
                }
                None => {
                    assert!(fs.lookup(d, "a").unwrap().is_some());
                    outcomes[0] += 1;
                }
            }
        }
    }
    assert!(outcomes[0] > 0 && outcomes[1] > 0, "{outcomes:?}");
}

type Op = std::boxed::Box<dyn Fn(&mut Opfs<FailDisk>) -> Result<()>>;

#[test]
fn an_io_error_inside_an_operation_changes_nothing() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    let d1 = fs.create(ROOT, "d1", Kind::Dir).unwrap();
    let d2 = fs.create(ROOT, "d2", Kind::Dir).unwrap();
    let a = fs.create(d1, "a", Kind::File).unwrap();
    fs.write(a, 0, &[0xA1; 30_000]).unwrap();
    let b = fs.create(d1, "b", Kind::File).unwrap();
    fs.write(b, 0, &[0xB1; 30_000]).unwrap();
    let v = fs.create(d2, "victim", Kind::File).unwrap();
    fs.write(v, 0, &[0x71; 20_000]).unwrap();
    // A full first block in d2, so adding a name there needs a new one.
    for i in 0..60 {
        fs.create(d2, &format!("entry number {i:03} with a longish name"), Kind::File).unwrap();
    }
    // A file with holes and a dozen extents (an extent block).
    let g = fs.create(d1, "gaps", Kind::File).unwrap();
    for i in 0..12u64 {
        fs.write(g, i * 3 * 4096, &[i as u8; 4096]).unwrap();
        fs.write(a, 30_000 + i * 4096, &[0xA2; 4096]).unwrap();
    }
    let base = fs.unmount().unwrap();
    let ops: Vec<(&str, Op)> = vec![
        ("move", std::boxed::Box::new(move |fs| fs.rename(d1, "a", d2, "moved here with a long name", false))),
        ("replace", std::boxed::Box::new(move |fs| fs.rename(d1, "a", d2, "victim", true))),
        ("case", std::boxed::Box::new(move |fs| fs.rename(d1, "a", d1, "A", false))),
        ("create", std::boxed::Box::new(move |fs| fs.create(d2, "a new file with a long name", Kind::File).map(|_| ()))),
        ("mkdir", std::boxed::Box::new(move |fs| fs.create(d1, "sub", Kind::Dir).map(|_| ()))),
        ("fill holes", std::boxed::Box::new(move |fs| fs.write(g, 4096, &[0xEE; 4 * 4096]).map(|_| ()))),
        ("truncate", std::boxed::Box::new(move |fs| fs.truncate(g, 5000))),
        ("unlink", std::boxed::Box::new(move |fs| fs.unlink(d1, "b"))),
    ];
    for (what, op) in &ops {
        let before = tree(&mut Opfs::mount(copy(&base), clock).unwrap());
        let mut failures = 0;
        for k in 0.. {
            let mut fs = Opfs::mount(FailDisk::new(copy(&base)), clock).unwrap();
            let disk = fs.disk();
            let fail_at = disk.reads + k;
            disk.read_at = Some(fail_at);
            let r = op(&mut fs);
            let reads = fs.disk().reads;
            fs.disk().read_at = None;
            assert!(!fs.is_read_only(), "{what} at read {k}");
            fs.commit().unwrap();
            assert_clean(&mut fs);
            match r {
                // No read failed: every point has been tried.
                Ok(()) if reads <= fail_at => break,
                // The failing read was an optional one (an unlink's cleanup,
                // left to the next mount): consistent all the same.
                Ok(()) => {}
                Err(Error::Io) => {
                    failures += 1;
                    assert_eq!(tree(&mut fs), before, "{what} failing at read {k}");
                    let mut fs = Opfs::mount(fs.unmount().unwrap().d, clock).unwrap();
                    assert_eq!(tree(&mut fs), before, "{what} failing at read {k}, remounted");
                    assert_clean(&mut fs);
                }
                Err(e) => panic!("{what} at read {k}: {e:?}"),
            }
        }
        assert!(failures > 0, "{what}");
    }
}

// --------------------------------------------- bounded steps on big volumes ----

/// The physical blocks of a file, from a raw image.
fn file_blocks<D: Disk>(d: &mut D, ino: Ino) -> Vec<u64> {
    let n = get_inode(d, ino);
    let mut ext = Vec::new();
    for e in &n.entries[..usize::from(n.count)] {
        if n.depth == 0 {
            ext.push(*e);
        } else {
            ext.extend(layout::decode_extent_block(&rd(d, e.physical), ino).unwrap());
        }
    }
    ext.iter().flat_map(|e| e.physical..e.physical + u64::from(e.len)).collect()
}

#[test]
fn deleting_a_huge_single_extent_file_takes_bounded_steps() {
    // 1100 bitmap blocks' worth of volume (140 GiB, sparse).
    let o = FormatOptions { inodes: 1024, ..opts() };
    let mut fs = Opfs::format(SparseDisk::new(1100 * BITS_PER_BLOCK + 4096), &o, clock).unwrap();
    let f = fs.create(ROOT, "huge", Kind::File).unwrap();
    let g = fs.create(ROOT, "open", Kind::File).unwrap();
    let k = fs.create(ROOT, "keep", Kind::File).unwrap();
    fs.write(k, 0, b"kept").unwrap();
    let mut d = fs.unmount().unwrap();
    // Two files of one extent each over 520 bitmap blocks (17 million
    // blocks): freeing one changes more bitmap blocks than a transaction
    // can hold (journal::MAX_TXN).
    let mut sb = sb_of(&mut d);
    let len = 520 * BITS_PER_BLOCK;
    assert!(520 > journal::MAX_TXN);
    for (i, ino) in [f, g].into_iter().enumerate() {
        let start = sb.data_start + 3 * BITS_PER_BLOCK + i as u64 * (len + 1000);
        set_bits(&mut d, sb.block_bitmap, start, start + len, true);
        let mut n = get_inode(&mut d, ino);
        n.entries[0] = Extent { logical: 0, len: len as u32, physical: start };
        n.count = 1;
        n.size = len * BLOCK as u64 - 10;
        n.blocks = len;
        put_inode(&mut d, ino, &n);
        sb.free_blocks -= len;
    }
    put_sb(&mut d, &sb);
    let free = sb.free_blocks;
    let mut fs = Opfs::mount(d, clock).unwrap();
    let commits = fs.counters().commits;
    fs.unlink(ROOT, "huge").unwrap();
    assert_eq!(fs.info().free_blocks, free + len);
    assert!(fs.counters().commits > commits, "deleted in one transaction?");
    // The other one is deleted by the mount after a crash, as an orphan.
    fs.open(g);
    fs.unlink(ROOT, "open").unwrap();
    fs.commit().unwrap();
    let d = crash(&mut fs, SparseDisk::new(0));
    let mut fs = Opfs::mount(d, clock).unwrap();
    assert_eq!(fs.counters().orphans_cleaned, 1);
    assert_eq!(fs.info().free_blocks, free + 2 * len);
    let (kk, _) = fs.lookup(ROOT, "keep").unwrap().unwrap();
    let mut buf = [0u8; 4];
    fs.read(kk, 0, &mut buf).unwrap();
    assert_eq!(&buf, b"kept");
    let mut d = fs.unmount().unwrap();
    // The bitmap really is clear again.
    let sb = sb_of(&mut d);
    let start = sb.data_start + 3 * BITS_PER_BLOCK;
    for bb in start / BITS_PER_BLOCK + 1..(start + 2 * len) / BITS_PER_BLOCK {
        assert!(rd(&mut d, sb.block_bitmap + bb).iter().all(|&x| x == 0), "bitmap block {bb}");
    }
}

#[test]
fn fragmented_writes_and_scattered_directories_take_bounded_steps() {
    // 720 bitmap blocks' worth of volume, every bitmap block full but for
    // one free block: each block written lands in another bitmap block.
    let o = FormatOptions { inodes: 1024, ..opts() };
    let mut fs = Opfs::format(SparseDisk::new(720 * BITS_PER_BLOCK + 4096), &o, clock).unwrap();
    let f = fs.create(ROOT, "frag", Kind::File).unwrap();
    let mut d = fs.unmount().unwrap();
    let mut sb = sb_of(&mut d);
    let mut holes = 0;
    for i in 0..sb.block_bitmap_blocks {
        let from = (i * BITS_PER_BLOCK).max(sb.data_start);
        let to = ((i + 1) * BITS_PER_BLOCK).min(sb.blocks - 1);
        if from + 1000 >= to {
            continue;
        }
        let used = rd(&mut d, sb.block_bitmap + i);
        set_bits(&mut d, sb.block_bitmap, from, to, true);
        // Keep the blocks that were in use (the root's) as they were.
        let mut b = rd(&mut d, sb.block_bitmap + i);
        b.iter_mut().zip(&used).for_each(|(x, &u)| *x |= u);
        let h = ((from + 1000) % BITS_PER_BLOCK) as usize;
        assert_eq!(used[h / 8] & (1 << (h % 8)), 0);
        b[h / 8] &= !(1 << (h % 8));
        wr(&mut d, sb.block_bitmap + i, &b);
        holes += 1;
    }
    sb.free_blocks = holes;
    put_sb(&mut d, &sb);
    let mut fs = Opfs::mount(d, clock).unwrap();
    let data: Vec<u8> = (0..650 * 4096u32).map(|i| (i / 4096 + i % 251) as u8).collect();
    fs.write(f, 0, &data).unwrap();
    // 650 data blocks and 3 extent blocks.
    assert_eq!(fs.info().free_blocks, holes - 653);
    let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
    let mut back = vec![0u8; data.len()];
    fs.read(f, 0, &mut back).unwrap();
    assert!(back == data);
    let mut d = fs.unmount().unwrap();

    // Now make it an empty directory of 650 scattered blocks and delete it.
    let blocks = file_blocks(&mut d, f);
    assert_eq!(blocks.len(), 650);
    let mut empty = vec![0u8; BLOCK];
    empty[4..6].copy_from_slice(&(BLOCK as u16).to_le_bytes());
    for &b in &blocks {
        wr(&mut d, b, &empty);
    }
    let mut n = get_inode(&mut d, f);
    n.kind = KIND_DIR;
    n.size = 650 * BLOCK as u64;
    n.parent = ROOT;
    n.attributes = 0x10;
    put_inode(&mut d, f, &n);
    let (blk, off) = find_dirent(&mut d, ROOT, "frag");
    let mut b = rd(&mut d, blk);
    b[off + 7] = KIND_DIR as u8;
    wr(&mut d, blk, &b);
    let mut fs = Opfs::mount(d, clock).unwrap();
    assert_eq!(fs.readdir(f, 0).unwrap(), None);
    fs.unlink(ROOT, "frag").unwrap();
    assert_eq!(fs.info().free_blocks, holes);
    let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
    assert_eq!(fs.info().free_blocks, holes);
    assert_eq!(fs.lookup(ROOT, "frag").unwrap(), None);
}

// ------------------------------------------------ crashes with torn writes ----

/// A disk that can lose power: writes since the last flush are pending, and
/// a crash keeps each of them whole, not at all, a prefix of its sectors or
/// any subset of its sectors (only 512-byte sectors are atomic).
struct TornDisk {
    durable: Vec<u8>,
    pending: Vec<(u64, Vec<u8>)>,
    budget: Option<u64>,
    writes: u64,
    crashed: bool,
}

impl TornDisk {
    fn new(bytes: usize) -> Self {
        TornDisk { durable: vec![0; bytes], pending: Vec::new(), budget: None, writes: 0, crashed: false }
    }

    fn after_crash(&self, rng: &mut Rng) -> MemDisk {
        let mut d = self.durable.clone();
        for (lba, data) in &self.pending {
            let n = data.len() / 512;
            let keep: Vec<bool> = match rng.below(4) {
                0 => vec![false; n],
                1 => vec![true; n],
                2 => {
                    let k = rng.below(n as u64 + 1) as usize;
                    (0..n).map(|i| i < k).collect()
                }
                _ => (0..n).map(|_| rng.below(2) == 0).collect(),
            };
            for (i, _) in keep.iter().enumerate().filter(|(_, k)| **k) {
                let o = (*lba as usize + i) * 512;
                d[o..o + 512].copy_from_slice(&data[i * 512..(i + 1) * 512]);
            }
        }
        MemDisk::from_vec(d, 512)
    }
}

impl Disk for TornDisk {
    fn sector_size(&self) -> u32 {
        512
    }
    fn sectors(&self) -> u64 {
        (self.durable.len() / 512) as u64
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()> {
        let o = lba as usize * 512;
        buf.copy_from_slice(&self.durable[o..o + buf.len()]);
        for (plba, data) in &self.pending {
            let (ps, pe) = (*plba as usize * 512, *plba as usize * 512 + data.len());
            let (s, e) = (o.max(ps), (o + buf.len()).min(pe));
            if s < e {
                buf[s - o..e - o].copy_from_slice(&data[s - ps..e - ps]);
            }
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<()> {
        if self.crashed || self.budget.is_some_and(|b| self.writes >= b) {
            self.crashed = true;
            return Err(Error::Io);
        }
        self.writes += 1;
        self.pending.push((lba, buf.to_vec()));
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        if self.crashed {
            return Err(Error::Io);
        }
        for (lba, data) in self.pending.drain(..) {
            let o = lba as usize * 512;
            self.durable[o..o + data.len()].copy_from_slice(&data);
        }
        Ok(())
    }
}

/// Upper-cased path -> (path as created, contents or None for a directory).
#[derive(Default, Clone)]
struct Model {
    files: BTreeMap<String, (String, Option<Vec<u8>>)>,
}

fn key(path: &str) -> String {
    path.chars().map(crate::opfs::upcase).collect()
}

const NAMES: &[&str] = &["a", "B", "Ärger", "dir", "long-name-0123456789", "b", "ſ"];

/// Applies one random operation to the volume and the model.
fn random_op<D: Disk>(fs: &mut Opfs<D>, m: &mut Model, rng: &mut Rng, touched: &mut Vec<String>) -> Result<()> {
    let dirs: Vec<String> = core::iter::once(String::new()).chain(m.files.values().filter(|(_, c)| c.is_none()).map(|(n, _)| n.clone())).collect();
    let files: Vec<String> = m.files.values().filter(|(_, c)| c.is_some()).map(|(n, _)| n.clone()).collect();
    let all: Vec<String> = m.files.values().map(|(n, _)| n.clone()).collect();
    let dir = dirs[rng.below(dirs.len() as u64) as usize].clone();
    let name = NAMES[rng.below(NAMES.len() as u64) as usize];
    match rng.below(9) {
        0..=1 => {
            let path = format!("{dir}/{name}");
            touched.push(key(&path));
            let kind = if rng.below(4) == 0 { Kind::Dir } else { Kind::File };
            let d = fs.resolve(&dir)?;
            match fs.create(d, name, kind) {
                Ok(_) => {
                    m.files.insert(key(&path), (path, (kind == Kind::File).then(Vec::new)));
                }
                Err(Error::AlreadyExists) => assert!(m.files.contains_key(&key(&path))),
                Err(e) => return Err(e),
            }
        }
        2..=4 if !files.is_empty() => {
            let path = &files[rng.below(files.len() as u64) as usize];
            touched.push(key(path));
            let ino = fs.resolve(path)?;
            let content = m.files.get_mut(&key(path)).unwrap().1.as_mut().unwrap();
            let off = rng.below(content.len() as u64 + 20_000);
            let len = [1, 100, 4096, 5000, 70_000][rng.below(5) as usize];
            let byte = rng.next() as u8;
            let data: Vec<u8> = (0..len).map(|i| byte.wrapping_add(i as u8)).collect();
            fs.write(ino, off, &data)?;
            let end = off as usize + len;
            if content.len() < end {
                content.resize(end, 0);
            }
            content[off as usize..end].copy_from_slice(&data);
        }
        5 if !files.is_empty() => {
            let path = &files[rng.below(files.len() as u64) as usize];
            touched.push(key(path));
            let ino = fs.resolve(path)?;
            let content = m.files.get_mut(&key(path)).unwrap().1.as_mut().unwrap();
            let size = rng.below(content.len() as u64 * 2 + 10);
            fs.truncate(ino, size)?;
            content.resize(size as usize, 0);
        }
        6 if !all.is_empty() => {
            let path = all[rng.below(all.len() as u64) as usize].clone();
            touched.push(key(&path));
            let (pdir, pname) = path.rsplit_once('/').unwrap();
            let d = fs.resolve(pdir)?;
            let has_children = m.files.keys().any(|k| k.starts_with(&format!("{}/", key(&path))));
            match fs.unlink(d, pname) {
                Ok(()) => {
                    assert!(!has_children);
                    m.files.remove(&key(&path));
                }
                Err(Error::DirectoryNotEmpty) => assert!(has_children),
                Err(e) => return Err(e),
            }
        }
        7 if !all.is_empty() => {
            let src = all[rng.below(all.len() as u64) as usize].clone();
            let dst = format!("{dir}/{name}");
            touched.push(key(&src));
            touched.push(key(&dst));
            let (sdir, sname) = src.rsplit_once('/').unwrap();
            let (sd, td) = (fs.resolve(sdir)?, fs.resolve(&dir)?);
            let src_is_dir = m.files[&key(&src)].1.is_none();
            let into_self = key(&dst).starts_with(&format!("{}/", key(&src)));
            let replace = rng.below(2) == 0;
            let target = m.files.get(&key(&dst)).cloned();
            match fs.rename(sd, sname, td, name, replace) {
                Ok(()) => {
                    assert!(!into_self, "moved {src} into itself");
                    let entry = m.files.remove(&key(&src)).unwrap();
                    m.files.remove(&key(&dst));
                    let prefix = format!("{}/", key(&src));
                    let moved: Vec<String> = m.files.keys().filter(|k| k.starts_with(&prefix)).cloned().collect();
                    for k in moved {
                        let (n, c) = m.files.remove(&k).unwrap();
                        let rest = &n[src.len()..];
                        m.files.insert(key(&format!("{dst}{rest}")), (format!("{dst}{rest}"), c));
                    }
                    m.files.insert(key(&dst), (dst, entry.1));
                }
                Err(Error::InvalidArgument) => assert!(into_self),
                Err(Error::AlreadyExists) => assert!(target.is_some() && !replace),
                Err(Error::IsADirectory) => assert!(target.is_some_and(|t| t.1.is_none()) && !src_is_dir),
                Err(Error::NotADirectory) => assert!(src_is_dir),
                Err(Error::DirectoryNotEmpty) => assert!(target.is_some()),
                Err(e) => return Err(e),
            }
        }
        _ => {}
    }
    Ok(())
}

/// Paths whose model entry differs between `a` and `b`.
fn changed(a: &Model, b: &Model) -> Vec<String> {
    let mut out: Vec<String> = a.files.iter().filter(|(k, v)| b.files.get(*k) != Some(v)).map(|(k, _)| k.clone()).collect();
    out.extend(b.files.keys().filter(|k| !a.files.contains_key(*k)).cloned());
    out
}

/// Runs a workload on a disk that loses power after `budget` writes, then
/// checks the volume a few torn outcomes leave: it mounts, is consistent,
/// and everything synced and not touched since is intact.
fn torn_run(seed: u64, budget: u64) -> u64 {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut disk = TornDisk::new(24 << 20);
    Opfs::format(&mut disk, &opts(), clock).unwrap().unmount().unwrap();
    disk.budget = Some(budget);
    let mut synced = Model::default();
    let mut m = Model::default();
    let mut touched: Vec<String> = Vec::new();
    if let Ok(mut fs) = Opfs::mount(&mut disk, clock) {
        fs.set_cache_blocks(150);
        for _ in 0..250 {
            let before = m.clone();
            // random_op notes the paths it works on (a failed operation may
            // still have written some of its data); this catches the rest.
            let r = random_op(&mut fs, &mut m, &mut rng, &mut touched);
            touched.extend(changed(&before, &m));
            match r {
                Ok(()) => {}
                Err(Error::Io) => break,
                Err(e) => panic!("seed {seed} budget {budget}: {e:?}"),
            }
            if rng.below(12) == 0 {
                match fs.commit() {
                    Ok(()) => {
                        synced = m.clone();
                        touched.clear();
                    }
                    Err(Error::Io) => break,
                    Err(e) => panic!("{e:?}"),
                }
            }
        }
    }
    let writes = disk.writes;
    let is_touched = |k: &str| touched.iter().any(|t| t == k || k.starts_with(&format!("{t}/")) || t.starts_with(&format!("{k}/")));
    for _ in 0..3 {
        let mut crashed = disk.after_crash(&mut rng);
        let mut fs = Opfs::mount(&mut crashed, clock).unwrap_or_else(|e| panic!("seed {seed} budget {budget}: mount after crash: {e:?}"));
        let errors = fs.fsck().unwrap();
        assert!(errors.is_empty(), "seed {seed} budget {budget}: fsck after crash: {errors:#?}");
        for (k, (path, content)) in &synced.files {
            if is_touched(k) {
                continue;
            }
            let ino = fs.resolve(path).unwrap_or_else(|e| panic!("seed {seed} budget {budget}: synced {path} lost: {e:?}"));
            if let Some(c) = content {
                assert_eq!(fs.stat(ino).unwrap().size, c.len() as u64, "seed {seed} budget {budget}: {path} size");
                let mut buf = vec![0u8; c.len()];
                fs.read(ino, 0, &mut buf).unwrap();
                assert!(buf == *c, "seed {seed} budget {budget}: synced {path} damaged");
            }
        }
        fs.unmount().unwrap();
        let mut fs = Opfs::mount(&mut crashed, clock).unwrap();
        assert!(fs.fsck().unwrap().is_empty());
    }
    writes
}

#[test]
fn crashes_with_torn_writes_at_many_points() {
    let mut runs = 0;
    for seed in 1..=8u64 {
        let total = torn_run(seed, u64::MAX);
        let step = (total / 25).max(1);
        let mut budget = 1 + seed % 5;
        while budget < total {
            torn_run(seed, budget);
            runs += 1;
            budget += step + seed % 7;
        }
    }
    assert!(runs > 150, "only {runs} crash points tried");
}

// ------------------------------------------------- counters at their limit ----

#[test]
fn freeing_never_stores_free_counts_the_next_mount_refuses() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    let f = fs.create(ROOT, "f", Kind::File).unwrap();
    fs.write(f, 0, &[3u8; 9000]).unwrap();
    let g = fs.create(ROOT, "g", Kind::File).unwrap();
    fs.write(g, 0, b"kept").unwrap();
    let mut d = fs.unmount().unwrap();
    // Both counts at their highest possible value while blocks and inodes
    // are in use (what the code before the backup fixes wrote into the
    // primary after mounting from the format-time backup).
    let mut sb = sb_of(&mut d);
    sb.free_inodes = sb.inodes - 2;
    sb.free_blocks = sb.data_blocks();
    put_sb(&mut d, &sb);
    let mut fs = Opfs::mount(d, clock).unwrap();
    // Freeing three blocks and an inode used to push both past their
    // limits, into both superblock copies: no later mount succeeded.
    fs.unlink(ROOT, "f").unwrap();
    let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
    // Counted again when they would have gone past the limit: right now.
    assert_clean(&mut fs);
    let mut d = fs.unmount().unwrap();
    sb_of(&mut d).validate().unwrap();

    // Counts and an orphan head that are impossible already (a damaged or
    // crafted volume): the layout is fine, so it mounts and counts again.
    let mut sb = sb_of(&mut d);
    sb.free_blocks = sb.data_blocks() + 7;
    sb.free_inodes = sb.inodes + 3;
    sb.orphans = sb.inodes + 9;
    put_sb(&mut d, &sb);
    let mut fs = Opfs::mount(d, clock).unwrap();
    assert_clean(&mut fs);
    let (gg, _) = fs.lookup(ROOT, "g").unwrap().unwrap();
    let mut buf = [0u8; 4];
    fs.read(gg, 0, &mut buf).unwrap();
    assert_eq!(&buf, b"kept");
    let mut d = fs.unmount().unwrap();
    // Written back valid, in both copies.
    let last = sb.blocks - 1;
    Super::decode(&rd(&mut d, 0)).unwrap();
    Super::decode(&rd(&mut d, last)).unwrap();
    let mut fs = Opfs::mount(d, clock).unwrap();
    assert_clean(&mut fs);
}

// ------------------------------------------------------ damaged orphans ----

#[test]
fn a_damaged_orphan_list_never_reaches_the_superblock_or_a_live_file() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    let k = fs.create(ROOT, "keep", Kind::File).unwrap();
    fs.write(k, 0, b"kept").unwrap();
    let f = fs.create(ROOT, "f", Kind::File).unwrap();
    fs.write(f, 0, &[1u8; 20_000]).unwrap();
    let h = fs.create(ROOT, "h", Kind::File).unwrap();
    fs.write(h, 0, &[2u8; 5000]).unwrap();
    // Both open and unlinked: the orphan list is h -> f.
    fs.open(f);
    fs.unlink(ROOT, "f").unwrap();
    fs.open(h);
    fs.unlink(ROOT, "h").unwrap();
    fs.commit().unwrap();
    let base = crash(&mut fs, MemDisk::new(0, 512));
    let inodes = sb_of(&mut copy(&base)).inodes;
    // f's link (with a valid checksum) past the inodes, at the root, at
    // itself, and back at h.
    for (what, bad) in [("past the inodes", inodes + 5), ("the root", ROOT), ("itself", f), ("a loop", h)] {
        let mut d = copy(&base);
        assert_eq!(sb_of(&mut d).orphans, h);
        let mut n = get_inode(&mut d, f);
        n.next_orphan = bad;
        put_inode(&mut d, f, &n);
        let mut fs = Opfs::mount(d, clock).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert_eq!(fs.counters().orphans_cleaned, 2, "{what}");
        // New files that may reuse the freed inodes.
        let mut made = Vec::new();
        for i in 0..3 {
            let x = fs.create(ROOT, &format!("after{i}"), Kind::File).unwrap();
            fs.write(x, 0, format!("alive {i}").as_bytes()).unwrap();
            made.push(x);
        }
        assert!(made.contains(&f) || made.contains(&h), "{what}: freed inodes not reused");
        // The next mount neither refuses the superblock (an orphan head of
        // inodes + 5 or the root) nor deletes a new file (a head left at a
        // freed inode that a new file then took).
        let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap_or_else(|e| panic!("{what}: remount: {e:?}"));
        assert_eq!(fs.counters().orphans_cleaned, 0, "{what}");
        for i in 0..3 {
            let (x, _) = fs.lookup(ROOT, &format!("after{i}")).unwrap().unwrap_or_else(|| panic!("{what}: after{i} lost"));
            let mut buf = [0u8; 7];
            assert_eq!(fs.read(x, 0, &mut buf).unwrap(), 7, "{what}");
            assert_eq!(buf, *format!("alive {i}").as_bytes(), "{what}");
        }
        assert_clean(&mut fs);
    }
    // A head that names a live file (damage) is not deleted either.
    let mut d = copy(&base);
    let mut sb = sb_of(&mut d);
    sb.orphans = k;
    put_sb(&mut d, &sb);
    let mut fs = Opfs::mount(d, clock).unwrap();
    assert_eq!(fs.counters().orphans_cleaned, 0);
    let mut buf = [0u8; 4];
    fs.read(k, 0, &mut buf).unwrap();
    assert_eq!(&buf, b"kept");
    assert_eq!(fs.lookup(ROOT, "keep").unwrap(), Some((k, Kind::File)));
}

#[test]
fn renaming_over_a_damaged_entry_that_names_the_root_is_refused() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    fs.create(ROOT, "x", Kind::File).unwrap();
    let y = fs.create(ROOT, "y", Kind::File).unwrap();
    fs.write(y, 0, b"why").unwrap();
    let mut d = fs.unmount().unwrap();
    // "x" now names the root (as a file).
    let (blk, off) = find_dirent(&mut d, ROOT, "x");
    let mut b = rd(&mut d, blk);
    b[off..off + 4].copy_from_slice(&ROOT.to_le_bytes());
    wr(&mut d, blk, &b);
    let mut fs = Opfs::mount(d, clock).unwrap();
    // Replacing "x" used to drop the root's only link and delete the root.
    assert_eq!(fs.rename(ROOT, "y", ROOT, "x", true), Err(Error::AccessDenied));
    assert_eq!(fs.unlink(ROOT, "x"), Err(Error::AccessDenied));
    assert!(!fs.is_read_only());
    let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
    assert_eq!(fs.lookup(ROOT, "y").unwrap(), Some((y, Kind::File)));
    assert_eq!(fs.stat(ROOT).unwrap().links, 1);
}

// ------------------------------------------ writes that fail before data ----

/// Fills the volume to the last block, with as many files (`prefix0`,
/// `prefix1`, ...) as fragmentation needs.
fn fill_all<D: Disk>(fs: &mut Opfs<D>, prefix: &str) {
    let mut k = 0;
    for chunk in [1usize << 20, 4096] {
        let data = vec![0x5Au8; chunk];
        loop {
            let f = fs.create(ROOT, &format!("{prefix}{k}"), Kind::File).unwrap();
            k += 1;
            let mut off = 0;
            let full = loop {
                match fs.write(f, off, &data) {
                    Ok(_) => off += chunk as u64,
                    Err(Error::TooLarge) => break false,
                    Err(Error::NoSpace) => break true,
                    Err(e) => panic!("{e:?}"),
                }
            };
            if full {
                break;
            }
        }
    }
    fs.commit().unwrap();
}

#[test]
fn a_write_with_too_many_extents_changes_no_data() {
    let mut fs = Opfs::format(MemDisk::new(64 << 20, 4096), &opts(), clock).unwrap();
    let spare = fs.create(ROOT, "spare", Kind::File).unwrap();
    fs.write(spare, 0, &[0xDD; 4 * 4096]).unwrap();
    // The most extents a file can have (ten full extent blocks), one block
    // each with a hole after it.
    let a = fs.create(ROOT, "a", Kind::File).unwrap();
    let max = 10 * 255u64;
    for i in 0..max {
        fs.write(a, 2 * i * 4096, &[i as u8 | 1; 4096]).unwrap();
    }
    assert_eq!(fs.stat(a).unwrap().blocks, max + 10);
    // Everything else in use, the gaps after a's blocks too; then four
    // free blocks away from them.
    fill_all(&mut fs, "c");
    fs.unlink(ROOT, "spare").unwrap();
    fs.commit().unwrap();
    let free = fs.info().free_blocks;
    assert!(free >= 4);
    // Over block 0 and into the hole at block 1: the new block cannot
    // join block 0's extent, and a 2551st extent does not fit. Block 0
    // used to be overwritten before that was found out.
    assert_eq!(fs.write(a, 0, &[0xEE; 8192]), Err(Error::TooLarge));
    assert_eq!(fs.write(a, 1000, &[0xEE; 4096]), Err(Error::TooLarge));
    assert!(!fs.is_read_only());
    assert_eq!(fs.info().free_blocks, free);
    let check = |fs: &mut Opfs<MemDisk>| {
        let mut buf = vec![0u8; 8192];
        fs.read(a, 0, &mut buf).unwrap();
        assert!(buf[..4096].iter().all(|&x| x == 1), "block 0 changed");
        assert!(buf[4096..].iter().all(|&x| x == 0), "the hole changed");
        assert_eq!(fs.stat(a).unwrap().blocks, max + 10);
    };
    check(&mut fs);
    let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
    check(&mut fs);
    assert_clean(&mut fs);
}

// ---------------------------------------- operations that fail part way ----

#[test]
fn a_failed_read_inside_a_write_changes_no_data() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    let f = fs.create(ROOT, "f", Kind::File).unwrap();
    fs.write(f, 0, &[0x11; 8 * 4096]).unwrap();
    let mut base = fs.unmount().unwrap();
    let p = file_blocks(&mut base, f)[5];
    let before = tree(&mut Opfs::mount(copy(&base), clock).unwrap());
    // Bytes 4000..20500 change blocks 0 and 5 in part: block 5 cannot be
    // read. Block 0 used to be changed (and committed) before that.
    let mut disk = FailDisk::new(copy(&base));
    disk.bad_lba = Some(p * 8 + 3);
    let mut fs = Opfs::mount(disk, clock).unwrap();
    assert_eq!(fs.write(f, 4000, &[0x22; 16_500]), Err(Error::Io));
    assert!(!fs.is_read_only());
    fs.disk().bad_lba = None;
    fs.commit().unwrap();
    assert_eq!(tree(&mut fs), before);
    let mut fs = Opfs::mount(fs.unmount().unwrap().d, clock).unwrap();
    assert_eq!(tree(&mut fs), before);
    assert_clean(&mut fs);
}

#[test]
fn a_large_operation_that_fails_part_way_makes_the_volume_read_only() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    // A file of 300 blocks (two write steps) and one of 40 extents (two
    // truncate steps).
    let f = fs.create(ROOT, "big", Kind::File).unwrap();
    let content: Vec<u8> = (0..300 * 4096u32).map(|i| (i / 4096 + i % 13) as u8).collect();
    fs.write(f, 0, &content).unwrap();
    let g = fs.create(ROOT, "gaps", Kind::File).unwrap();
    for i in 0..40u64 {
        fs.write(g, 2 * i * 4096, &[i as u8 + 1; 4096]).unwrap();
    }
    assert_eq!(fs.stat(g).unwrap().blocks, 41);
    let mut base = fs.unmount().unwrap();
    let before = tree(&mut Opfs::mount(copy(&base), clock).unwrap());

    // A write over all of "big" whose second step cannot read the last
    // block, which it changes in part. The first step is done by then:
    // the next commit would have made half of the write permanent.
    let last = *file_blocks(&mut base, f).last().unwrap();
    let mut disk = FailDisk::new(copy(&base));
    disk.bad_lba = Some(last * 8);
    let mut fs = Opfs::mount(disk, clock).unwrap();
    assert_eq!(fs.write(f, 0, &vec![0x22; 300 * 4096 - 100]), Err(Error::Io));
    assert!(fs.is_read_only());
    assert_eq!(fs.commit(), Err(Error::ReadOnly));
    assert_eq!(fs.write(f, 0, b"x"), Err(Error::ReadOnly));
    let disk = crash(&mut fs, FailDisk::new(MemDisk::new(0, 512)));
    // Mounting again: as before the write.
    let mut fs = Opfs::mount(disk.d, clock).unwrap();
    assert!(!fs.is_read_only());
    assert_eq!(tree(&mut fs), before);
    assert_clean(&mut fs);

    // A truncate whose second step meets damage (a block of "gaps" marked
    // free) after the first freed 32 extents.
    let mut d = copy(&base);
    let sb = sb_of(&mut d);
    let blocks = file_blocks(&mut d, g);
    assert_eq!(blocks.len(), 40);
    set_bits(&mut d, sb.block_bitmap, blocks[3], blocks[3] + 1, false);
    let mut fs = Opfs::mount(d, clock).unwrap();
    assert!(matches!(fs.truncate(g, 0), Err(Error::Corrupt(_))));
    assert!(fs.is_read_only());
    assert_eq!(fs.unlink(ROOT, "big"), Err(Error::ReadOnly));
    // What is in memory is still whole: the truncate's first step, not
    // half of the second.
    let size = fs.stat(g).unwrap().size;
    assert!(size > 4 * 2 * 4096 && size < 80 * 4096, "{size}");
    let d = crash(&mut fs, MemDisk::new(0, 512));
    let mut fs = Opfs::mount(d, clock).unwrap();
    assert_eq!(tree(&mut fs), before);
}

// ------------------------------------------------- final review (round 3) ----

fn read_whole<D: Disk>(fs: &mut Opfs<D>, ino: Ino) -> Vec<u8> {
    let mut v = vec![0u8; fs.stat(ino).unwrap().size as usize];
    fs.read(ino, 0, &mut v).unwrap();
    v
}

/// A shrink that never committed leaves the file as it was: it writes no
/// data in place (whether the commit fails or the power goes after the
/// cache wrote blocks back).
#[test]
fn a_shrink_that_never_commits_changes_nothing() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    let f = fs.create(ROOT, "f", Kind::File).unwrap();
    fs.write(f, 0, &[0xAB; 10_000]).unwrap();
    let g = fs.create(ROOT, "g", Kind::File).unwrap();
    fs.write(g, 0, &vec![0x11u8; 400 * 4096]).unwrap();
    let base = fs.unmount().unwrap();
    let same = |c: &[u8]| (c.len() == 10_000 || c.len() == 5000) && c.iter().all(|&x| x == 0xAB);
    // A commit that fails at each of its writes.
    for k in 0.. {
        let mut fs = Opfs::mount(FailDisk::new(copy(&base)), clock).unwrap();
        fs.truncate(f, 5000).unwrap();
        let w = fs.disk().writes;
        fs.disk().write_at = Some(w + k);
        if fs.commit().is_ok() {
            break;
        }
        let d = crash(&mut fs, FailDisk::new(MemDisk::new(0, 512)));
        let mut fs = Opfs::mount(d.d, clock).unwrap();
        assert!(same(&read_whole(&mut fs, f)), "commit failing at write {k}");
    }
    // Power loss after unrelated reads pushed blocks out of the cache.
    let mut fs = Opfs::mount(copy(&base), clock).unwrap();
    fs.set_cache_blocks(64);
    fs.truncate(f, 5000).unwrap();
    let mut buf = vec![0u8; 4096];
    for i in 0..400u64 {
        fs.read(g, i * 4096, &mut buf).unwrap();
    }
    let d = crash(&mut fs, MemDisk::new(0, 512));
    let mut fs = Opfs::mount(d, clock).unwrap();
    assert!(same(&read_whole(&mut fs, f)));
}

/// After a shrink, every way of growing reads zeros past the old end, in
/// memory and after a remount.
#[test]
fn growing_after_a_shrink_reads_zeros() {
    for how in 0..4 {
        let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
        let f = fs.create(ROOT, "f", Kind::File).unwrap();
        fs.write(f, 0, &[0xAB; 10_000]).unwrap();
        fs.truncate(f, 5000).unwrap();
        if how >= 2 {
            fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
        }
        if how % 2 == 0 {
            fs.truncate(f, 9000).unwrap();
        } else {
            fs.write(f, 8999, &[0xCD]).unwrap();
        }
        for pass in 0..2 {
            let c = read_whole(&mut fs, f);
            assert_eq!(c.len(), 9000);
            assert!(c[..5000].iter().all(|&x| x == 0xAB), "how {how} pass {pass}");
            assert!(c[5000..8999].iter().all(|&x| x == 0), "how {how} pass {pass}: stale bytes came back");
            fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
        }
    }
}

/// The last block (the backup superblock) is never handed out, even when
/// its bitmap bit was lost.
#[test]
fn the_backup_superblock_block_is_never_allocated() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    for i in 0..3 {
        fs.create(ROOT, &format!("old{i}"), Kind::File).unwrap();
    }
    let mut d = fs.unmount().unwrap();
    let sb = sb_of(&mut d);
    let last = sb.blocks - 1;
    // The root's only directory block, moved next to the backup superblock.
    let mut root = get_inode(&mut d, ROOT);
    assert_eq!(root.count, 1);
    let p = root.entries[0].physical;
    let blk = rd(&mut d, p);
    wr(&mut d, last - 1, &blk);
    set_bits(&mut d, sb.block_bitmap, last - 1, last, true);
    set_bits(&mut d, sb.block_bitmap, p, p + 1, false);
    root.entries[0] = Extent { logical: 0, len: 1, physical: last - 1 };
    put_inode(&mut d, ROOT, &root);
    // The damage: the backup superblock's bit is clear.
    set_bits(&mut d, sb.block_bitmap, last, last + 1, false);
    let mut fs = Opfs::mount(d, clock).unwrap();
    let mut i = 0;
    while fs.stat(ROOT).unwrap().size <= BLOCK as u64 {
        fs.create(ROOT, &format!("new file with a long name {i:04}"), Kind::File).unwrap();
        i += 1;
    }
    fs.commit().unwrap();
    let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
    assert_eq!(fs.lookup(ROOT, "old1").unwrap().map(|x| x.1), Some(Kind::File));
    assert!(fs.lookup(ROOT, &format!("new file with a long name {:04}", i - 1)).unwrap().is_some());
}

fn r3_run(disk_bytes: usize, other_blocks: u32, small_cache_after: bool) -> u64 {
    let mut fs = Opfs::format(MemDisk::new(disk_bytes, 512), &opts(), clock).unwrap();
    let f = fs.create(ROOT, "big", Kind::File).unwrap();
    let content: Vec<u8> = (0..300 * 4096u32).map(|i| (i / 4096 + i % 13) as u8).collect();
    fs.write(f, 0, &content).unwrap();
    let o = fs.create(ROOT, "other", Kind::File).unwrap();
    let oc: Vec<u8> = (0..other_blocks * 4096).map(|i| (i % 251) as u8).collect();
    fs.write(o, 0, &oc).unwrap();
    let mut base = fs.unmount().unwrap();
    let before = tree(&mut Opfs::mount(copy(&base), clock).unwrap());
    let last = *file_blocks(&mut base, f).last().unwrap();
    let mut disk = FailDisk::new(copy(&base));
    disk.bad_lba = Some(last * 8);
    let mut fs = Opfs::mount(disk, clock).unwrap();
    assert_eq!(fs.write(f, 0, &vec![0x22; 300 * 4096 - 100]), Err(Error::Io));
    assert!(fs.is_read_only());
    if small_cache_after {
        fs.set_cache_blocks(64);
    }
    let w0 = fs.disk().writes;
    // Only reads from here on.
    let mut buf = vec![0u8; other_blocks as usize * 4096];
    assert_eq!(fs.read(o, 0, &mut buf).unwrap(), buf.len());
    assert_eq!(buf, oc);
    let writes = fs.disk().writes - w0;
    let disk = crash(&mut fs, FailDisk::new(MemDisk::new(0, 512)));
    let mut fs = Opfs::mount(disk.d, clock).unwrap();
    assert_eq!(tree(&mut fs), before);
    writes
}

/// A read-only volume writes nothing, not even file data its cache evicts.
#[test]
fn a_read_only_volume_writes_nothing_on_eviction() {
    assert_eq!(r3_run(16 << 20, 100, true), 0);
    assert_eq!(r3_run(64 << 20, 4200, false), 0);
}

/// A directory going from 10 inline extents to an extent block, with one
/// free block: the extent-block allocation fails and nothing changes.
#[test]
fn a_failed_extent_block_allocation_changes_nothing() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 4096), &opts(), clock).unwrap();
    let d = fs.create(ROOT, "d", Kind::Dir).unwrap();
    let h = fs.create(ROOT, "h", Kind::File).unwrap();
    let c = fill(&mut fs, "c");
    let size = fs.stat(c).unwrap().size;
    fs.truncate(c, size - 64 * 4096).unwrap();
    fs.commit().unwrap();
    let mut k = 0u32;
    let mut grow = |fs: &mut Opfs<MemDisk>| {
        let s0 = fs.stat(d).unwrap().size;
        while fs.stat(d).unwrap().size == s0 {
            fs.create(d, &format!("{k:05}{}", "x".repeat(195)), Kind::File).unwrap();
            k += 1;
        }
    };
    for i in 0..10u64 {
        grow(&mut fs);
        if i < 9 {
            // So the next directory block cannot extend the last extent.
            fs.write(h, i * 4096, &[0x11; 4096]).unwrap();
        }
    }
    for j in 0..18 {
        fs.create(d, &format!("f{j:04}{}", "x".repeat(195)), Kind::File).unwrap();
    }
    assert_eq!(fs.stat(d).unwrap().size, 10 * 4096);
    fs.commit().unwrap();
    let mut disk = fs.unmount().unwrap();
    let dn = get_inode(&mut disk, d);
    assert_eq!((dn.depth, dn.count), (0, 10));
    let mut fs = Opfs::mount(disk, clock).unwrap();
    let c2 = fill(&mut fs, "c2");
    let size = fs.stat(c2).unwrap().size;
    fs.truncate(c2, size - 4096).unwrap();
    fs.commit().unwrap();
    assert_eq!(fs.info().free_blocks, 1);
    let before = tree(&mut fs);
    // An 11th directory block and the first extent block: 2 > 1.
    assert_eq!(fs.create(d, &format!("zz{}", "y".repeat(198)), Kind::File), Err(Error::NoSpace));
    assert!(!fs.is_read_only());
    assert_eq!(fs.info().free_blocks, 1);
    assert_eq!(tree(&mut fs), before);
    assert_clean(&mut fs);
    let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
    assert_eq!(tree(&mut fs), before);
    assert_clean(&mut fs);
}

/// An entry whose kind byte disagrees with its inode is refused before
/// anything changes: a "file" entry naming a directory, a directory's own
/// entry flipped to "file", and a rename onto a "file" entry naming the
/// target directory itself.
#[test]
fn entries_whose_kind_disagrees_with_the_inode_are_refused() {
    let setup = || {
        let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
        let d = fs.create(ROOT, "D", Kind::Dir).unwrap();
        let c = fs.create(d, "child", Kind::File).unwrap();
        fs.write(c, 0, b"child data").unwrap();
        fs.create(ROOT, "x", Kind::File).unwrap();
        fs.create(d, "x", Kind::File).unwrap();
        let y = fs.create(ROOT, "y", Kind::File).unwrap();
        fs.write(y, 0, b"why").unwrap();
        (fs.unmount().unwrap(), d, c)
    };
    let set_ino = |disk: &mut MemDisk, dir: Ino, name: &str, ino: Ino| {
        let (blk, off) = find_dirent(disk, dir, name);
        let mut b = rd(disk, blk);
        b[off..off + 4].copy_from_slice(&ino.to_le_bytes());
        wr(disk, blk, &b);
    };
    // 1. ROOT/x names D.
    let (mut disk, d, c) = setup();
    set_ino(&mut disk, ROOT, "x", d);
    let mut fs = Opfs::mount(disk, clock).unwrap();
    assert!(matches!(fs.unlink(ROOT, "x"), Err(Error::Corrupt(_))));
    assert!(!fs.is_read_only());
    assert_eq!(fs.resolve("D/child"), Ok(c));
    // 2. D's own entry says "file".
    let (mut disk, _, c) = setup();
    let (blk, off) = find_dirent(&mut disk, ROOT, "D");
    let mut b = rd(&mut disk, blk);
    b[off + 7] = 1;
    wr(&mut disk, blk, &b);
    let mut fs = Opfs::mount(disk, clock).unwrap();
    assert!(matches!(fs.unlink(ROOT, "D"), Err(Error::Corrupt(_))));
    let di = fs_root_child(&mut fs);
    assert_eq!(fs.lookup(di, "child").unwrap().map(|x| x.0), Some(c));
    // 3. D/x names D itself: replacing it must not delete D.
    let (mut disk, d, c) = setup();
    set_ino(&mut disk, d, "x", d);
    let mut fs = Opfs::mount(disk, clock).unwrap();
    assert!(matches!(fs.rename(ROOT, "y", d, "x", true), Err(Error::Corrupt(_))));
    assert_eq!(fs.resolve("D/child"), Ok(c));
    assert!(fs.lookup(ROOT, "y").unwrap().is_some());
}

/// The inode of ROOT/D, however its entry's kind byte reads.
fn fs_root_child(fs: &mut Opfs<MemDisk>) -> Ino {
    fs.lookup(ROOT, "D").unwrap().unwrap().0
}
