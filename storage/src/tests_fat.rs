//! FAT tests added with the Phase 3 review fixes: hostile boot sectors and
//! chains, sizes past the volume, rename failures, 8.3 aliases, long-name
//! validation, incremental table writes and FAT32's reserved bits.

use crate::fat::{Fat, FatType};
use crate::{Disk, Error, MemDisk, Result};
use std::cell::Cell;
use std::rc::Rc;

fn clock() -> u64 {
    crate::time::filetime(2024, 5, 6, 7, 8, 10)
}

fn fat16() -> Fat<MemDisk> {
    let fs = Fat::format(MemDisk::new(16 << 20, 512), "T16", 1, clock).unwrap();
    assert_eq!(fs.kind, FatType::Fat16);
    fs
}

fn fat32() -> Fat<MemDisk> {
    let fs = Fat::format(MemDisk::new(100 << 20, 512), "T32", 2, clock).unwrap();
    assert_eq!(fs.kind, FatType::Fat32);
    fs
}

fn image(fs: Fat<MemDisk>) -> Vec<u8> {
    fs.unmount().unwrap().data
}

fn mount(img: Vec<u8>) -> Result<Fat<MemDisk>> {
    Fat::mount(MemDisk::from_vec(img, 512), clock)
}

fn get16(d: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([d[o], d[o + 1]])
}
fn get32(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}
fn set16(d: &mut [u8], o: usize, v: u16) {
    d[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn set32(d: &mut [u8], o: usize, v: u32) {
    d[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

/// (reserved, fats, sectors per FAT, root start, data start) of an image.
fn layout(d: &[u8]) -> (usize, usize, usize, usize, usize) {
    let reserved = usize::from(get16(d, 14));
    let fats = usize::from(d[16]);
    let fs = if get16(d, 22) != 0 { usize::from(get16(d, 22)) } else { get32(d, 36) as usize };
    let root = reserved + fats * fs;
    let data = root + (usize::from(get16(d, 17)) * 32).div_ceil(512);
    (reserved, fats, fs, root, data)
}

fn read_all(fs: &mut Fat<MemDisk>, path: &str) -> Vec<u8> {
    let n = fs.resolve(path).unwrap();
    let mut b = vec![0u8; n.size as usize];
    assert_eq!(fs.read(&n, 0, &mut b).unwrap(), b.len());
    b
}

#[test]
fn crafted_boot_sectors_fail_to_mount() {
    assert!(matches!(mount(vec![0u8; 1 << 20]), Err(Error::Corrupt(_))));
    let base = image(fat16());
    let (_, _, fat_sectors, _, data_start) = layout(&base);
    let bad = |patch: &dyn Fn(&mut Vec<u8>)| {
        let mut d = base.clone();
        patch(&mut d);
        mount(d).err()
    };
    // A FAT far too small for the clusters it must describe.
    assert!(matches!(bad(&|d| set16(d, 22, 1)), Some(Error::Corrupt(_))));
    assert!(matches!(bad(&|d| d[16] = 0), Some(Error::Corrupt(_))));
    assert!(matches!(bad(&|d| d[13] = 0), Some(Error::Corrupt(_))));
    assert!(matches!(bad(&|d| d[13] = 3), Some(Error::Corrupt(_))));
    assert!(matches!(bad(&|d| set16(d, 11, 1024)), Some(Error::Corrupt(_))));
    assert!(matches!(bad(&|d| set16(d, 14, 0)), Some(Error::Corrupt(_))));
    // More sectors than the disk has.
    assert!(matches!(bad(&|d| { set16(d, 19, 0); set32(d, 32, 1 << 30) }), Some(Error::Corrupt(_))));
    // No data clusters at all.
    assert!(matches!(bad(&|d| { d[13] = 2; set16(d, 19, (data_start + 1) as u16) }), Some(Error::Corrupt(_))));
    assert!(matches!(bad(&|d| set16(d, 22, (fat_sectors * 300) as u16)), Some(Error::Corrupt(_))));
    assert!(matches!(bad(&|d| d[510] = 0), Some(Error::Corrupt(_))));

    let base = image(fat32());
    let bad = |patch: &dyn Fn(&mut Vec<u8>)| {
        let mut d = base.clone();
        patch(&mut d);
        mount(d).err()
    };
    // Sizes whose products wrap in 32 bits.
    assert!(matches!(bad(&|d| set32(d, 36, 0x8000_0000)), Some(Error::Corrupt(_))));
    assert!(matches!(bad(&|d| { d[16] = 1; set32(d, 36, 0x0080_0000) }), Some(Error::Corrupt(_))));
    assert!(matches!(bad(&|d| set32(d, 44, 0)), Some(Error::Corrupt(_))));
    assert!(matches!(bad(&|d| set32(d, 44, 0x0FFF_FFF0)), Some(Error::Corrupt(_))));
    // An FSInfo sector outside the reserved area is ignored, not used:
    // sector 0x7FFF, given an FSInfo signature, stays as it was.
    let mut d = base.clone();
    set16(&mut d, 48, 0x7FFF);
    let o = 0x7FFF * 512;
    set32(&mut d, o, 0x4161_5252);
    set32(&mut d, o + 484, 0x6141_7272);
    let before = d[o..o + 512].to_vec();
    let mut fs = mount(d).unwrap();
    fs.put_file("/a.txt", b"a").unwrap();
    let d = image(fs);
    assert_eq!(d[o..o + 512], before[..]);
}

#[test]
fn sizes_past_the_volume_fail_without_leaking() {
    let mut fs = fat16();
    let root = fs.root();
    let mut f = fs.create(&root, "big.bin", false).unwrap();
    let free = fs.free_clusters();
    assert_eq!(fs.truncate(&mut f, u32::MAX), Err(Error::NoSpace));
    assert_eq!(fs.free_clusters(), free);
    assert_eq!(fs.write(&mut f, 0xFFFF_0000, b"x"), Err(Error::NoSpace));
    assert_eq!(fs.free_clusters(), free);
    assert_eq!(fs.write(&mut f, u64::from(u32::MAX), b"xy"), Err(Error::TooLarge));
    let n = fs.lookup(&root, "big.bin").unwrap().unwrap();
    assert_eq!((n.size, n.first_cluster), (0, 0));
    // Exactly the free space works, reads as zeros, and is all given back.
    let total = u64::from(free) * u64::from(fs.cluster_bytes());
    fs.truncate(&mut f, total as u32).unwrap();
    assert_eq!(fs.free_clusters(), 0);
    let mut b = vec![1u8; 70_000];
    assert_eq!(fs.read(&f, total - 70_000, &mut b).unwrap(), 70_000);
    assert!(b.iter().all(|&x| x == 0));
    assert_eq!(fs.write(&mut f, total, b"x"), Err(Error::NoSpace));
    assert_eq!(fs.lookup(&root, "big.bin").unwrap().unwrap().size as u64, total);
    fs.truncate(&mut f, 0).unwrap();
    assert_eq!(fs.free_clusters(), free);
    let mut fs = mount(image(fs)).unwrap();
    assert_eq!(fs.free_clusters(), free);
    assert_eq!(fs.resolve("/big.bin").unwrap().size, 0);
}

#[test]
fn growing_zeroes_stale_bytes() {
    let mut fs = fat16();
    let root = fs.root();
    let mut f = fs.create(&root, "s.bin", false).unwrap();
    fs.write(&mut f, 0, &[0xAB; 3000]).unwrap();
    fs.truncate(&mut f, 10).unwrap();
    fs.truncate(&mut f, 3000).unwrap();
    let b = read_all(&mut fs, "/s.bin");
    assert!(b[..10].iter().all(|&x| x == 0xAB) && b[10..].iter().all(|&x| x == 0));
    fs.truncate(&mut f, 10).unwrap();
    fs.write(&mut f, 2000, b"Z").unwrap();
    let b = read_all(&mut fs, "/s.bin");
    assert_eq!(b.len(), 2001);
    assert!(b[10..2000].iter().all(|&x| x == 0) && b[2000] == b'Z');
}

#[test]
fn renames_that_fail_change_nothing() {
    let mut fs = fat16();
    let root = fs.root();
    let mut f = fs.create(&root, "readme.txt", false).unwrap();
    fs.write(&mut f, 0, b"hello").unwrap();
    // A new spelling of the same name, even with replace, keeps the file.
    fs.rename(&root, "readme.txt", &root, "README.TXT", true).unwrap();
    assert_eq!(fs.resolve("/readme.txt").unwrap().name, "README.TXT");
    assert_eq!(read_all(&mut fs, "/README.TXT"), b"hello");
    fs.rename(&root, "README.TXT", &root, "ReadMe.txt", true).unwrap();
    assert_eq!(fs.resolve("/README.TXT").unwrap().name, "ReadMe.txt");
    // Bad target names fail before anything is removed.
    let long = "x".repeat(256);
    for bad in ["report.", "report ", "..", "a\\b", "a:b", long.as_str()] {
        assert!(fs.rename(&root, "readme.txt", &root, bad, false).is_err(), "{bad}");
        assert_eq!(read_all(&mut fs, "/readme.txt"), b"hello");
    }
    // Replacing a file frees its clusters; a directory is never replaced.
    let mut o = fs.create(&root, "other.txt", false).unwrap();
    fs.write(&mut o, 0, b"other").unwrap();
    assert_eq!(fs.rename(&root, "readme.txt", &root, "other.txt", false), Err(Error::AlreadyExists));
    let free = fs.free_clusters();
    fs.rename(&root, "readme.txt", &root, "OTHER.TXT", true).unwrap();
    assert!(fs.lookup(&root, "readme.txt").unwrap().is_none());
    assert_eq!(read_all(&mut fs, "/other.txt"), b"hello");
    assert_eq!(fs.free_clusters(), free + 1);
    fs.create_dirs("/d").unwrap();
    assert_eq!(fs.rename(&root, "other.txt", &root, "d", true), Err(Error::AccessDenied));
    let d = fs.resolve("/d").unwrap();
    assert_eq!(fs.rename(&root, "d", &d, "inside", false), Err(Error::InvalidArgument));

    // A full fixed root: the longer name does not fit, the old one stays.
    let mut fs = fat16();
    let root = fs.root();
    let mut made = 0;
    loop {
        match fs.create(&root, &format!("F{made}.TXT"), false) {
            Ok(_) => made += 1,
            Err(Error::NoSpace) => break,
            Err(e) => panic!("{e:?}"),
        }
    }
    assert_eq!(made, 511); // 512 entries, one of them the volume label
    let mut f = fs.lookup(&root, "F7.TXT").unwrap().unwrap();
    fs.write(&mut f, 0, b"seven").unwrap();
    assert_eq!(fs.rename(&root, "F7.TXT", &root, "a much longer name.txt", false), Err(Error::NoSpace));
    assert_eq!(read_all(&mut fs, "/F7.TXT"), b"seven");
    let mut fs = mount(image(fs)).unwrap();
    assert_eq!(read_all(&mut fs, "/f7.txt"), b"seven");
    let root = fs.root();
    fs.rename(&root, "F7.TXT", &root, "G7.TXT", false).unwrap();
    assert_eq!(read_all(&mut fs, "/G7.TXT"), b"seven");
}

#[test]
fn short_names_are_aliases_and_stay_unique() {
    let mut fs = fat32();
    let root = fs.root();
    fs.create(&root, "Long Name.txt", false).unwrap();
    assert_eq!(fs.create(&root, "LONGNA~1.TXT", false), Err(Error::AlreadyExists));
    assert_eq!(fs.lookup(&root, "longna~1.txt").unwrap().unwrap().name, "Long Name.txt");
    fs.create(&root, "LONGNA~3.TXT", false).unwrap();
    fs.create(&root, "Long Name 2.txt", false).unwrap();
    fs.create(&root, "Long Name 3.txt", false).unwrap();
    let mut shorts = Vec::new();
    let mut cookie = 0;
    while let Some((n, next)) = fs.readdir(&root, cookie).unwrap() {
        shorts.push(n.short);
        cookie = next;
    }
    let mut unique = shorts.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), shorts.len());
    assert_eq!(shorts.len(), 4);
}

#[test]
fn bad_long_names_fall_back_to_the_short_name() {
    let mut fs = fat16();
    let root = fs.root();
    fs.create(&root, "A rather long name.txt", false).unwrap();
    let mut img = image(fs);
    let (_, _, _, root_start, _) = layout(&img);
    let r = root_start * 512;
    let lfn: Vec<usize> = (0..512).map(|i| r + i * 32).filter(|&o| img[o + 11] == 0x0F && img[o] != 0xE5).collect();
    assert_eq!(lfn.len(), 2);
    // An ordinal past the 20-piece limit.
    img[lfn[0]] = 0x40 | 25;
    let mut fs = mount(img.clone()).unwrap();
    let root = fs.root();
    let (n, _) = fs.readdir(&root, 0).unwrap().unwrap();
    assert_eq!(n.name, "ARATHE~1.TXT");
    // After the label and the file's three entries, with the right
    // checksums so that only the sequence rules can reject them:
    // - a well-formed descending run of 21 pieces (one too many);
    // - a run with a gap (3, then 1);
    // - thirty pieces that each restart a name, the last of which is a
    //   complete one-piece name and must be used.
    let mut img = img;
    let piece = |img: &mut Vec<u8>, at: usize, ord: u8, sum: u8, ch: u8| {
        let o = r + at * 32;
        img[o..o + 32].fill(0);
        img[o] = ord;
        img[o + 11] = 0x0F;
        img[o + 13] = sum;
        for (j, k) in [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30].iter().enumerate() {
            set16(img, o + k, if j < 5 { u16::from(ch) } else if j == 5 { 0 } else { 0xFFFF });
        }
    };
    let short = |img: &mut Vec<u8>, at: usize, name: &[u8; 11]| {
        let o = r + at * 32;
        img[o..o + 32].fill(0);
        img[o..o + 11].copy_from_slice(name);
        img[o + 11] = 0x20;
    };
    let sum = |n: &[u8; 11]| n.iter().fold(0u8, |s, &c| ((s & 1) << 7).wrapping_add(s >> 1).wrapping_add(c));
    let (l21, gap, q) = (b"LONG21  TXT", b"GAPPED  TXT", b"QQQ     TXT");
    for (k, ord) in (1..=21u8).rev().enumerate() {
        piece(&mut img, 4 + k, ord | if ord == 21 { 0x40 } else { 0 }, sum(l21), b'l');
    }
    short(&mut img, 25, l21);
    piece(&mut img, 26, 0x40 | 3, sum(gap), b'g');
    piece(&mut img, 27, 1, sum(gap), b'g');
    short(&mut img, 28, gap);
    for k in 0..30 {
        piece(&mut img, 29 + k, 0x40 | 1, sum(q), b'q');
    }
    short(&mut img, 59, q);
    let mut fs = mount(img).unwrap();
    let root = fs.root();
    let mut names = Vec::new();
    let mut cookie = 0;
    while let Some((n, next)) = fs.readdir(&root, cookie).unwrap() {
        names.push(n.name);
        cookie = next;
    }
    assert_eq!(names, ["ARATHE~1.TXT", "LONG21.TXT", "GAPPED.TXT", "qqqqq"]);
}

#[test]
fn damaged_chains_give_errors() {
    let mut fs = fat16();
    let root = fs.root();
    let mut f = fs.create(&root, "c.bin", false).unwrap();
    fs.write(&mut f, 0, &[7u8; 1500]).unwrap(); // three 512-byte clusters
    fs.create_dirs("/sub").unwrap();
    let first = f.first_cluster as usize;
    let mut img = image(fs);
    let (reserved, ..) = layout(&img);
    let fat = reserved * 512;
    let third = usize::from(get16(&img, fat + usize::from(get16(&img, fat + first * 2)) * 2));
    // The last cluster points back at the first: a loop.
    set16(&mut img, fat + third * 2, first as u16);
    let mut fs = mount(img.clone()).unwrap();
    let mut n = fs.resolve("/c.bin").unwrap();
    assert_eq!(read_all(&mut fs, "/c.bin"), vec![7u8; 1500]);
    assert!(matches!(fs.write(&mut n, 1500, b"x"), Err(Error::Corrupt(_))));
    // A link past the last cluster.
    set16(&mut img, fat + third * 2, 0xFFF0);
    let mut fs = mount(img.clone()).unwrap();
    let mut n = fs.resolve("/c.bin").unwrap();
    assert!(matches!(fs.truncate(&mut n, 9000), Err(Error::Corrupt(_))));
    // A directory entry claiming cluster 0 for a subdirectory.
    let (_, _, _, root_start, _) = layout(&img);
    let r = root_start * 512;
    let sub = (0..512).map(|i| r + i * 32).find(|&o| &img[o..o + 11] == b"SUB        ").unwrap();
    set16(&mut img, sub + 26, 0);
    let mut fs = mount(img).unwrap();
    let s = fs.resolve("/sub").unwrap();
    assert!(matches!(fs.readdir(&s, 0), Err(Error::Corrupt(_))));
    assert!(matches!(fs.lookup(&s, "x"), Err(Error::Corrupt(_))));
}

/// A disk that counts writes and flushes while the file system owns it.
struct Counting {
    inner: MemDisk,
    writes: Rc<Cell<u64>>,
    flushes: Rc<Cell<u64>>,
}

impl Disk for Counting {
    fn sector_size(&self) -> u32 {
        self.inner.sector_size()
    }
    fn sectors(&self) -> u64 {
        self.inner.sectors()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()> {
        self.inner.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<()> {
        self.writes.set(self.writes.get() + (buf.len() / 512) as u64);
        self.inner.write(lba, buf)
    }
    fn flush(&mut self) -> Result<()> {
        self.flushes.set(self.flushes.get() + 1);
        Ok(())
    }
}

#[test]
fn table_writes_are_incremental() {
    let (writes, flushes) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let disk = Counting { inner: image(fat32()).into_disk(), writes: writes.clone(), flushes: flushes.clone() };
    let mut fs = Fat::mount(disk, clock).unwrap();
    fs.put_file("/a/b.txt", b"x").unwrap();
    fs.flush().unwrap();
    let (w, f) = (writes.get(), flushes.get());
    // Nothing changed: nothing is written or flushed.
    fs.flush().unwrap();
    let _ = fs.resolve("/a/b.txt").unwrap();
    fs.flush().unwrap();
    assert_eq!((writes.get(), flushes.get()), (w, f));
    // One small file: a handful of sectors, not the whole table.
    fs.put_file("/c.txt", b"y").unwrap();
    fs.flush().unwrap();
    assert!(writes.get() - w < 16, "{} sectors written", writes.get() - w);
    assert_eq!(flushes.get(), f + 1);
}

trait IntoDisk {
    fn into_disk(self) -> MemDisk;
}
impl IntoDisk for Vec<u8> {
    fn into_disk(self) -> MemDisk {
        MemDisk::from_vec(self, 512)
    }
}

#[test]
fn fat32_reserved_bits_survive() {
    let mut img = image(fat32());
    let (reserved, fats, fat_sectors, ..) = layout(&img);
    for k in 0..fats {
        let o = (reserved + k * fat_sectors) * 512 + 100 * 4;
        set32(&mut img, o, 0x1000_0000); // free, with a reserved bit set
    }
    let free_plain = mount(image(fat32())).unwrap().free_clusters();
    let mut fs = mount(img).unwrap();
    let free = fs.free_clusters();
    // The marked entry still counts as free.
    assert_eq!(free, free_plain);
    fs.put_file("/x.bin", &[1u8; 4096]).unwrap();
    assert_eq!(fs.free_clusters(), free - 8);
    let img = image(fs);
    for k in 0..fats {
        let o = (reserved + k * fat_sectors) * 512;
        assert_eq!(get32(&img, o + 100 * 4), 0x1000_0000); // untouched
        assert_eq!(get32(&img, o + 3 * 4), 4); // the new file's chain
    }
    let mut fs = mount(img).unwrap();
    assert_eq!(fs.free_clusters(), free - 8);
    assert_eq!(read_all(&mut fs, "/x.bin"), vec![1u8; 4096]);
    // A file over cluster 100: its entry changes, its top bits stay.
    fs.put_file("/y.bin", &[2u8; 512 * 100]).unwrap();
    let img = image(fs);
    for k in 0..fats {
        let v = get32(&img, (reserved + k * fat_sectors) * 512 + 100 * 4);
        assert_eq!(v & 0xF000_0000, 0x1000_0000, "{v:#x}");
        assert_ne!(v & 0x0FFF_FFFF, 0, "cluster 100 not used");
    }
    let mut fs = mount(img).unwrap();
    assert_eq!(read_all(&mut fs, "/y.bin"), vec![2u8; 512 * 100]);
}

#[test]
fn root_files_and_attributes() {
    let mut fs = fat32();
    fs.put_file("/startup.nsh", b"fs0:").unwrap();
    fs.put_file("startup2.nsh", b"fs1:").unwrap();
    assert_eq!(read_all(&mut fs, "/startup.nsh"), b"fs0:");
    assert_eq!(read_all(&mut fs, "/STARTUP2.NSH"), b"fs1:");
    let mut n = fs.resolve("/startup.nsh").unwrap();
    let (t1, t2, t3) = (crate::time::filetime(2001, 2, 3, 4, 5, 6), crate::time::filetime(2002, 3, 4, 0, 0, 0), crate::time::filetime(2003, 4, 5, 6, 7, 8));
    fs.set_info(&mut n, Some(0x01 | 0x02 | 0x10), Some(t1), Some(t2), Some(t3)).unwrap();
    let mut fs = mount(image(fs)).unwrap();
    let n = fs.resolve("/startup.nsh").unwrap();
    assert_eq!(n.attributes, 0x03); // the directory bit cannot be set
    assert_eq!((n.created, n.accessed, n.written), (t1, t2, t3));
    let mut root = fs.root();
    fs.set_info(&mut root, Some(0x01), None, None, None).unwrap();
}

#[test]
fn large_files_read_back() {
    let mut fs = fat32();
    let root = fs.root();
    let mut f = fs.create(&root, "big.dat", false).unwrap();
    let pattern = |i: usize| (i as u32).wrapping_mul(2_654_435_761).to_le_bytes()[1];
    let total = 8 << 20;
    let chunk: Vec<u8> = (0..65536).collect::<Vec<usize>>().iter().map(|&i| pattern(i)).collect();
    for k in 0..total / 65536 {
        let data: Vec<u8> = (0..65536).map(|i| pattern(k * 65536 + i)).collect();
        fs.write(&mut f, (k * 65536) as u64, &data).unwrap();
    }
    assert_eq!(chunk[..10], (0..10).map(pattern).collect::<Vec<u8>>()[..]);
    let mut fs = mount(image(fs)).unwrap();
    let n = fs.resolve("/big.dat").unwrap();
    assert_eq!(n.size as usize, total);
    let mut pos = 0usize;
    let mut buf = vec![0u8; 4093];
    while pos < total {
        let got = fs.read(&n, pos as u64, &mut buf).unwrap();
        assert!(got > 0);
        for (i, &b) in buf[..got].iter().enumerate() {
            assert_eq!(b, pattern(pos + i), "at {}", pos + i);
        }
        pos += got;
    }
}

#[test]
fn unaligned_writes_on_a_small_fat32() {
    // What ftest's large_file does: 768 writes of 4 KiB at offset i*4096+1.
    let mut fs = Fat::format(MemDisk::new(40 << 20, 512), "T", 3, clock).unwrap();
    let root = fs.root();
    let mut f = fs.create(&root, "big.bin", false).unwrap();
    let block: Vec<u8> = (0..4096).map(|i| (i * 7) as u8).collect();
    for i in 0..768u64 {
        if let Err(e) = fs.write(&mut f, i * 4096 + 1, &block) {
            panic!("write {i}: {e:?}");
        }
    }
    assert_eq!(f.size, 768 * 4096 + 1);
    let mut back = vec![0u8; 4096];
    for i in (0..768u64).step_by(97) {
        assert_eq!(fs.read(&f, i * 4096 + 1, &mut back).unwrap(), 4096);
        assert_eq!(back, block);
    }
}

#[test]
fn rename_finishes_once_the_entries_have_moved() {
    // A victim whose chain is damaged: the rename still succeeds (its
    // clusters only leak) instead of failing after the move.
    let mut fs = fat16();
    let root = fs.root();
    let mut a = fs.create(&root, "A.TXT", false).unwrap();
    fs.write(&mut a, 0, b"from a").unwrap();
    let mut b = fs.create(&root, "B.TXT", false).unwrap();
    fs.write(&mut b, 0, b"b").unwrap();
    let mut img = image(fs);
    let (_, _, _, root_start, _) = layout(&img);
    let r = root_start * 512;
    let bo = (0..512).map(|i| r + i * 32).find(|&o| &img[o..o + 11] == b"B       TXT").unwrap();
    set16(&mut img, bo + 26, 0xFFFF);
    let mut fs = mount(img).unwrap();
    let root = fs.root();
    fs.rename(&root, "A.TXT", &root, "B.TXT", true).unwrap();
    assert!(fs.lookup(&root, "A.TXT").unwrap().is_none());
    assert_eq!(read_all(&mut fs, "/B.TXT"), b"from a");
    // A directory whose ".." is damaged is not moved at all.
    let mut fs = fat16();
    let d = fs.create_dirs("/D").unwrap();
    fs.create_dirs("/E").unwrap();
    let dc = d.first_cluster as usize;
    let mut img = image(fs);
    let (_, _, _, _, data_start) = layout(&img);
    let dotdot = (data_start + dc - 2) * 512 + 32;
    img[dotdot..dotdot + 11].copy_from_slice(b"NOTDOTDOT  ");
    let mut fs = mount(img).unwrap();
    let root = fs.root();
    let e = fs.resolve("/E").unwrap();
    assert!(matches!(fs.rename(&root, "D", &e, "D", false), Err(Error::Corrupt(_))));
    assert!(fs.lookup(&root, "D").unwrap().is_some());
    assert!(fs.lookup(&e, "D").unwrap().is_none());
    // A read-only file is never replaced.
    let mut fs = fat16();
    let root = fs.root();
    fs.create(&root, "src.txt", false).unwrap();
    let mut ro = fs.create(&root, "ro.txt", false).unwrap();
    fs.set_info(&mut ro, Some(0x01), None, None, None).unwrap();
    assert_eq!(fs.rename(&root, "src.txt", &root, "ro.txt", true), Err(Error::AccessDenied));
    assert!(fs.lookup(&root, "src.txt").unwrap().is_some());
}

#[test]
fn creation_times_keep_their_hundredths() {
    let mut fs = fat32();
    fs.put_file("/t.txt", b"t").unwrap();
    let mut n = fs.resolve("/t.txt").unwrap();
    // 2003-04-05 06:07:09.37: an odd second and 37 hundredths.
    let t = crate::time::filetime(2003, 4, 5, 6, 7, 9) + 370 * 10_000;
    fs.set_info(&mut n, None, Some(t), None, None).unwrap();
    let mut fs = mount(image(fs)).unwrap();
    let mut n = fs.resolve("/t.txt").unwrap();
    assert_eq!(n.created, t);
    // Writing to the file keeps it.
    fs.write(&mut n, 1, b"u").unwrap();
    let mut fs = mount(image(fs)).unwrap();
    assert_eq!(fs.resolve("/t.txt").unwrap().created, t);
}

/// A huge disk that reads as zeros, except a boot sector.
struct Sparse {
    boot: Vec<u8>,
    sectors: u64,
}

impl Disk for Sparse {
    fn sector_size(&self) -> u32 {
        512
    }
    fn sectors(&self) -> u64 {
        self.sectors
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()> {
        buf.fill(0);
        if lba == 0 {
            buf[..512].copy_from_slice(&self.boot);
        }
        Ok(())
    }
    fn write(&mut self, _: u64, _: &[u8]) -> Result<()> {
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

#[test]
fn tables_too_big_for_memory_are_refused() {
    // FAT32 with 0x0FFF_FF00 one-sector clusters: a 1 GiB table.
    let mut boot = image(fat32())[..512].to_vec();
    let fat_sectors: u32 = (0x0FFF_FF02u32 * 4).div_ceil(512);
    let total = 32 + 2 * fat_sectors + 0x0FFF_FF00;
    boot[13] = 1;
    set16(&mut boot, 19, 0);
    set32(&mut boot, 32, total);
    set32(&mut boot, 36, fat_sectors);
    let disk = Sparse { boot, sectors: u64::from(total) };
    assert_eq!(Fat::mount(disk, clock).err(), Some(Error::Unsupported));
}
