//! Host tests: DEFLATE written and read back; ZIP archives from OpOS's
//! writer and from Windows's own (`Compress-Archive`), their corner cases,
//! every truncation and many mutations; manifests and catalogues;
//! signatures over altered bytes, by other keys, of the other kind; the
//! installer stopped after every single operation of an install, an
//! update and a removal, then recovered, or failed there once, or refused
//! because the app runs; repositories whose catalogue or packages were
//! tampered with; old catalogues replayed, and the memory that refuses
//! them damaged, cut short or raced for.

use crate::install::{Installer, MoveError, Package, RegValue, System, LAUNCHER, UNINSTALL};
use crate::manifest::{App, Catalogue, Manifest, Version};
use crate::sign::{self, Kind, SignError, TrustedKey};
use crate::store::{self, Fetcher, Repository, Status};
use crate::{deflate, replay, zip};
use opos_crypto::ed25519::Keypair;
use opos_crypto::sha512::sha512;
use std::collections::BTreeMap;
use std::format;
use std::string::{String, ToString};
use std::vec;
use std::vec::Vec;

fn rng(seed: u32) -> impl FnMut() -> u32 {
    let mut s = seed | 1;
    move || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s
    }
}

fn inflate_all(c: &[u8], n: usize) -> Vec<u8> {
    let mut out = vec![0u8; n];
    let (used, got) = opos_inflate::inflate::inflate(c, &mut out).unwrap();
    assert_eq!((used, got), (c.len(), n));
    out
}

#[test]
fn deflate_round_trips() {
    let mut r = rng(7);
    let mut samples: Vec<Vec<u8>> = vec![Vec::new(), b"a".to_vec(), b"abcabcabcabcabcabc".to_vec(), vec![0u8; 100_000], vec![7u8; 259], vec![7u8; 258 * 3 + 2]];
    samples.push((0..50_000).map(|_| r() as u8).collect());
    let text: Vec<u8> = (0..3000).flat_map(|i| format!("line {i}: some text that repeats, more or less {}\n", i % 17).into_bytes()).collect();
    samples.push(text.clone());
    // Matches at every distance up to the window's edge.
    let mut far: Vec<u8> = (0..40_000).map(|_| r() as u8).collect();
    let copy = far[..300].to_vec();
    far.extend_from_slice(&copy);
    far.extend_from_slice(&far[far.len() - 32_768..far.len() - 32_000].to_vec());
    samples.push(far);
    for s in &samples {
        let c = deflate::compress(s);
        assert_eq!(inflate_all(&c, s.len()), *s, "{} bytes", s.len());
    }
    assert!(deflate::compress(&text).len() < text.len() / 4);
}

fn files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("readme.txt", b"Hello from a package.\r\n".repeat(40)),
        ("bin/", Vec::new()),
        ("bin/tool.dat", (0..5000u32).map(|i| (i * i) as u8).collect()),
        ("empty.txt", Vec::new()),
        ("caf\u{e9}/menu.txt", b"accents in names, UTF-8".to_vec()),
    ]
}

fn archive(f: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let refs: Vec<(&str, &[u8])> = f.iter().map(|(n, d)| (*n, d.as_slice())).collect();
    zip::write(&refs)
}

#[test]
fn zip_round_trips() {
    let f = files();
    let a = archive(&f);
    let z = zip::read(&a, &zip::Limits::DEFAULT).unwrap();
    assert_eq!(z.entries.len(), f.len());
    for (i, (n, d)) in f.iter().enumerate() {
        assert_eq!(z.entries[i].name, *n);
        assert_eq!(z.extract(i).unwrap(), *d, "{n}");
    }
    assert_eq!(z.entries[0].method, 8);
    assert_eq!(z.find("README.TXT"), Some(0));
    // The same files give the same bytes.
    assert_eq!(archive(&f), a);
}

/// An archive Windows made (PowerShell's `Compress-Archive`, .NET's
/// ZipArchive): deflated entries, a folder, a data descriptor-free
/// layout.
#[test]
fn windows_archive() {
    let a = include_bytes!("tests/windows.zip");
    let z = zip::read(a, &zip::Limits::DEFAULT).unwrap();
    let mut names: Vec<&str> = z.entries.iter().map(|e| e.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["docs/notes.txt", "hello.txt", "numbers.bin"]);
    let text = z.extract(z.find("hello.txt").unwrap()).unwrap();
    assert_eq!(text, b"Hello from Windows's Compress-Archive.\r\n".repeat(50));
    let nums = z.extract(z.find("numbers.bin").unwrap()).unwrap();
    assert_eq!(nums, (0..4096u32).map(|i| (i % 251) as u8).collect::<Vec<u8>>());
    assert!(z.entries.iter().any(|e| e.method == 8));
}

