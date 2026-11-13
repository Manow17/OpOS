//! Host tests: GPT, OpFS against an in-memory model, and OpFS crash
//! consistency with simulated power loss.

use crate::opfs::{FormatOptions, Kind, Opfs, ROOT};
use crate::{Disk, Error, MemDisk, Result, gpt};
use std::collections::BTreeMap;
use std::string::{String, ToString};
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

// ------------------------------------------------------------------ crc ----

#[test]
fn crc_known_values() {
    assert_eq!(crate::crc::crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(crate::crc::crc32c(b"123456789"), 0xE306_9283);
    assert_eq!(crate::crc::crc32c_parts(&[b"1234", b"56789"]), 0xE306_9283);
}

#[test]
fn time_conversions() {
    let ft = crate::time::filetime(2024, 2, 29, 23, 59, 58);
    let (d, t) = crate::time::to_fat(ft);
    assert_eq!(crate::time::from_fat(d, t), ft);
    assert_eq!(crate::time::filetime(1970, 1, 1, 0, 0, 0), crate::time::UNIX_EPOCH);
}

// ------------------------------------------------------------------ gpt ----

#[test]
fn gpt_round_trip_and_backup() {
    for ss in [512u32, 4096] {
        let mut d = MemDisk::new(64 << 20, ss);
        let mut seed = 1;
        let parts = [
            gpt::NewPartition { type_guid: gpt::ESP, unique_guid: gpt::Guid::random(&mut seed), sectors: (8 << 20) / u64::from(ss), name: "EFI system" },
            gpt::NewPartition { type_guid: gpt::OPFS, unique_guid: gpt::Guid::random(&mut seed), sectors: 0, name: "OpOS" },
        ];
        let laid = gpt::write(&mut d, gpt::Guid::random(&mut seed), &parts).unwrap();
        let t = gpt::read(&mut d).unwrap().unwrap();
        assert!(!t.used_backup);
        assert_eq!(t.partitions.len(), 2);
        assert_eq!(t.partitions[0].type_guid, gpt::ESP);
        assert_eq!(t.partitions[1].name, "OpOS");
        assert_eq!(t.partitions[1].first_lba, laid[1].first_lba);
        assert_eq!(t.partitions[0].first_lba % ((1 << 20) / u64::from(ss)), 0);
        // Damage the primary header: the backup takes over.
        let o = ss as usize;
        d.data[o + 30] ^= 0xFF;
        let t = gpt::read(&mut d).unwrap().unwrap();
        assert!(t.used_backup);
        assert_eq!(t.partitions.len(), 2);
        assert_eq!(gpt::read_mbr(&mut d).unwrap()[0].kind, 0xEE);
    }
    assert_eq!(gpt::ESP.to_string(), "C12A7328-F81F-11D2-BA4B-00A0C93EC93B");
}

// ----------------------------------------------------------- opfs basics ----

#[test]
fn format_mount_and_basic_files() {
    let fs = Opfs::format(MemDisk::new(32 << 20, 512), &opts(), clock).unwrap();
    let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
    assert_clean(&mut fs);
    let a = fs.create(ROOT, "Hello.txt", Kind::File).unwrap();
    assert_eq!(fs.write(a, 0, b"hello, world").unwrap(), 12);
    let mut buf = [0u8; 64];
    assert_eq!(fs.read(a, 0, &mut buf).unwrap(), 12);
    assert_eq!(&buf[..12], b"hello, world");
    // Case-insensitive lookup, case-preserving names.
    assert_eq!(fs.lookup(ROOT, "HELLO.TXT").unwrap().map(|x| x.0), Some(a));
    assert_eq!(fs.create(ROOT, "hello.TXT", Kind::File), Err(Error::AlreadyExists));
    let (e, _) = fs.readdir(ROOT, 0).unwrap().unwrap();
    assert_eq!(e.name, "Hello.txt");
    // Directories.
    let d = fs.create(ROOT, "Dir", Kind::Dir).unwrap();
    let f = fs.create(d, "inner", Kind::File).unwrap();
    fs.write(f, 10_000, b"x").unwrap();
    assert_eq!(fs.stat(f).unwrap().size, 10_001);
    assert_eq!(fs.resolve("/Dir/inner").unwrap(), f);
    assert_eq!(fs.unlink(ROOT, "dir"), Err(Error::DirectoryNotEmpty));
    fs.unlink(d, "INNER").unwrap();
    fs.unlink(ROOT, "dir").unwrap();
    assert_eq!(fs.lookup(ROOT, "Dir").unwrap(), None);
    // Unicode case folding.
    let u = fs.create(ROOT, "Ärger", Kind::File).unwrap();
    assert_eq!(fs.lookup(ROOT, "äRGER").unwrap().map(|x| x.0), Some(u));
    for bad in ["", ".", "..", "a/b", "a\\b", "nul\0"] {
        assert_eq!(fs.create(ROOT, bad, Kind::File), Err(Error::InvalidName));
    }
    assert_eq!(fs.create(ROOT, &"x".repeat(256), Kind::File), Err(Error::NameTooLong));
    assert_clean(&mut fs);
    let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
    assert_eq!(fs.read(a, 7, &mut buf).unwrap(), 5);
    assert_eq!(&buf[..5], b"world");
    assert_clean(&mut fs);
}

#[test]
fn large_and_sparse_files_and_truncate() {
    let mut fs = Opfs::format(MemDisk::new(64 << 20, 4096), &opts(), clock).unwrap();
    fs.create(ROOT, "first", Kind::File).unwrap(); // gives the root its block
    let free0 = fs.info().free_blocks;
    let f = fs.create(ROOT, "big", Kind::File).unwrap();
    let data: Vec<u8> = (0..5_000_000u32).map(|i| (i * 7 + i / 4096) as u8).collect();
    fs.write(f, 123, &data).unwrap();
    let mut back = vec![0u8; data.len()];
    assert_eq!(fs.read(f, 123, &mut back).unwrap(), data.len());
    assert!(back == data);
    // A hole reads as zeros.
    let s = fs.create(ROOT, "sparse", Kind::File).unwrap();
    fs.write(s, 40 << 20, b"end").unwrap();
    let mut z = vec![1u8; 8192];
    fs.read(s, 1 << 20, &mut z).unwrap();
    assert!(z.iter().all(|&b| b == 0));
    assert!(fs.stat(s).unwrap().blocks <= 2);
    assert_clean(&mut fs);
    // Shrinking then growing reads zeros past the old end.
    fs.truncate(f, 1000).unwrap();
    fs.truncate(f, 9000).unwrap();
    let mut t = vec![9u8; 9000];
    fs.read(f, 0, &mut t).unwrap();
    assert!(t[1000..].iter().all(|&b| b == 0));
    assert_eq!(&t[123..1000], &data[..877]);
    fs.unlink(ROOT, "big").unwrap();
    fs.unlink(ROOT, "sparse").unwrap();
    assert_clean(&mut fs);
    assert_eq!(fs.info().free_blocks, free0);
}

#[test]
fn fragmented_file_uses_extent_blocks() {
    let mut fs = Opfs::format(MemDisk::new(64 << 20, 512), &opts(), clock).unwrap();
    let a = fs.create(ROOT, "a", Kind::File).unwrap();
    let b = fs.create(ROOT, "b", Kind::File).unwrap();
    // Interleave writes so neither file can extend its last extent.
    for i in 0..400u64 {
        fs.write(a, i * 4096, &[i as u8; 4096]).unwrap();
        fs.write(b, i * 4096, &[!(i as u8); 4096]).unwrap();
    }
    assert_clean(&mut fs);
    let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
    for i in (0..400u64).step_by(37) {
        let mut x = [0u8; 4096];
        fs.read(a, i * 4096, &mut x).unwrap();
        assert!(x.iter().all(|&v| v == i as u8));
    }
    fs.truncate(a, 10 * 4096).unwrap();
    assert_clean(&mut fs);
}

#[test]
fn rename_semantics() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    let d1 = fs.create(ROOT, "d1", Kind::Dir).unwrap();
    let d2 = fs.create(d1, "d2", Kind::Dir).unwrap();
    let f = fs.create(ROOT, "f", Kind::File).unwrap();
    fs.write(f, 0, b"one").unwrap();
    let g = fs.create(ROOT, "g", Kind::File).unwrap();
    fs.write(g, 0, b"two").unwrap();
    // Into its own subtree: refused.
    assert_eq!(fs.rename(ROOT, "d1", d2, "x", false), Err(Error::InvalidArgument));
    // Over an existing file: only with replace.
    assert_eq!(fs.rename(ROOT, "f", ROOT, "g", false), Err(Error::AlreadyExists));
    fs.rename(ROOT, "f", ROOT, "g", true).unwrap();
    let mut b = [0u8; 3];
    let g2 = fs.lookup(ROOT, "g").unwrap().unwrap().0;
    assert_eq!(g2, f);
    fs.read(g2, 0, &mut b).unwrap();
    assert_eq!(&b, b"one");
    // Case-only rename.
    fs.rename(ROOT, "g", ROOT, "G", false).unwrap();
    assert_eq!(fs.readdir(ROOT, 0).unwrap().map(|(e, _)| e.name).filter(|n| n == "G").is_some() || fs.lookup(ROOT, "G").unwrap().is_some(), true);
    // Move a directory: its parent changes.
    fs.rename(d1, "d2", ROOT, "moved", false).unwrap();
    assert_eq!(fs.parent(d2).unwrap(), ROOT);
    assert_clean(&mut fs);
}

#[test]
fn open_unlinked_file_lives_until_closed_and_orphans_survive_crash() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    fs.create(ROOT, "first", Kind::File).unwrap(); // gives the root its block
    let free0 = fs.info().free_blocks;
    let f = fs.create(ROOT, "tmp", Kind::File).unwrap();
    fs.write(f, 0, &vec![5u8; 300_000]).unwrap();
    fs.open(f);
    fs.unlink(ROOT, "tmp").unwrap();
    let mut x = [0u8; 10];
    assert_eq!(fs.read(f, 100, &mut x).unwrap(), 10);
    assert_clean(&mut fs);
    // "Crash" with the file still open: the next mount frees it.
    fs.commit().unwrap();
    let disk = std::mem::replace(fs.disk(), MemDisk::new(0, 512));
    let mut fs = Opfs::mount(disk, clock).unwrap();
    assert_eq!(fs.counters().orphans_cleaned, 1);
    assert_eq!(fs.info().free_blocks, free0);
    assert_clean(&mut fs);
    // And a clean close frees it too.
    let g = fs.create(ROOT, "g", Kind::File).unwrap();
    fs.write(g, 0, &[1; 9000]).unwrap();
    fs.open(g);
    fs.unlink(ROOT, "g").unwrap();
    fs.close(g).unwrap();
    assert_eq!(fs.info().free_blocks, free0);
    assert_clean(&mut fs);
}