fn put16(a: &mut [u8], at: usize, v: u16) {
    a[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

fn put32(a: &mut [u8], at: usize, v: u32) {
    a[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// Offsets in a written archive: the end record, the central directory
/// and its first record.
fn layout(a: &[u8]) -> (usize, usize) {
    let e = a.len() - 22;
    (e, u32::from_le_bytes(a[e + 16..e + 20].try_into().unwrap()) as usize)
}

#[test]
fn zip_corner_cases() {
    let one = archive(&[("a.txt", b"aaaa".to_vec())]);
    let l = zip::Limits::DEFAULT;
    let bad = |a: &[u8]| zip::read(a, &l).err().unwrap_or_else(|| panic!("accepted"));
    // A comment that reaches the end is fine; one that does not is not.
    let mut c = one.clone();
    let e = c.len() - 22;
    put16(&mut c, e + 20, 5);
    c.extend_from_slice(b"hello");
    assert!(zip::read(&c, &l).is_ok());
    c.push(b'!');
    assert!(matches!(bad(&c), zip::ZipError::Corrupt(_)));
    // Prepended bytes move the central directory away from the record.
    let mut p = b"MZ stub".to_vec();
    p.extend_from_slice(&one);
    assert!(matches!(bad(&p), zip::ZipError::Corrupt(_) | zip::ZipError::Unsupported(_)));
    // Encrypted, another method, ZIP64 sizes, several disks.
    let (e, cd) = layout(&one);
    for (at, v, want) in [(cd + 8, 1u16, "encryption"), (cd + 10, 12, "a compression method"), (e + 4, 1, "several disks")] {
        let mut m = one.clone();
        put16(&mut m, at, v);
        if at == cd + 8 {
            put16(&mut m, 6, v);
        }
        let err = bad(&m).to_string();
        assert!(err.contains(want), "{err}");
    }
    let mut m = one.clone();
    put32(&mut m, cd + 20, 0xFFFF_FFFF);
    assert!(bad(&m).to_string().contains("ZIP64"));
    // A ZIP64 locator before the end record.
    let mut m = one.clone();
    let (e, _) = layout(&m);
    let mut z64 = m[..e].to_vec();
    z64.extend_from_slice(&0x0706_4B50u32.to_le_bytes());
    z64.extend_from_slice(&[0; 16]);
    z64.extend_from_slice(&m[e..]);
    m = z64;
    assert!(zip::read(&m, &l).is_err());
    // A local header that disagrees, a CRC that does not match.
    let mut m = one.clone();
    m[30] = b'b';
    assert!(matches!(bad(&m), zip::ZipError::Corrupt(_)));
    let mut m = one.clone();
    let (_, cd) = layout(&m);
    put32(&mut m, cd + 16, 1);
    put32(&mut m, 14, 1);
    let z = zip::read(&m, &l).unwrap();
    assert!(matches!(z.extract(0), Err(zip::ZipError::Checksum(_))));
    // A stored entry whose sizes differ.
    let raw = archive(&[("r", vec![1, 2, 3])]);
    let mut m = raw.clone();
    let (_, cd) = layout(&m);
    put32(&mut m, cd + 24, 4);
    assert!(matches!(bad(&m), zip::ZipError::Corrupt(_)));
    // The directory's count is wrong.
    let mut m = one.clone();
    let (e, _) = layout(&m);
    put16(&mut m, e + 8, 2);
    put16(&mut m, e + 10, 2);
    assert!(zip::read(&m, &l).is_err());
    // Limits.
    assert_eq!(zip::read(&archive(&files()), &zip::Limits { entries: 4, ..l }).err(), Some(zip::ZipError::TooLarge));
    assert_eq!(zip::read(&archive(&files()), &zip::Limits { entry_size: 100, ..l }).err(), Some(zip::ZipError::TooLarge));
    assert_eq!(zip::read(&archive(&files()), &zip::Limits { total_size: 5000, ..l }).err(), Some(zip::ZipError::TooLarge));
}

/// Two central directory records naming the same bytes: refused.
#[test]
fn overlapping_entries() {
    let a = archive(&[("a.txt", b"x".repeat(1000)), ("b.txt", b"y".repeat(10))]);
    let (e, cd) = layout(&a);
    // Point the second record at the first entry's local header (its
    // name must then agree: rename it to a.txt's twin).
    let mut m = a.clone();
    let second = cd + 46 + 5;
    put32(&mut m, second + 42, 0);
    m[second + 46] = b'a';
    let err = zip::read(&m, &zip::Limits::DEFAULT).err().unwrap();
    assert!(matches!(err, zip::ZipError::Duplicate(_) | zip::ZipError::Corrupt(_)), "{err:?}");
    let _ = e;
}

#[test]
fn bad_names() {
    for (name, ok) in [
        ("a.txt", true),
        ("dir/", true),
        ("dir/sub/x.exe", true),
        ("/abs.txt", false),
        ("C:/x", false),
        ("a\\b", false),
        ("../up.txt", false),
        ("a/../../up", false),
        ("a/./b", false),
        ("a//b", false),
        ("con", false),
        ("dir/NUL.txt", false),
        ("lpt1.log", false),
        ("COM\u{b9}", false),
        ("com\u{b2}.txt", false),
        ("dir/lpt\u{b3}", false),
        ("LPT\u{b9}.x", false),
        ("com\u{b4}", true),
        ("trailing.", false),
        ("trailing ", false),
        ("x:y", false),
        ("q?.txt", false),
        ("tab\there", false),
        ("", false),
    ] {
        assert_eq!(zip::check_name(name).is_ok(), ok, "{name:?}");
        if !name.is_empty() && !name.contains('\\') {
            let a = archive(&[(name, if name.ends_with('/') { Vec::new() } else { b"1".to_vec() })]);
            assert_eq!(zip::read(&a, &zip::Limits::DEFAULT).is_ok(), ok, "{name:?} in an archive");
        }
    }
    let long = "x/".repeat(81) + "y";
    assert!(zip::check_name(&long).is_err());
    // Duplicates, case ignored; a file that is also a folder.
    assert!(matches!(zip::read(&archive(&[("A.txt", vec![1]), ("a.TXT", vec![2])]), &zip::Limits::DEFAULT), Err(zip::ZipError::Duplicate(_))));
    assert!(matches!(zip::read(&archive(&[("a", vec![1]), ("A/b", vec![2])]), &zip::Limits::DEFAULT), Err(zip::ZipError::BadName(..))));
}

/// Every truncation and many mutations: an error or an archive whose
/// entries all extract or fail cleanly; never a panic.
#[test]
fn mutated_archives() {
    let a = archive(&files());
    for cut in 0..a.len() {
        assert!(zip::read(&a[..cut], &zip::Limits::DEFAULT).is_err(), "cut at {cut}");
    }
    let mut r = rng(99);
    for _ in 0..30_000 {
        let mut m = a.clone();
        for _ in 0..1 + r() % 3 {
            let at = r() as usize % m.len();
            match r() % 3 {
                0 => m[at] ^= 1 << (r() % 8),
                1 => m[at] = [0, 0xFF, 0x50, 0x4B, 8][r() as usize % 5],
                _ => m[at] = r() as u8,
            }
        }
        if let Ok(z) = zip::read(&m, &zip::Limits::DEFAULT) {
            for i in 0..z.entries.len() {
                if let Ok(d) = z.extract(i) {
                    assert_eq!(d.len() as u64, z.entries[i].size);
                }
            }
        }
    }
}

const MANIFEST_V1: &str = "name=Hello\nversion=1.0\ndisplay=Hello App\npublisher=OpOS tests\ncommand=bin/hello.exe\ndescription=Says hello.\n";

#[test]
fn manifests_and_versions() {
    let m = Manifest::parse(MANIFEST_V1.as_bytes()).unwrap();
    assert_eq!((m.name.as_str(), m.display.as_str(), m.command.as_str()), ("Hello", "Hello App", "bin/hello.exe"));
    assert_eq!(Manifest::parse(m.write().as_bytes()).unwrap(), m);
    assert!(Version::parse("1.2").unwrap() == Version::parse("1.2.0").unwrap());
    assert!(Version::parse("1.10").unwrap() > Version::parse("1.9.9").unwrap());
    for bad in ["", "1.", ".1", "1..2", "1.2.3.4.5", "a", "1.-2", "1234567890"] {
        assert!(Version::parse(bad).is_err(), "{bad:?}");
    }
    for (change, why) in [
        ("name=Hello", "name=../x"),
        ("name=Hello", "name=.opos-old"),
        ("name=Hello", "name=con"),
        ("command=bin/hello.exe", "command=../hello.exe"),
        ("command=bin/hello.exe", "command=hello.txt"),
        ("version=1.0", "version=one"),
        ("display=Hello App", "display=Hel/lo"),
        ("publisher=OpOS tests", "publisher=OpOS tests\npublisher=again"),
        ("publisher=OpOS tests", "publisher=OpOS tests\nunknown=1"),
        ("publisher=OpOS tests", "publisher=a\u{1}b"),
    ] {
        let text = MANIFEST_V1.replace(change, why);
        assert!(Manifest::parse(text.as_bytes()).is_err(), "{why:?}");
    }
}

fn app(name: &str, version: &str, data: &[u8]) -> App {
    App {
        name: name.into(),
        version: Version::parse(version).unwrap(),
        display: format!("{name} App"),
        publisher: "OpOS tests".into(),
        description: format!("The {name} test app."),
        file: format!("{name}-{version}.zip"),
        size: data.len() as u64,
        sha512: sha512(data),
    }
}

#[test]
fn catalogues() {
    let c = Catalogue { repository: "Test apps".into(), serial: 7, apps: vec![app("Hello", "1.0", b"x"), app("Other", "2.1.3", b"yy")] };
    let text = c.write();
    assert_eq!(Catalogue::parse(text.as_bytes()).unwrap(), c);
    assert_eq!(store::search(&c, "hello").len(), 1);
    assert_eq!(store::search(&c, "TEST app").len(), 2);
    assert_eq!(store::search(&c, "nothing").len(), 0);
    for (from, to) in [
        ("opos-catalogue 1", "opos-catalogue 2"),
        ("[Other]", "[Hello]"),
        ("file=Other-2.1.3.zip", "file=../x.zip"),
        ("file=Other-2.1.3.zip", "file=x.exe"),
        ("size=2", "size=0"),
        ("size=2", "size=-2"),
        ("size=2", "size=999999999999999"),
        ("version=2.1.3", "version=2.x"),
        // The serial and the repository's name: required, once, before the
        // apps, and written one way only.
        ("serial=7\n", ""),
        ("serial=7", "serial="),
        ("serial=7", "serial=07"),
        ("serial=7", "serial=+7"),
        ("serial=7", "serial=-7"),
        ("serial=7", "serial=0x7"),
        ("serial=7", "serial=7 8"),
        ("serial=7", "serial=18446744073709551616"),
        ("serial=7", "serial=7\nserial=8"),
        ("repository=Test apps\n", ""),
        ("repository=Test apps", "repository=Test\\apps"),
        ("repository=Test apps", "repository= "),
        ("serial=7", "serial=7\nexpires=1"),
        ("size=2", "size=2\nserial=9"),
    ] {
        let t = text.replace(from, to);
        assert_ne!(t, text, "{from:?} is not in the catalogue");
        assert!(Catalogue::parse(t.as_bytes()).is_err(), "{to:?}");
    }
    let t = text.replacen("sha512=", "sha512=0", 1);
    assert!(Catalogue::parse(t.as_bytes()).is_err());
}

/// The test key in the repository is the one `sign::TEST_PUBLIC_KEY`
/// names, and the release key file holds no key yet.
#[test]
fn the_test_key() {
    let seed = sign::key_in_file(include_str!("../keys/TEST-KEY-NOT-SECRET.seed")).unwrap();
    let public = sign::key_in_file(sign::TEST_PUBLIC_KEY).unwrap();
    assert_eq!(Keypair::from_seed(&seed).public(), public, "test.pub is not the test seed's public key");
    assert!(sign::release_key().is_none(), "keys/release.pub holds a key: remove this check once the release key is made");
}

fn test_seed() -> [u8; 32] {
    sign::key_in_file(include_str!("../keys/TEST-KEY-NOT-SECRET.seed")).unwrap()
}

fn other_seed() -> [u8; 32] {
    sha512(b"another key")[..32].try_into().unwrap()
}

fn trusted() -> Vec<TrustedKey> {
    vec![TrustedKey { name: "test".into(), public: Keypair::from_seed(&test_seed()).public() }]
}

#[test]
fn signatures() {
    let data = archive(&files());
    let t = trusted();
    let sig = sign::sign(&test_seed(), Kind::Package, &data);
    assert_eq!(sign::verify(sig.as_bytes(), Kind::Package, &data, &t).unwrap().name, "test");
    // Any bit of the data changed.
    for i in (0..data.len() * 8).step_by(37) {
        let mut d = data.clone();
        d[i / 8] ^= 1 << (i % 8);
        assert_eq!(sign::verify(sig.as_bytes(), Kind::Package, &d, &t), Err(SignError::Mismatch), "bit {i}");
    }
    // Cut short, or a byte more.
    assert_eq!(sign::verify(sig.as_bytes(), Kind::Package, &data[..data.len() - 1], &t), Err(SignError::Mismatch));
    let mut longer = data.clone();
    longer.push(0);
    assert_eq!(sign::verify(sig.as_bytes(), Kind::Package, &longer, &t), Err(SignError::Mismatch));
    // A package's signature is no catalogue's.
    assert_eq!(sign::verify(sig.as_bytes(), Kind::Catalogue, &data, &t), Err(SignError::Mismatch));
    // Another key, even with a valid signature.
    let other = sign::sign(&other_seed(), Kind::Package, &data);
    assert!(matches!(sign::verify(other.as_bytes(), Kind::Package, &data, &t), Err(SignError::Untrusted(_))));
    // The trusted key's name on another key's signature.
    let swapped = other.replace(&other.lines().nth(1).unwrap()[4..], &sig.lines().nth(1).unwrap()[4..]);
    assert_eq!(sign::verify(swapped.as_bytes(), Kind::Package, &data, &t), Err(SignError::Mismatch));
    for broken in ["", "opos-signature 2\n", &sig.replace("signature ", "signature 0"), &sig.replace("key ", "key x"), &(sig.clone() + "extra\n")] {
        assert_eq!(sign::verify(broken.as_bytes(), Kind::Package, &data, &t), Err(SignError::Malformed), "{broken:?}");
    }
}

/// Files and a registry in memory; each change counts as one operation,
/// and the system can be told to fail every operation after the n-th (a
/// power cut: the operations before it stay done).
#[derive(Clone, Default)]
struct Mem {
    /// Lower-cased path: None for a folder, the bytes for a file.
    files: BTreeMap<String, Option<Vec<u8>>>,
    /// Lower-cased key: its name as made, its values (names lower-cased).
    reg: BTreeMap<String, (String, BTreeMap<String, (String, RegValue)>)>,
    /// Operations left before the cut (None: no cut).
    left: Option<usize>,
    ops: usize,
    /// Whether the installer's lock is held (by another process when a
    /// test sets it).
    locked: bool,
    /// Whether the lock of the accepted catalogues' memory is held.
    seen_locked: bool,
    /// Data another process puts in the memory just before this one gets
    /// its lock.
    raced: Option<(String, RegValue)>,
    /// Whether registry values exist but cannot be read.
    unreadable: bool,
    /// The one operation (counted from 0) that fails, those after it
    /// working again.
    fails: Option<usize>,
    /// The folder of a running program: it cannot be moved.
    running: Option<String>,
}

fn key(p: &str) -> String {
    p.to_lowercase()
}

fn parent(p: &str) -> &str {
    p.rfind('\\').map_or("", |i| &p[..i])
}

impl Mem {
    fn new() -> Mem {
        let mut m = Mem::default();
        m.files.insert("c:".into(), None);
        m
    }

    fn op(&mut self) -> Result<(), String> {
        self.ops += 1;
        if self.fails == Some(self.ops - 1) {
            return Err("the disk failed".into());
        }
        match &mut self.left {
            Some(0) => Err("power cut".into()),
            Some(n) => {
                *n -= 1;
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Paths under `root` (names as stored, lower-cased).
    fn tree(&self, root: &str) -> Vec<(String, Option<Vec<u8>>)> {
        let r = key(root) + "\\";
        self.files.iter().filter(|(k, _)| k.starts_with(&r)).map(|(k, v)| (k[r.len()..].to_string(), v.clone())).collect()
    }
}

impl System for Mem {
    fn exists(&mut self, path: &str) -> Option<bool> {
        self.files.get(&key(path)).map(Option::is_none)
    }
    fn list(&mut self, dir: &str) -> Result<Vec<(String, bool)>, String> {
        if self.files.get(&key(dir)) != Some(&None) {
            return Err("no such folder".into());
        }
        let d = key(dir) + "\\";
        Ok(self.files.iter().filter(|(k, _)| k.starts_with(&d) && !k[d.len()..].contains('\\')).map(|(k, v)| (k[d.len()..].to_string(), v.is_none())).collect())
    }
    fn read(&mut self, path: &str, max: u64) -> Result<Vec<u8>, String> {
        match self.files.get(&key(path)) {
            Some(Some(d)) if d.len() as u64 <= max => Ok(d.clone()),
            Some(Some(_)) => Err("too large".into()),
            _ => Err("not found".into()),
        }
    }
    fn make_dir(&mut self, path: &str) -> Result<(), String> {
        if self.files.get(&key(path)) == Some(&None) {
            return Ok(());
        }
        self.op()?;
        if self.files.get(&key(parent(path))) != Some(&None) || self.files.contains_key(&key(path)) {
            return Err(format!("cannot make {path}"));
        }
        self.files.insert(key(path), None);
        Ok(())
    }
    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), String> {
        self.op()?;
        if self.files.get(&key(parent(path))) != Some(&None) {
            return Err(format!("no folder for {path}"));
        }
        self.files.insert(key(path), Some(data.to_vec()));
        Ok(())
    }
    fn rename(&mut self, from: &str, to: &str) -> Result<(), MoveError> {
        self.op().map_err(MoveError::Other)?;
        let (f, t) = (key(from), key(to));
        if self.running.as_ref().is_some_and(|r| key(r) == f) {
            return Err(MoveError::InUse);
        }
        if !self.files.contains_key(&f) || self.files.contains_key(&t) || self.files.get(&key(parent(to))) != Some(&None) {
            return Err(MoveError::Other(format!("cannot rename {from} to {to}")));
        }
        let moved: Vec<String> = self.files.keys().filter(|k| **k == f || k.starts_with(&(f.clone() + "\\"))).cloned().collect();
        for k in moved {
            let v = self.files.remove(&k).unwrap();
            self.files.insert(format!("{t}{}", &k[f.len()..]), v);
        }
        Ok(())
    }
    fn remove_tree(&mut self, path: &str) -> Result<(), String> {
        // Deepest first, one operation each.
        let p = key(path);
        let mut all: Vec<String> = self.files.keys().filter(|k| **k == p || k.starts_with(&(p.clone() + "\\"))).cloned().collect();
        all.sort_by_key(|k| std::cmp::Reverse(k.len()));
        for k in all {
            self.op()?;
            self.files.remove(&k);
        }
        Ok(())
    }
    fn reg_write(&mut self, k: &str, values: &[(&str, RegValue)]) -> Result<(), String> {
        assert!(k != replay::SEEN || self.seen_locked, "the memory written without its lock");
        for (n, v) in values {
            self.op()?;
            self.reg.entry(key(k)).or_insert_with(|| (k.to_string(), BTreeMap::new())).1.insert(key(n), (n.to_string(), v.clone()));
        }
        Ok(())
    }
    fn reg_query(&mut self, k: &str, name: &str) -> Result<Option<RegValue>, String> {
        assert!(k != replay::SEEN || self.seen_locked, "the memory read without its lock");
        if self.unreadable {
            return Err("cannot read".into());
        }
        Ok(self.reg.get(&key(k)).and_then(|m| m.1.get(&key(name))).map(|v| v.1.clone()))
    }
    fn reg_subkeys(&mut self, k: &str) -> Vec<String> {
        let p = key(k) + "\\";
        let mut v: Vec<String> = self.reg.iter().filter(|(x, _)| x.starts_with(&p)).map(|(_, (orig, _))| orig[p.len()..].split('\\').next().unwrap().to_string()).collect();
        v.dedup();
        v
    }
    fn reg_values(&mut self, k: &str) -> Vec<(String, RegValue)> {
        self.reg.get(&key(k)).map(|m| m.1.values().cloned().collect()).unwrap_or_default()
    }
    fn reg_delete(&mut self, k: &str) -> Result<(), String> {
        let p = key(k);
        let all: Vec<String> = self.reg.keys().filter(|x| **x == p || x.starts_with(&(p.clone() + "\\"))).cloned().collect();
        for x in all {
            self.op()?;
            self.reg.remove(&x);
        }
        Ok(())
    }
    fn today(&mut self) -> (u16, u8, u8) {
        (2026, 12, 15)
    }
    fn lock(&mut self) -> Result<(), String> {
        if self.locked {
            return Err("another installation is running".into());
        }
        self.locked = true;
        Ok(())
    }
    fn unlock(&mut self) {
        assert!(self.locked, "unlocked twice");
        self.locked = false;
    }
    fn lock_seen(&mut self) -> Result<(), String> {
        assert!(!self.seen_locked, "locked twice");
        self.seen_locked = true;
        if let Some((name, v)) = self.raced.take() {
            self.reg_write(replay::SEEN, &[(&name, v)])?;
        }
        Ok(())
    }
    fn unlock_seen(&mut self) {
        assert!(self.seen_locked, "unlocked twice");
        self.seen_locked = false;
    }
}

fn package(version: &str, extra: &[(&str, &[u8])]) -> Vec<u8> {
    let manifest = MANIFEST_V1.replace("version=1.0", &format!("version={version}"));
    let exe = format!("hello.exe version {version}").into_bytes();
    let mut f: Vec<(&str, &[u8])> = vec![("bin/", b""), ("bin/hello.exe", &exe), ("readme.txt", b"read me")];
    f.extend_from_slice(extra);
    f.push(("opos-package.txt", manifest.as_bytes()));
    zip::write(&f)
}

/// What an installed version must look like: its folder holding exactly
/// the package's files, its registry entries.
fn check_installed(m: &mut Mem, version: Option<&str>) {
    let root = "C:\\Program Files";
    let left: Vec<String> = m.tree(root).into_iter().map(|(k, _)| k).filter(|k| k.starts_with(".opos")).collect();
    assert!(left.is_empty(), "left behind: {left:?}");
    let un = format!("{UNINSTALL}\\Hello");
    let launcher = format!("{LAUNCHER}\\Hello App");
    match version {
        None => {
            assert!(m.tree(root).is_empty(), "files left: {:?}", m.tree(root));
            assert!(m.reg_read(&un, "DisplayVersion").is_none());
            assert!(m.reg_read(&launcher, "Command").is_none());
        }
        Some(v) => {
            let p = Package::unpack(&package(v, &[])).unwrap();
            let mut want: Vec<(String, Option<Vec<u8>>)> = vec![("hello".into(), None)];
            for (path, data) in &p.files {
                let k = format!("hello\\{}", path.trim_end_matches('\\')).to_lowercase();
                want.push((k, if path.ends_with('\\') { None } else { Some(data.clone()) }));
            }
            want.sort();
            assert_eq!(m.tree(root), want, "the folder of version {v}");
            assert_eq!(m.reg_read(&un, "DisplayVersion"), Some(RegValue::Sz(v.into())));
            assert_eq!(m.reg_read(&un, "DisplayName"), Some(RegValue::Sz("Hello App".into())));
            assert_eq!(m.reg_read(&un, "InstallLocation"), Some(RegValue::Sz("C:\\Program Files\\Hello".into())));
            assert_eq!(m.reg_read(&launcher, "Command"), Some(RegValue::Sz("\"C:\\Program Files\\Hello\\bin\\hello.exe\"".into())));
        }
    }
}

#[test]
fn install_update_remove() {
    let mut m = Mem::new();
    let p1 = Package::unpack(&package("1.0", &[])).unwrap();
    let p2 = Package::unpack(&package("1.1", &[("new.txt", b"new in 1.1")])).unwrap();
    let mut seen = Vec::new();
    Installer::new(&mut m).install(&p1, "http://repo/", &mut |a, b| seen.push((a, b))).unwrap();
    assert_eq!(seen.last().map(|s| s.0), Some(p1.size()));
    check_installed(&mut m, Some("1.0"));
    let i = Installer::new(&mut m).installed();
    assert_eq!(i.len(), 1);
    assert_eq!((i[0].name.as_str(), i[0].version.to_string(), i[0].repository.as_str()), ("Hello", "1.0".into(), "http://repo/"));
    Installer::new(&mut m).install(&p2, "http://repo/", &mut |_, _| {}).unwrap();
    assert_eq!(m.reg_read(&format!("{UNINSTALL}\\Hello"), "DisplayVersion"), Some(RegValue::Sz("1.1".into())));
    assert_eq!(m.read("C:\\Program Files\\Hello\\new.txt", 100).unwrap(), b"new in 1.1");
    Installer::new(&mut m).remove("Hello").unwrap();
    check_installed(&mut m, None);
    assert!(Installer::new(&mut m).remove("Hello").is_err());
    assert!(Installer::new(&mut m).installed().is_empty());
}

/// Stops each operation after every single step, then recovers (as the
/// next start would): the result is always the state before or the state
/// after, never something between.
#[test]
fn interrupted_at_every_step() {
    let p1 = Package::unpack(&package("1.0", &[])).unwrap();
    let p11 = Package::unpack(&package("1.1", &[])).unwrap();
    type Op = fn(&mut Mem, &Package, &Package) -> Result<(), String>;
    let ops: [(&str, Option<&str>, Option<&str>, Op); 3] = [
        ("install", None, Some("1.0"), |m, a, _| Installer::new(m).install(a, "", &mut |_, _| {})),
        ("update", Some("1.0"), Some("1.1"), |m, _, b| Installer::new(m).install(b, "", &mut |_, _| {})),
        ("remove", Some("1.1"), None, |m, _, _| Installer::new(m).remove("Hello")),
    ];
    let mut start = Mem::new();
    for (what, before, after, op) in ops {
        // How many operations it takes whole.
        let mut whole = start.clone();
        whole.ops = 0;
        op(&mut whole, &p1, &p11).unwrap();
        let total = whole.ops;
        assert!(total > 5, "{what}: {total} operations");
        for cut in 0..total {
            let mut m = start.clone();
            m.left = Some(cut);
            assert!(op(&mut m, &p1, &p11).is_err(), "{what} cut after {cut} of {total} succeeded");
            m.left = None;
            Installer::new(&mut m).recover().unwrap();
            let v = m.reg_read(&format!("{UNINSTALL}\\Hello"), "DisplayVersion").map(|v| match v {
                RegValue::Sz(s) => s,
                RegValue::Dword(_) => panic!(),
            });
            assert!(v.as_deref() == before || v.as_deref() == after, "{what} cut after {cut}: version {v:?}");
            check_installed(&mut m, v.as_deref());
            // And the operation can be done again from there.
            op(&mut m, &p1, &p11).unwrap_or_else(|e| {
                // Removing what the cut already removed fails, as it
                // should.
                assert!(what == "remove" && v.is_none(), "{what} after cut {cut}: {e}");
            });
            check_installed(&mut m, after);
        }
        start = whole;
        start.left = None;
    }
}

/// A repository in memory.
struct Repo(BTreeMap<String, Vec<u8>>);

impl Fetcher for Repo {
    fn fetch(&mut self, name: &str, max: u64, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<Vec<u8>, String> {
        let d = self.0.get(name).ok_or("404")?;
        if d.len() as u64 > max {
            return Err("too large".into());
        }
        progress(d.len() as u64, Some(d.len() as u64));
        Ok(d.clone())
    }
}

/// A repository signed with `seed` holding Hello 1.1.
fn repo(seed: &[u8; 32]) -> Repo {
    repo_of(seed, "Test apps", 7, "1.1")
}

/// Repository `name` signed with `seed`, its catalogue numbered `serial`,
/// holding Hello `version`.
fn repo_of(seed: &[u8; 32], name: &str, serial: u64, version: &str) -> Repo {
    let pkg = package(version, &[]);
    let a = app("Hello", version, &pkg);
    let cat = Catalogue { repository: name.into(), serial, apps: vec![a.clone()] }.write();
    let mut r = BTreeMap::new();
    r.insert("catalog.sig".to_string(), sign::sign(seed, Kind::Catalogue, cat.as_bytes()).into_bytes());
    r.insert("catalog.txt".to_string(), cat.into_bytes());
    r.insert(format!("{}.sig", a.file), sign::sign(seed, Kind::Package, &pkg).into_bytes());
    r.insert(a.file, pkg);
    Repo(r)
}

#[test]
fn repositories() {
    let t = trusted();
    let mut good = repo(&test_seed());
    let signed = store::load_catalogue(&mut good, &t).unwrap();
    assert_eq!(signed.key, "test");
    let c = signed.unaccepted();
    let p = store::download(&mut good, &c.apps[0], &t, &mut |_, _| {}).unwrap();
    assert_eq!(p.manifest.version.to_string(), "1.1");
    assert_eq!(store::status(&c.apps[0], &[]), Status::NotInstalled);
    let mut m = Mem::new();
    Installer::new(&mut m).install(&Package::unpack(&package("1.0", &[])).unwrap(), "", &mut |_, _| {}).unwrap();
    let inst = Installer::new(&mut m).installed();
    assert_eq!(store::status(&c.apps[0], &inst), Status::UpdateAvailable);

    // A catalogue signed by another key.
    let mut other = repo(&other_seed());
    let e = store::load_catalogue(&mut other, &t).unwrap_err();
    assert!(e.contains("not trust"), "{e}");
    // A catalogue changed after it was signed.
    let mut changed = repo(&test_seed());
    let cat = changed.0.get_mut("catalog.txt").unwrap();
    let n = cat.len();
    cat[n - 3] ^= 1;
    let e = store::load_catalogue(&mut changed, &t).unwrap_err();
    assert!(e.contains("changed after it was signed"), "{e}");
    // A package changed after the catalogue was signed: one byte, or
    // replaced with another validly signed package.
    let file = c.apps[0].file.clone();
    let mut tampered = repo(&test_seed());
    let pkg = tampered.0.get_mut(&file).unwrap();
    let n = pkg.len();
    pkg[n / 2] ^= 0x40;
    let e = store::download(&mut tampered, &c.apps[0], &t, &mut |_, _| {}).unwrap_err();
    assert!(e.contains("not the one the signed catalogue lists"), "{e}");
    let mut swapped = repo(&test_seed());
    let older = package("1.0", &[]);
    swapped.0.insert(format!("{file}.sig"), sign::sign(&test_seed(), Kind::Package, &older).into_bytes());
    swapped.0.insert(file.clone(), older);
    assert!(store::download(&mut swapped, &c.apps[0], &t, &mut |_, _| {}).is_err());
    // The catalogue's hash right, the package's own signature another
    // key's.
    let mut resigned = repo(&test_seed());
    let pkg = resigned.0[&file].clone();
    resigned.0.insert(format!("{file}.sig"), sign::sign(&other_seed(), Kind::Package, &pkg).into_bytes());
    let e = store::download(&mut resigned, &c.apps[0], &t, &mut |_, _| {}).unwrap_err();
    assert!(e.contains("not trust"), "{e}");
    // A larger file than the catalogue says is never read past its size.
    let mut longer = repo(&test_seed());
    longer.0.get_mut(&file).unwrap().push(0);
    assert!(store::download(&mut longer, &c.apps[0], &t, &mut |_, _| {}).is_err());
    // A file signed alone.
    let pkg = good.0[&file].clone();
    let sig = good.0[&format!("{file}.sig")].clone();
    assert!(store::open_file(&pkg, &sig, &t).is_ok());
    assert!(store::open_file(&pkg[1..], &sig, &t).is_err());
}

#[test]
fn repository_names() {
    assert_eq!(Repository::parse("file:E:\\repo\\").unwrap(), Repository::Folder("E:\\repo".into()));
    assert_eq!(Repository::parse("file:///E:/repo/").unwrap(), Repository::Folder("E:\\repo".into()));
    assert_eq!(Repository::parse("FILE:E:").unwrap(), Repository::Folder("E:\\".into()));
    assert_eq!(Repository::parse("http://10.0.2.2:8080/r").unwrap().location("catalog.txt"), "http://10.0.2.2:8080/r/catalog.txt");
    assert!(Repository::parse("file:repo").is_err());
    assert!(Repository::parse("https://x/").is_err());
}

#[test]
fn trusted_keys_from_the_registry() {
    let mut m = Mem::new();
    m.reg_write(sign::TRUSTED_KEYS, &[("tests", RegValue::Sz(sign::TEST_PUBLIC_KEY.lines().last().unwrap().into())), ("broken", RegValue::Sz("xyz".into())), ("dword", RegValue::Dword(1))]).unwrap();
    let k = crate::trusted_keys(&mut m);
    assert_eq!(k.len(), 1);
    assert_eq!(k[0].name, "tests");
    assert_eq!(k[0].public, Keypair::from_seed(&test_seed()).public());
}

/// A signature whose hex holds a character of more than one byte: refused,
/// never a panic.
#[test]
fn signature_hex_not_ascii() {
    let data = b"x";
    let sig = sign::sign(&test_seed(), Kind::Package, data);
    let good = sig.lines().nth(2).unwrap().strip_prefix("signature ").unwrap().to_string();
    // 128 bytes, the two-byte character straddling a pair of digits.
    let mut hex = String::from("a\u{e9}");
    hex.push_str(&good[3..]);
    assert_eq!(hex.len(), 128);
    let bad = sig.replace(&good, &hex);
    assert_eq!(sign::verify(bad.as_bytes(), Kind::Package, data, &trusted()), Err(SignError::Malformed));
}

/// A folder under Program Files that the store did not install for this
/// package is never replaced.
#[test]
fn foreign_folders_are_kept() {
    let p = Package::unpack(&package("1.0", &[])).unwrap();
    // A folder of the same name with no manifest, and one whose manifest
    // names another package.
    let other = MANIFEST_V1.replace("name=Hello", "name=Other");
    for manifest in [None, Some(other.as_bytes())] {
        let mut m = Mem::new();
        m.make_dir("C:\\Program Files").unwrap();
        m.make_dir("C:\\Program Files\\Hello").unwrap();
        m.write("C:\\Program Files\\Hello\\user-data.db", b"precious").unwrap();
        if let Some(t) = manifest {
            m.write("C:\\Program Files\\Hello\\opos-package.txt", t).unwrap();
        }
        let before = m.tree("C:\\Program Files");
        let e = Installer::new(&mut m).install(&p, "", &mut |_, _| {}).unwrap_err();
        assert!(e.contains("not installed by the store"), "{e}");
        assert_eq!(m.tree("C:\\Program Files"), before);
        assert!(m.reg_read(&format!("{UNINSTALL}\\Hello"), "DisplayVersion").is_none());
    }
}

/// A launcher entry that is not this package's (a built-in one, or
/// another package's) is neither taken over nor removed.
#[test]
fn launcher_names_of_others() {
    let p = Package::unpack(&package("1.0", &[])).unwrap();
    let launcher = format!("{LAUNCHER}\\Hello App");
    for owner in [None, Some("Other")] {
        let mut m = Mem::new();
        let mut values = vec![("Command", RegValue::Sz("builtin.exe".into()))];
        if let Some(o) = owner {
            values.push(("Package", RegValue::Sz(o.into())));
        }
        m.reg_write(&launcher, &values).unwrap();
        let e = Installer::new(&mut m).install(&p, "", &mut |_, _| {}).unwrap_err();
        assert!(e.contains("already has a program called Hello App"), "{e}");
        assert_eq!(m.reg_read(&launcher, "Command"), Some(RegValue::Sz("builtin.exe".into())));
        assert!(m.tree("C:\\Program Files").iter().all(|(k, _)| !k.starts_with("hello")));
    }
    // An update that renames its launcher entry to a taken name is
    // refused too, and the taken entry kept.
    let mut m = Mem::new();
    Installer::new(&mut m).install(&p, "", &mut |_, _| {}).unwrap();
    m.reg_write(&format!("{LAUNCHER}\\Renamed"), &[("Command", RegValue::Sz("builtin.exe".into()))]).unwrap();
    let mut p2 = Package::unpack(&package("1.1", &[])).unwrap();
    p2.manifest.display = "Renamed".into();
    assert!(Installer::new(&mut m).install(&p2, "", &mut |_, _| {}).is_err());
    assert_eq!(m.reg_read(&format!("{LAUNCHER}\\Renamed"), "Command"), Some(RegValue::Sz("builtin.exe".into())));
    check_installed(&mut m, Some("1.0"));
}

/// An older version is not installed over a newer one unless asked to.
#[test]
fn downgrades() {
    let mut m = Mem::new();
    let p10 = Package::unpack(&package("1.0", &[])).unwrap();
    let p11 = Package::unpack(&package("1.1", &[])).unwrap();
    Installer::new(&mut m).install(&p11, "", &mut |_, _| {}).unwrap();
    let e = Installer::new(&mut m).install(&p10, "", &mut |_, _| {}).unwrap_err();
    assert!(e.contains("newer"), "{e}");
    check_installed(&mut m, Some("1.1"));
    // The same version again is a repair, and allowed.
    Installer::new(&mut m).install(&p11, "", &mut |_, _| {}).unwrap();
    let mut i = Installer::new(&mut m);
    i.allow_downgrade = true;
    i.install(&p10, "", &mut |_, _| {}).unwrap();
    check_installed(&mut m, Some("1.0"));
}

/// While another process holds the installer's lock nothing changes.
#[test]
fn another_installer_running() {
    let mut m = Mem::new();
    let p = Package::unpack(&package("1.0", &[])).unwrap();
    Installer::new(&mut m).install(&p, "", &mut |_, _| {}).unwrap();
    m.make_dir("C:\\Program Files\\.opos-staging").unwrap();
    m.locked = true;
    let before = (m.files.clone(), m.reg.clone());
    let p11 = Package::unpack(&package("1.1", &[])).unwrap();
    assert!(Installer::new(&mut m).install(&p11, "", &mut |_, _| {}).unwrap_err().contains("another"));
    assert!(Installer::new(&mut m).remove("Hello").is_err());
    assert!(Installer::new(&mut m).recover().is_err());
    assert!((m.files.clone(), m.reg.clone()) == before, "something changed");
    // Every operation gives the lock back.
    m.locked = false;
    Installer::new(&mut m).install(&p11, "", &mut |_, _| {}).unwrap();
    assert!(!m.locked);
    Installer::new(&mut m).remove("Hello").unwrap();
    assert!(!m.locked);
    m.left = Some(3);
    assert!(Installer::new(&mut m).install(&p11, "", &mut |_, _| {}).is_err());
    assert!(!m.locked);
}

/// Registry keys that are not package names are not apps.
#[test]
fn bad_names_in_the_registry() {
    let mut m = Mem::new();
    m.make_dir("C:\\Program Files").unwrap();
    m.make_dir("C:\\Program Files\\..").unwrap();
    for (k, v) in [("OpOSPackage", ".."), ("DisplayVersion", "1.0")] {
        m.reg_write(&format!("{UNINSTALL}\\.."), &[(k, RegValue::Sz(v.into()))]).unwrap();
    }
    assert!(Installer::new(&mut m).installed().is_empty());
    let e = Installer::new(&mut m).remove("..").unwrap_err();
    assert!(e.contains("not a valid package name"), "{e}");
    assert!(Installer::new(&mut m).remove("..\\Windows").is_err());
    assert_eq!(m.exists("C:\\Program Files\\.."), Some(true));
}

#[test]
fn repository_names_not_ascii() {
    assert!(Repository::parse("fil\u{20ac}x").is_err());
    assert!(Repository::parse("\u{e9}\u{e9}\u{e9}").is_err());
}

/// Loads repository `name`'s catalogue `serial` (Hello `version` in it)
/// from `at`, as the store does.
fn load(m: &mut Mem, at: &str, name: &str, serial: u64, version: &str) -> Result<Catalogue, String> {
    let mut r = repo_of(&test_seed(), name, serial, version);
    let c = store::load_catalogue(&mut r, &trusted())?.accept(&Repository::parse(at).unwrap(), m);
    assert!(!m.seen_locked, "the memory's lock was kept");
    c
}

/// The memory's values, sorted.
fn memory(m: &mut Mem) -> Vec<(String, RegValue)> {
    m.reg_values(replay::SEEN)
}

const AT: &str = "http://apps.test/repo/";

/// An older catalogue, validly signed, served again once a newer one has
/// been accepted would hide the newer one's update: it is refused.
#[test]
fn a_replayed_catalogue_is_refused() {
    let mut m = Mem::new();
    Installer::new(&mut m).install(&Package::unpack(&package("1.0", &[])).unwrap(), AT, &mut |_, _| {}).unwrap();
    let inst = Installer::new(&mut m).installed();
    let c = load(&mut m, AT, "Test apps", 7, "1.1").unwrap();
    assert_eq!(store::status(&c.apps[0], &inst), Status::UpdateAvailable);
    let before = memory(&mut m);
    let e = load(&mut m, AT, "Test apps", 6, "1.0").unwrap_err();
    assert!(e.contains("older (serial 6)") && e.contains("(serial 7)"), "{e}");
    // The same one again is accepted, another with its serial is not.
    load(&mut m, AT, "Test apps", 7, "1.1").unwrap();
    let e = load(&mut m, AT, "Test apps", 7, "1.0").unwrap_err();
    assert!(e.contains("not the catalogue"), "{e}");
    assert!(memory(&mut m) == before, "a refused catalogue changed the memory");
    // The publisher goes back on purpose: the old content, a new serial.
    load(&mut m, AT, "Test apps", 8, "1.0").unwrap();
    assert!(load(&mut m, AT, "Test apps", 7, "1.1").is_err());
    load(&mut m, AT, "Test apps", u64::MAX, "1.1").unwrap();
    assert!(load(&mut m, AT, "Test apps", 0, "1.1").is_err());
}

/// Repositories at different places do not meet, though one key signs
/// them; one's catalogue served at another's place is refused, whatever
/// its serial. Spellings of one place are one memory.
#[test]
fn repositories_do_not_block_each_other() {
    let mut m = Mem::new();
    load(&mut m, "http://apps.test/main/", "Main", 100, "1.0").unwrap();
    load(&mut m, "http://apps.test/beta/", "Beta", 2, "1.1").unwrap();
    load(&mut m, "http://apps.test/Main/", "Capital", 1, "1.1").unwrap();
    load(&mut m, "http://apps.test/main/", "Main", 100, "1.0").unwrap();
    for serial in [1, 100, 1000] {
        let e = load(&mut m, "http://apps.test/main/", "Beta", serial, "1.1").unwrap_err();
        assert!(e.contains("belongs to the repository \"Beta\""), "{e}");
    }
    load(&mut m, "http://apps.test/main/", "Main", 101, "1.1").unwrap();
    assert!(load(&mut m, "HTTP://Apps.Test:80/main", "Main", 100, "1.0").is_err());
    // Two sticks that take the same drive letter in turn.
    load(&mut m, "file:E:\\repo", "Stick one", 9, "1.1").unwrap();
    load(&mut m, "file:E:\\repo", "Stick two", 3, "1.1").unwrap();
    assert!(load(&mut m, "file:///e:/Repo/", "Stick one", 8, "1.0").is_err());
    load(&mut m, "file:E:\\repo", "Stick one", 9, "1.1").unwrap();
}

/// Only a catalogue whose signature verified, by a trusted key, reaches
/// the memory.
#[test]
fn unsigned_catalogues_are_not_remembered() {
    let mut m = Mem::new();
    load(&mut m, AT, "Test apps", 7, "1.1").unwrap();
    let before = memory(&mut m);
    // Numbered higher by another key, or by changing the signed text.
    assert!(store::load_catalogue(&mut repo_of(&other_seed(), "Test apps", 99, "1.0"), &trusted()).is_err());
    let mut changed = repo(&test_seed());
    let text = String::from_utf8(changed.0["catalog.txt"].clone()).unwrap().replace("serial=7", "serial=99");
    changed.0.insert("catalog.txt".into(), text.into_bytes());
    assert!(store::load_catalogue(&mut changed, &trusted()).is_err());
    assert!(memory(&mut m) == before);
    load(&mut m, AT, "Test apps", 8, "1.1").unwrap();
}

/// A memory that does not read back refuses the repository's catalogues
/// (as "nothing remembered" it would let a replay through), says which
/// value it is, and leaves other repositories alone; once deleted, the
/// next catalogue is remembered afresh.
#[test]
fn a_damaged_memory_refuses() {
    let mut m = Mem::new();
    load(&mut m, AT, "Test apps", 7, "1.1").unwrap();
    let (name, good) = memory(&mut m).remove(0);
    let RegValue::Sz(text) = good.clone() else { panic!("{good:?}") };
    assert_eq!(name, replay::value_name(&Repository::parse(AT).unwrap(), "Test apps"));
    let mut bad: Vec<RegValue> = ["", "7", "serial=7", "serial=7 sha512=00 repository=Test apps", "serial= sha512= repository="].iter().map(|s| RegValue::Sz(s.to_string())).collect();
    bad.push(RegValue::Dword(7));
    // Cut short anywhere before the name's first letter, or changed.
    bad.extend((0..text.len() - "Test apps".len()).map(|n| RegValue::Sz(text[..n].into())));
    for (from, to) in [("serial=7", "serial=x"), ("serial=7", "serial=07"), ("serial=7", "serial=99999999999999999999"), ("sha512=", "sha512=g"), ("sha512=", "sha256="), ("=Test", "=\\Test")] {
        bad.push(RegValue::Sz(text.replacen(from, to, 1)));
    }
    for v in bad {
        m.seen_locked = true;
        m.reg_write(replay::SEEN, &[(&name, v.clone())]).unwrap();
        m.seen_locked = false;
        for serial in [6, 7, 8] {
            let e = load(&mut m, AT, "Test apps", serial, "1.1").unwrap_err();
            assert!(e.contains("damaged") && e.contains(&name), "{v:?}: {e}");
        }
        assert_eq!(memory(&mut m)[0].1, v, "a damaged memory was replaced");
        load(&mut m, "http://other.test/", "Other", 1, "1.1").unwrap();
        m.reg_delete(replay::SEEN).unwrap();
        load(&mut m, AT, "Test apps", 7, "1.1").unwrap();
        assert_eq!(memory(&mut m), [(name.clone(), good.clone())]);
    }
    m.unreadable = true;
    assert!(load(&mut m, AT, "Test apps", 8, "1.1").unwrap_err().contains("damaged"));
}

/// The power cut as the memory is written: the catalogue is not used, the
/// memory is the old one, and loading again works.
#[test]
fn a_cut_memory_keeps_the_old_serial() {
    let mut m = Mem::new();
    load(&mut m, AT, "Test apps", 7, "1.1").unwrap();
    let before = memory(&mut m);
    m.left = Some(0);
    assert!(load(&mut m, AT, "Test apps", 8, "1.1").unwrap_err().contains("cannot remember"));
    // One accepted already needs no writing.
    load(&mut m, AT, "Test apps", 7, "1.1").unwrap();
    m.left = None;
    assert!(memory(&mut m) == before);
    assert!(load(&mut m, AT, "Test apps", 6, "1.0").is_err());
    load(&mut m, AT, "Test apps", 8, "1.1").unwrap();
}

/// Two programs load at once, and the other accepts a newer catalogue
/// after this one fetched its own: this one's is refused, and the serial
/// does not go down.
#[test]
fn two_programs_loading_at_once() {
    let (mut m, mut other) = (Mem::new(), Mem::new());
    load(&mut m, AT, "Test apps", 5, "1.0").unwrap();
    load(&mut other, AT, "Test apps", 7, "1.1").unwrap();
    let newer = memory(&mut other).remove(0);
    m.raced = Some(newer.clone());
    let e = load(&mut m, AT, "Test apps", 6, "1.0").unwrap_err();
    assert!(e.contains("(serial 7)"), "{e}");
    assert_eq!(memory(&mut m), [newer]);
}

/// An update or a removal while the app runs is refused, says so, and
/// leaves the app whole and nothing beside it; both work once it ended.
#[test]
fn a_running_app_is_left_alone() {
    let mut m = Mem::new();
    let p10 = Package::unpack(&package("1.0", &[])).unwrap();
    let p11 = Package::unpack(&package("1.1", &[])).unwrap();
    Installer::new(&mut m).install(&p10, "", &mut |_, _| {}).unwrap();
    m.running = Some("C:\\Program Files\\Hello".into());
    let e = Installer::new(&mut m).install(&p11, "", &mut |_, _| {}).unwrap_err();
    assert!(e.contains("Hello App is running"), "{e}");
    check_installed(&mut m, Some("1.0"));
    let e = Installer::new(&mut m).remove("Hello").unwrap_err();
    assert!(e.contains("Hello App is running"), "{e}");
    check_installed(&mut m, Some("1.0"));
    m.running = None;
    Installer::new(&mut m).install(&p11, "", &mut |_, _| {}).unwrap();
    check_installed(&mut m, Some("1.1"));
    Installer::new(&mut m).remove("Hello").unwrap();
    check_installed(&mut m, None);
}

/// Any single step of an operation failing (and the disk working again
/// after it) leaves the state before or the state after at once, with no
/// recovery in between.
#[test]
fn a_failed_step_leaves_nothing_half_done() {
    let p10 = Package::unpack(&package("1.0", &[])).unwrap();
    let p11 = Package::unpack(&package("1.1", &[])).unwrap();
    type Op = fn(&mut Mem, &Package) -> Result<(), String>;
    let install: Op = |m, p| Installer::new(m).install(p, "", &mut |_, _| {});
    let remove: Op = |m, _| Installer::new(m).remove("Hello");
    let mut start = Mem::new();
    for (what, p, op, before, after) in [("install", &p10, install, None, Some("1.0")), ("update", &p11, install, Some("1.0"), Some("1.1")), ("remove", &p11, remove, Some("1.1"), None)] {
        let mut whole = start.clone();
        whole.ops = 0;
        op(&mut whole, p).unwrap();
        for n in 0..whole.ops {
            let mut m = start.clone();
            (m.ops, m.fails) = (0, Some(n));
            assert!(op(&mut m, p).is_err(), "{what} with step {n} failing succeeded");
            let v = m.reg_read(&format!("{UNINSTALL}\\Hello"), "DisplayVersion").map(|v| if let RegValue::Sz(s) = v { s } else { panic!("{v:?}") });
            assert!(v.as_deref() == before || v.as_deref() == after, "{what}, step {n}: version {v:?}");
            check_installed(&mut m, v.as_deref());
        }
        start = whole;
    }
}