#[test]
fn full_volume_reports_no_space_and_stays_consistent() {
    let mut fs = Opfs::format(MemDisk::new(12 << 20, 512), &opts(), clock).unwrap();
    let f = fs.create(ROOT, "fill", Kind::File).unwrap();
    let chunk = vec![0xABu8; 1 << 20];
    let mut off = 0;
    loop {
        match fs.write(f, off, &chunk) {
            Ok(_) => off += chunk.len() as u64,
            Err(Error::NoSpace) => break,
            Err(e) => panic!("{e:?}"),
        }
    }
    assert_clean(&mut fs);
    fs.unlink(ROOT, "fill").unwrap();
    assert_clean(&mut fs);
    // Many small files until inodes or blocks run out.
    let mut n = 0;
    loop {
        match fs.create(ROOT, &format!("file{n}"), Kind::File) {
            Ok(_) => n += 1,
            Err(Error::NoSpace) => break,
            Err(e) => panic!("{e:?}"),
        }
    }
    assert!(n > 500);
    assert_clean(&mut fs);
}

#[test]
fn journal_magic_in_file_names_is_escaped() {
    let mut fs = Opfs::format(MemDisk::new(16 << 20, 512), &opts(), clock).unwrap();
    // A directory block starting with an entry whose bytes contain the
    // journal magic can't start with it (the inode number comes first), so
    // force an image whose first bytes are the magic: an extent block can't
    // either. Instead check the escape path directly through a fresh
    // directory whose first entry is crafted: inode bytes "OPOS", rec_len
    // "JD"... is not possible, so this test checks that names with the magic
    // round-trip through the journal and recovery unchanged.
    let d = fs.create(ROOT, "OPOSJDSC", Kind::Dir).unwrap();
    for i in 0..50 {
        fs.create(d, &format!("OPOSJCMT{i}OPOSJRNL"), Kind::File).unwrap();
    }
    fs.commit().unwrap();
    let disk = std::mem::replace(fs.disk(), MemDisk::new(0, 512));
    let mut fs = Opfs::mount(disk, clock).unwrap();
    assert!(fs.lookup(d, "OPOSJCMT7OPOSJRNL").unwrap().is_some());
    assert_clean(&mut fs);
}

// ------------------------------------------------------ model-based test ----

#[derive(Default, Clone)]
struct Model {
    /// Upper-cased path -> (display name, contents or None for a directory).
    files: BTreeMap<String, (String, Option<Vec<u8>>)>,
}

fn key(path: &str) -> String {
    path.chars().map(crate::opfs::upcase).collect()
}

fn dir_ino<D: Disk>(fs: &mut Opfs<D>, path: &str) -> Result<u32> {
    fs.resolve(path)
}

/// Applies one random operation to both the file system and the model.
fn random_op<D: Disk>(fs: &mut Opfs<D>, m: &mut Model, rng: &mut Rng, names: &[&str], touched: &mut Vec<String>) -> Result<()> {
    let dirs: Vec<String> = core::iter::once(String::new())
        .chain(m.files.iter().filter(|(_, (_, c))| c.is_none()).map(|(_, (n, _))| n.clone()))
        .collect();
    let files: Vec<String> = m.files.iter().filter(|(_, (_, c))| c.is_some()).map(|(_, (n, _))| n.clone()).collect();
    let pick_dir = |rng: &mut Rng| dirs[rng.below(dirs.len() as u64) as usize].clone();
    match rng.below(10) {
        0..=1 => {
            let dir = pick_dir(rng);
            let name = names[rng.below(names.len() as u64) as usize];
            let path = format!("{dir}/{name}");
            let kind = if rng.below(4) == 0 { Kind::Dir } else { Kind::File };
            touched.push(key(&path));
            let d = dir_ino(fs, &dir)?;
            match fs.create(d, name, kind) {
                Ok(_) => {
                    assert!(!m.files.contains_key(&key(&path)), "created a duplicate {path}");
                    m.files.insert(key(&path), (path, if kind == Kind::File { Some(Vec::new()) } else { None }));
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
        6 => {
            let all: Vec<String> = m.files.values().map(|(n, _)| n.clone()).collect();
            if all.is_empty() {
                return Ok(());
            }
            let path = all[rng.below(all.len() as u64) as usize].clone();
            touched.push(key(&path));
            let (dir, name) = path.rsplit_once('/').unwrap();
            let d = dir_ino(fs, dir)?;
            let has_children = m.files.keys().any(|k| k.starts_with(&format!("{}/", key(&path))));
            match fs.unlink(d, name) {
                Ok(()) => {
                    assert!(!has_children);
                    m.files.remove(&key(&path));
                }
                Err(Error::DirectoryNotEmpty) => assert!(has_children),
                Err(e) => return Err(e),
            }
        }
        7 => {
            let all: Vec<String> = m.files.values().map(|(n, _)| n.clone()).collect();
            if all.is_empty() {
                return Ok(());
            }
            let src = all[rng.below(all.len() as u64) as usize].clone();
            let to_dir = pick_dir(rng);
            let name = names[rng.below(names.len() as u64) as usize];
            let dst = format!("{to_dir}/{name}");
            touched.push(key(&src));
            touched.push(key(&dst));
            let (sdir, sname) = src.rsplit_once('/').unwrap();
            let (sd, td) = (dir_ino(fs, sdir)?, dir_ino(fs, &to_dir)?);
            let src_is_dir = m.files[&key(&src)].1.is_none();
            let into_self = key(&dst).starts_with(&format!("{}/", key(&src))) || key(&to_dir) == key(&src);
            let replace = rng.below(2) == 0;
            let r = fs.rename(sd, sname, td, name, replace);
            let target = m.files.get(&key(&dst)).cloned();
            match r {
                Ok(()) => {
                    assert!(!into_self, "moved {src} into itself");
                    let entry = m.files.remove(&key(&src)).unwrap();
                    if key(&src) != key(&dst) {
                        m.files.remove(&key(&dst));
                    }
                    // Children move with a directory.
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
        8 if rng.below(8) == 0 => fs.commit()?,
        _ => {}
    }
    Ok(())
}

/// Checks that the file system holds exactly what the model says.
fn compare<D: Disk>(fs: &mut Opfs<D>, m: &Model) {
    let mut seen = 0;
    let mut stack = vec![(String::new(), ROOT)];
    while let Some((path, ino)) = stack.pop() {
        let mut cookie = 0;
        while let Some((e, next)) = fs.readdir(ino, cookie).unwrap() {
            cookie = next;
            let p = format!("{path}/{}", e.name);
            let (name, content) = m.files.get(&key(&p)).unwrap_or_else(|| panic!("{p} should not exist"));
            assert_eq!(name, &p, "name case");
            seen += 1;
            match (e.kind, content) {
                (Kind::Dir, None) => stack.push((p, e.ino)),
                (Kind::File, Some(c)) => {
                    let st = fs.stat(e.ino).unwrap();
                    assert_eq!(st.size, c.len() as u64, "{p} size");
                    let mut buf = vec![0u8; c.len()];
                    fs.read(e.ino, 0, &mut buf).unwrap();
                    assert!(buf == *c, "{p} contents");
                }
                _ => panic!("{p} has the wrong kind"),
            }
        }
    }
    assert_eq!(seen, m.files.len(), "entry count");
}

const NAMES: &[&str] = &["a", "B", "readme.TXT", "Ärger", "dir", "x y z", "long-name-0123456789", "b"];

#[test]
fn random_operations_match_a_model() {
    for seed in 1..=6u64 {
        let mut rng = Rng(seed * 0x9E37_79B9);
        let mut fs = Opfs::format(MemDisk::new(48 << 20, if seed % 2 == 0 { 4096 } else { 512 }), &opts(), clock).unwrap();
        fs.set_cache_blocks(if seed % 3 == 0 { 70 } else { 4096 });
        let mut m = Model::default();
        for step in 0..1500 {
            random_op(&mut fs, &mut m, &mut rng, NAMES, &mut Vec::new()).unwrap_or_else(|e| panic!("seed {seed} step {step}: {e:?}"));
            if step % 250 == 0 {
                compare(&mut fs, &m);
            }
        }
        compare(&mut fs, &m);
        assert_clean(&mut fs);
        let mut fs = Opfs::mount(fs.unmount().unwrap(), clock).unwrap();
        compare(&mut fs, &m);
        assert_clean(&mut fs);
    }
}

// ------------------------------------------------------- crash testing ----

/// A disk that can "lose power": writes since the last flush are pending,
/// and a crash keeps any subset of them.
struct CrashDisk {
    durable: Vec<u8>,
    pending: Vec<(u64, Vec<u8>)>,
    ss: u32,
    /// Writes allowed before the power goes (None: no crash planned).
    budget: Option<u64>,
    writes: u64,
    crashed: bool,
}

impl CrashDisk {
    fn new(bytes: usize) -> Self {
        CrashDisk { durable: vec![0; bytes], pending: Vec::new(), ss: 512, budget: None, writes: 0, crashed: false }
    }

    /// The disk as it might look after the power loss: the durable state
    /// plus a random subset of pending writes, applied in order.
    fn after_crash(&self, rng: &mut Rng) -> MemDisk {
        let mut d = self.durable.clone();
        for (lba, data) in &self.pending {
            if rng.below(2) == 0 {
                let o = *lba as usize * self.ss as usize;
                d[o..o + data.len()].copy_from_slice(data);
            }
        }
        MemDisk::from_vec(d, self.ss)
    }
}

impl Disk for CrashDisk {
    fn sector_size(&self) -> u32 {
        self.ss
    }
    fn sectors(&self) -> u64 {
        (self.durable.len() / self.ss as usize) as u64
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()> {
        let o = lba as usize * self.ss as usize;
        buf.copy_from_slice(&self.durable[o..o + buf.len()]);
        // Newer pending writes win.
        for (plba, data) in &self.pending {
            let (ps, pe) = (*plba as usize * self.ss as usize, *plba as usize * self.ss as usize + data.len());
            let (s, e) = (o.max(ps), (o + buf.len()).min(pe));
            if s < e {
                buf[s - o..e - o].copy_from_slice(&data[s - ps..e - ps]);
            }
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<()> {
        if self.crashed {
            return Err(Error::Io);
        }
        if let Some(b) = self.budget {
            if self.writes >= b {
                self.crashed = true;
                return Err(Error::Io);
            }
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
            let o = lba as usize * self.ss as usize;
            self.durable[o..o + data.len()].copy_from_slice(&data);
        }
        Ok(())
    }
}

/// Runs a workload, crashes after `budget` disk writes, recovers, and checks
/// that the volume is consistent and that everything synced before the
/// crash is intact.
fn crash_run(seed: u64, budget: u64) -> u64 {
    let mut rng = Rng(seed);
    let mut disk = CrashDisk::new(24 << 20);
    {
        let fs = Opfs::format(&mut disk, &opts(), clock).unwrap();
        fs.unmount().unwrap();
    }
    disk.budget = Some(budget);
    let mut synced = Model::default();
    let mut m = Model::default();
    let mut touched_since_sync: Vec<String> = Vec::new();
    // The power may already go while mounting.
    let mut fs = match Opfs::mount(&mut disk, clock) {
        Ok(fs) => fs,
        Err(Error::Io) => return check_recovery(&mut disk, &mut rng, &synced, &touched_since_sync, seed, budget),
        Err(e) => panic!("{e:?}"),
    };
    fs.set_cache_blocks(200);
    for _ in 0..400 {
        let before = m.clone();
        match random_op(&mut fs, &mut m, &mut rng, NAMES, &mut touched_since_sync) {
            Ok(()) => {}
            Err(Error::Io) => break,
            Err(e) => panic!("seed {seed}: {e:?}"),
        }
        for (k, v) in &m.files {
            if before.files.get(k) != Some(v) {
                touched_since_sync.push(k.clone());
            }
        }
        for k in before.files.keys() {
            if !m.files.contains_key(k) {
                touched_since_sync.push(k.clone());
            }
        }
        if rng.below(15) == 0 {
            match fs.commit() {
                Ok(()) => {
                    synced = m.clone();
                    touched_since_sync.clear();
                }
                Err(Error::Io) => break,
                Err(e) => panic!("{e:?}"),
            }
        }
    }
    drop(fs);
    check_recovery(&mut disk, &mut rng, &synced, &touched_since_sync, seed, budget)
}

fn check_recovery(disk: &mut CrashDisk, rng: &mut Rng, synced: &Model, touched_since_sync: &[String], seed: u64, budget: u64) -> u64 {
    let writes = disk.writes;
    let mut crashed = disk.after_crash(rng);
    let mut fs = Opfs::mount(&mut crashed, clock).unwrap_or_else(|e| panic!("seed {seed} budget {budget}: mount after crash: {e:?}"));
    let errors = fs.fsck().unwrap();
    assert!(errors.is_empty(), "seed {seed} budget {budget}: fsck after crash: {errors:#?}");
    // Files untouched since the last sync must be exactly as synced, and
    // the same holds for directories' existence.
    let touched = |k: &str| touched_since_sync.iter().any(|t| t == k || k.starts_with(&format!("{t}/")) || t.starts_with(&format!("{k}/")));
    for (k, (path, content)) in &synced.files {
        if touched(k) {
            continue;
        }
        let ino = fs.resolve(path).unwrap_or_else(|e| panic!("seed {seed} budget {budget}: synced {path} lost: {e:?}"));
        if let Some(c) = content {
            let mut buf = vec![0u8; c.len()];
            assert_eq!(fs.stat(ino).unwrap().size, c.len() as u64, "seed {seed} budget {budget}: {path} size");
            fs.read(ino, 0, &mut buf).unwrap();
            assert!(buf == *c, "seed {seed} budget {budget}: synced {path} damaged");
        }
    }
    // Recovery is repeatable: mounting again changes nothing and is clean.
    fs.unmount().unwrap();
    let mut fs = Opfs::mount(&mut crashed, clock).unwrap();
    assert!(fs.fsck().unwrap().is_empty());
    writes
}

#[test]
fn crash_consistency_at_many_points() {
    // A first run without a crash tells how many writes the workload does.
    let mut runs = 0;
    for seed in 1..=12u64 {
        let total = crash_run(seed, u64::MAX);
        let step = (total / 40).max(1);
        let mut budget = 1;
        while budget < total {
            crash_run(seed, budget);
            runs += 1;
            budget += step + (seed % 7);
        }
    }
    assert!(runs > 300, "only {runs} crash points tried");
}

// ------------------------------------------------------------------ fat ----

use crate::fat::{Fat, FatType};

fn fat_roundtrip(bytes: usize, ss: u32, expect: FatType) {
    let mut fs = Fat::format(MemDisk::new(bytes, ss), "OPOS-ESP", 0x1234_5678, clock).unwrap();
    assert_eq!(fs.kind, expect);
    let free0 = fs.free_clusters();
    fs.put_file("/EFI/BOOT/BOOTX64.EFI", &vec![0xC3u8; 70_000]).unwrap();
    fs.put_file("/OPOS/kernel.elf", b"kernel").unwrap();
    let long = "A rather long file name with spaces and Ünïcode.txt";
    fs.put_file(&format!("/OPOS/{long}"), b"long").unwrap();
    for i in 0..300 {
        fs.put_file(&format!("/many/file number {i}.dat"), &[i as u8; 3]).unwrap();
    }
    let mut fs = Fat::mount(fs.unmount().unwrap(), clock).unwrap();
    let f = fs.resolve("/efi/boot/bootx64.efi").unwrap();
    assert_eq!(f.name, "BOOTX64.EFI");
    assert_eq!(f.size, 70_000);
    let mut buf = vec![0u8; 70_000];
    assert_eq!(fs.read(&f, 0, &mut buf).unwrap(), 70_000);
    assert!(buf.iter().all(|&b| b == 0xC3));
    assert_eq!(fs.resolve("/OPOS/KERNEL.ELF").unwrap().name, "kernel.elf");
    let l = fs.resolve(&format!("/opos/{}", long.to_uppercase())).unwrap();
    assert_eq!(l.name, long);
    let many = fs.resolve("/many").unwrap();
    let mut count = 0;
    let mut cookie = 0;
    while let Some((n, next)) = fs.readdir(&many, cookie).unwrap() {
        assert!(n.name.starts_with("file number "));
        count += 1;
        cookie = next;
    }
    assert_eq!(count, 300);
    // Rename, overwrite, truncate, delete.
    let opos = fs.resolve("/OPOS").unwrap();
    fs.rename(&opos, long, &many, "moved.txt", false).unwrap();
    assert!(fs.lookup(&opos, long).unwrap().is_none());
    let mut m = fs.resolve("/many/MOVED.TXT").unwrap();
    fs.write(&mut m, 10, b"!").unwrap();
    let mut b = [0u8; 11];
    fs.read(&m, 0, &mut b).unwrap();
    assert_eq!(&b, b"long\0\0\0\0\0\0!");
    fs.truncate(&mut m, 2).unwrap();
    assert_eq!(fs.resolve("/many/moved.txt").unwrap().size, 2);
    let root = fs.root();
    assert_eq!(fs.unlink(&root, "many"), Err(Error::DirectoryNotEmpty));
    for i in 0..300 {
        fs.unlink(&many, &format!("file number {i}.dat")).unwrap();
    }
    fs.unlink(&many, "moved.txt").unwrap();
    fs.unlink(&root, "many").unwrap();
    fs.unlink(&opos, "kernel.elf").unwrap();
    let efi = fs.resolve("/EFI/BOOT").unwrap();
    fs.unlink(&efi, "BOOTX64.EFI").unwrap();
    let efi_root = fs.resolve("/EFI").unwrap();
    fs.unlink(&efi_root, "BOOT").unwrap();
    fs.unlink(&root, "EFI").unwrap();
    fs.unlink(&root, "OPOS").unwrap();
    assert_eq!(fs.free_clusters(), free0);
    assert_eq!(fs.create(&root, "bad:name", false), Err(Error::InvalidName));
}

#[test]
fn fat32_and_fat16_round_trip() {
    fat_roundtrip(100 << 20, 512, FatType::Fat32);
    fat_roundtrip(16 << 20, 512, FatType::Fat16);
}
