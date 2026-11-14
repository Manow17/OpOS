//! Host tests: trees written and read back, random edit sequences checked
//! against a plain model, and damaged files.

use crate::name::{compare, same, utf16};
use crate::write::{BIG_SEGMENT, BLOCK, LEAF_MAX, checksum};
use crate::*;

/// A small deterministic random generator (xorshift64*).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Checks that two hives hold the same saved tree (names, classes, values
/// in order, subkeys in order, maxima, times, descriptors).
fn assert_same(a: &Hive, b: &Hive) {
    let mut todo = vec![(a.root(), b.root())];
    while let Some((x, y)) = todo.pop() {
        let (kx, ky) = (a.key(x).unwrap(), b.key(y).unwrap());
        assert_eq!(kx.name(), ky.name());
        assert_eq!(kx.class(), ky.class());
        assert_eq!(kx.values(), ky.values(), "values of {}", String::from_utf16_lossy(kx.name()));
        assert_eq!(kx.last_write, ky.last_write);
        assert_eq!(kx.maxima(), ky.maxima());
        assert_eq!(a.security(x), b.security(y));
        assert_eq!(kx.subkeys.len(), ky.subkeys.len());
        todo.extend(kx.subkeys.iter().copied().zip(ky.subkeys.iter().copied()));
    }
}

fn round_trip(h: &Hive) -> Hive {
    let file = h.write(0x01D9_0000_0000_0000).unwrap();
    let back = Hive::read(&file).unwrap();
    assert_same(h, &back);
    // Writing what was read gives the same file again.
    assert_eq!(back.write(0x01D9_0000_0000_0000).unwrap(), file);
    back
}

fn u(s: &str) -> Vec<u16> {
    utf16(s)
}

#[test]
fn names_compare_without_case() {
    assert_eq!(compare(&u("abc"), &u("ABD")), core::cmp::Ordering::Less);
    assert_eq!(compare(&u("ab"), &u("ABC")), core::cmp::Ordering::Less);
    assert!(same(&u("Software"), &u("SOFTWARE")));
    assert!(same(&u("straße"), &u("STRAßE")));
    assert!(same(&u("äöü"), &u("ÄÖÜ")));
    // '_' (0x5F) sorts after the upper-case letters, as Windows sorts it.
    assert_eq!(compare(&u("a_"), &u("aZ")), core::cmp::Ordering::Greater);
    assert_eq!(name::hash(&u("ab")), u32::from(b'A') * 37 + u32::from(b'B'));
}

#[test]
fn empty_hive_round_trip() {
    let h = Hive::new(&u("ROOT"), 5);
    let file = h.write(7).unwrap();
    assert_eq!(file.len(), 2 * BLOCK);
    assert_eq!(&file[0..4], b"regf");
    assert_eq!(checksum(&file), u32::from_le_bytes(file[0x1FC..0x200].try_into().unwrap()));
    round_trip(&h);
}

#[test]
fn tree_with_every_kind_of_cell_round_trips() {
    let mut h = Hive::new(&u("CMI-CreateHive{OpOS}"), 1);
    h.file_name = u("\\??\\C:\\OpOS\\Config\\SOFTWARE");
    let root = h.root();
    let a = h.create(root, &u("Alpha"), &u(""), false, 2).unwrap();
    let wide = h.create(root, &u("Ωmega ключ"), &u("A class name"), false, 3).unwrap();
    // Data of every size class: resident (0-4 bytes), one cell, big data.
    for (i, len) in [0usize, 1, 3, 4, 5, 100, BIG_SEGMENT - 1, BIG_SEGMENT, BIG_SEGMENT + 1, 3 * BIG_SEGMENT, 100_000].into_iter().enumerate() {
        let data: Vec<u8> = (0..len).map(|j| (j * 7 + i) as u8).collect();
        h.set_value(a, &u(&format!("v{len}")), i as u32, &data, 10).unwrap();
    }
    h.set_value(a, &[], 1, b"d\0e\0f\0\0\0", 11).unwrap(); // the default value
    h.set_value(wide, &u("名前"), 4, &[1, 2, 3, 4], 12).unwrap();
    h.set_value(wide, &u(&"x".repeat(MAX_VALUE_NAME)), 3, b"long name", 13).unwrap();
    // Enough subkeys for an index root of several lists.
    let many = h.create(a, &u("Many"), &[], false, 4).unwrap();
    for i in 0..(2 * LEAF_MAX + 17) {
        h.create(many, &u(&format!("Sub{i:05}")), &[], false, 5).unwrap();
    }
    // The deepest nesting allowed.
    let mut k = h.create(root, &u("Deep"), &[], false, 6).unwrap();
    for i in 1..MAX_DEPTH {
        k = h.create(k, &u(&format!("L{i}")), &[], false, 6).unwrap();
    }
    assert_eq!(h.create(k, &u("TooDeep"), &[], false, 6), Err(Error::TooDeep));
    let back = round_trip(&h);
    assert_eq!(back.file_name, h.file_name);
    let a2 = back.find(back.root(), &u("ALPHA")).unwrap();
    assert_eq!(back.key(a2).unwrap().value(&u("V100000")).unwrap().data.len(), 100_000);
    assert_eq!(back.key(back.find(back.root(), &u("ωMEGA КЛЮЧ")).unwrap()).unwrap().class(), &u("A class name")[..]);
}

#[test]
fn volatile_keys_are_not_written() {
    let mut h = Hive::new(&u("R"), 0);
    let root = h.root();
    let v = h.create(root, &u("Vol"), &[], true, 0).unwrap();
    assert_eq!(h.create(v, &u("Saved"), &[], false, 0), Err(Error::ChildMustBeVolatile));
    h.create(v, &u("AlsoVol"), &[], true, 0).unwrap();
    let s = h.create(root, &u("Saved"), &[], false, 0).unwrap();
    // Enumeration: saved subkeys first, then volatile ones.
    let r = h.key(root).unwrap();
    assert_eq!(r.subkey_count(), 2);
    assert_eq!(r.subkey_at(0), Some(s));
    assert_eq!(r.subkey_at(1), Some(v));
    let back = Hive::read(&h.write(0).unwrap()).unwrap();
    assert_eq!(back.key(back.root()).unwrap().subkey_count(), 1);
    assert!(back.find(back.root(), &u("vol")).is_none());
}

#[test]
fn deleted_keys_stay_deleted_for_old_ids() {
    let mut h = Hive::new(&u("R"), 0);
    let root = h.root();
    let a = h.create(root, &u("A"), &[], false, 0).unwrap();
    let b = h.create(a, &u("B"), &[], false, 0).unwrap();
    assert_eq!(h.delete(a, 1), Err(Error::HasSubkeys));
    assert_eq!(h.delete(root, 1), Err(Error::CannotDelete));
    h.delete(b, 1).unwrap();
    assert!(h.key(b).is_none());
    assert_eq!(h.delete(b, 1), Err(Error::NotFound));
    let b2 = h.create(a, &u("b"), &[], false, 2).unwrap();
    assert_ne!(b, b2);
    assert!(h.key(b).is_none());
    assert_eq!(h.find(a, &u("B")), Some(b2));
}

#[test]
fn maxima_grow_and_reset_when_empty() {
    let mut h = Hive::new(&u("R"), 0);
    let root = h.root();
    let k = h.create(root, &u("K"), &[], false, 0).unwrap();
    h.create(k, &u("abcdef"), &u("cls"), false, 0).unwrap();
    let s = h.create(k, &u("ab"), &[], false, 0).unwrap();
    h.set_value(k, &u("long-name"), 1, &[0; 40], 0).unwrap();
    h.set_value(k, &u("x"), 1, &[0; 2], 0).unwrap();
    h.set_value(k, &u("long-name"), 1, &[0; 1], 0).unwrap();
    let m = h.key(k).unwrap().maxima();
    assert_eq!(m, Maxima { name: 12, class: 6, value_name: 18, value_data: 40 });
    h.delete(s, 0).unwrap();
    h.delete_value(k, &u("LONG-NAME"), 0).unwrap();
    assert_eq!(h.key(k).unwrap().maxima(), m);
    h.delete(h.find(k, &u("abcdef")).unwrap(), 0).unwrap();
    h.delete_value(k, &u("x"), 0).unwrap();
    assert_eq!(h.key(k).unwrap().maxima(), Maxima::default());
}

#[test]
fn names_are_checked() {
    let mut h = Hive::new(&u("R"), 0);
    let root = h.root();
    assert_eq!(h.create(root, &[], &[], false, 0), Err(Error::InvalidName));
    assert_eq!(h.create(root, &u("a\\b"), &[], false, 0), Err(Error::InvalidName));
    assert_eq!(h.create(root, &u(&"n".repeat(257)), &[], false, 0), Err(Error::InvalidName));
    h.create(root, &u(&"n".repeat(256)), &[], false, 0).unwrap();
    assert_eq!(h.create(root, &u(&"N".repeat(256)), &[], false, 0), Err(Error::Exists));
    assert_eq!(h.set_value(root, &u(&"v".repeat(MAX_VALUE_NAME + 1)), 1, &[], 0), Err(Error::InvalidName));
}

// ------------------------------------------------------------ the model ----

/// The plain model: a key is its name, class, values in order and subkeys
/// in a vector kept sorted by upper-cased name.
#[derive(Clone, Debug)]
struct MKey {
    name: Vec<u16>,
    class: Vec<u16>,
    volatile: bool,
    values: Vec<Value>,
    subkeys: Vec<MKey>,
}

impl MKey {
    fn new(name: Vec<u16>, class: Vec<u16>, volatile: bool) -> MKey {
        MKey { name, class, volatile, values: Vec::new(), subkeys: Vec::new() }
    }
    fn at(&mut self, path: &[usize]) -> &mut MKey {
        match path.split_first() {
            None => self,
            Some((&i, rest)) => self.subkeys[i].at(rest),
        }
    }
    /// Without the volatile keys (what a file keeps).
    fn saved(&self) -> MKey {
        let mut k = self.clone();
        k.subkeys = self.subkeys.iter().filter(|s| !s.volatile).map(MKey::saved).collect();
        k
    }
    fn paths(&self, prefix: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        out.push(prefix.clone());
        for (i, s) in self.subkeys.iter().enumerate() {
            prefix.push(i);
            s.paths(prefix, out);
            prefix.pop();
        }
    }
}

/// The model's order: by upper-cased name, saved keys before volatile.
fn sort_model(v: &mut [MKey]) {
    v.sort_by(|a, b| a.volatile.cmp(&b.volatile).then_with(|| compare(&a.name, &b.name)));
}

/// Checks the hive against the model, key by key in enumeration order.
fn check(h: &Hive, id: KeyId, m: &MKey) {
    let k = h.key(id).unwrap();
    assert_eq!(k.name(), &m.name[..]);
    assert_eq!(k.class(), &m.class[..]);
    assert_eq!(k.is_volatile(), m.volatile);
    assert_eq!(k.values(), &m.values[..]);
    assert_eq!(k.subkey_count(), m.subkeys.len());
    for (i, s) in m.subkeys.iter().enumerate() {
        let c = k.subkey_at(i).unwrap();
        assert_eq!(h.find(id, &s.name.iter().map(|&c| name::upcase(c)).collect::<Vec<_>>()), Some(c));
        check(h, c, s);
    }
}

/// The hive key at a model path (the same positions in enumeration order).
fn id_at(h: &Hive, path: &[usize]) -> KeyId {
    path.iter().fold(h.root(), |k, &i| h.key(k).unwrap().subkey_at(i).unwrap())
}

const NAMES: &[&str] = &["a", "A", "b", "Bb", "BB", "c", "Ä", "ä", "Zeta", "ω", "Ω", "k1", "K1", "k10", "x_y"];

fn random_name(r: &mut Rng) -> Vec<u16> {
    u(NAMES[r.below(NAMES.len())])
}

fn random_data(r: &mut Rng) -> Vec<u8> {
    let len = match r.below(10) {
        0 => 0,
        1..=4 => r.below(5),
        5..=7 => r.below(200),
        8 => BIG_SEGMENT - 2 + r.below(5),
        _ => r.below(3 * BIG_SEGMENT),
    };
    (0..len).map(|_| r.next() as u8).collect()
}

#[test]
fn random_edits_match_the_model() {
    for seed in 1..=12u64 {
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut h = Hive::new(&u("ROOT"), 0);
        let mut m = MKey::new(u("ROOT"), Vec::new(), false);
        let mut time = 1;
        for step in 0..1500 {
            time += 1;
            let mut paths = Vec::new();
            m.paths(&mut Vec::new(), &mut paths);
            let path = paths[r.below(paths.len())].clone();
            let id = id_at(&h, &path);
            match r.below(10) {
                0..=2 => {
                    let name = random_name(&mut r);
                    let class = if r.below(4) == 0 { u("cls") } else { Vec::new() };
                    let mk = m.at(&path);
                    let volatile = mk.volatile || r.below(5) == 0;
                    let want = if mk.subkeys.iter().any(|s| same(&s.name, &name)) {
                        Err(Error::Exists)
                    } else if path.len() + 1 > MAX_DEPTH {
                        Err(Error::TooDeep)
                    } else {
                        Ok(())
                    };
                    let got = h.create(id, &name, &class, volatile, time);
                    assert_eq!(got.map(|_| ()), want, "seed {seed} step {step}");
                    if want.is_ok() {
                        mk.subkeys.push(MKey::new(name, class, volatile));
                        sort_model(&mut mk.subkeys);
                    }
                }
                3 => {
                    let mk = m.at(&path);
                    let want = if path.is_empty() {
                        Err(Error::CannotDelete)
                    } else if !mk.subkeys.is_empty() {
                        Err(Error::HasSubkeys)
                    } else {
                        Ok(())
                    };
                    assert_eq!(h.delete(id, time), want, "seed {seed} step {step}");
                    if want.is_ok() {
                        let (last, parent) = path.split_last().unwrap();
                        m.at(parent).subkeys.remove(*last);
                    }
                }
                4..=7 => {
                    let name = if r.below(6) == 0 { Vec::new() } else { random_name(&mut r) };
                    let (kind, data) = (r.below(12) as u32, random_data(&mut r));
                    h.set_value(id, &name, kind, &data, time).unwrap();
                    let mk = m.at(&path);
                    match mk.values.iter_mut().find(|v| same(&v.name, &name)) {
                        Some(v) => {
                            v.kind = kind;
                            v.data = data;
                        }
                        None => mk.values.push(Value { name, kind, data }),
                    }
                }
                8 => {
                    let name = random_name(&mut r);
                    let mk = m.at(&path);
                    let at = mk.values.iter().position(|v| same(&v.name, &name));
                    assert_eq!(h.delete_value(id, &name, time).is_ok(), at.is_some());
                    if let Some(i) = at {
                        mk.values.remove(i);
                    }
                }
                _ => {
                    // Save and load: volatile keys go, the rest stays.
                    let back = Hive::read(&h.write(time).unwrap()).unwrap();
                    m = m.saved();
                    h = back;
                }
            }
            if step % 50 == 0 {
                check(&h, h.root(), &m);
            }
        }
        check(&h, h.root(), &m);
        let back = round_trip(&h);
        check(&back, back.root(), &m.saved());
        // The memory figure is the same whether built or read.
        let rebuilt = Hive::read(&back.write(0).unwrap()).unwrap();
        assert_eq!(rebuilt.bytes(), back.bytes());
    }
}

// ------------------------------------------------------- damaged files ----

fn sample_file() -> Vec<u8> {
    let mut h = Hive::new(&u("ROOT"), 1);
    let root = h.root();
    let a = h.create(root, &u("A"), &u("class"), false, 2).unwrap();
    for i in 0..30 {
        let k = h.create(a, &u(&format!("k{i}")), &[], false, 3).unwrap();
        h.set_value(k, &u("v"), 1, &vec![i as u8; i * 13], 4).unwrap();
    }
    h.set_value(a, &u("big"), 3, &vec![7; 2 * BIG_SEGMENT + 5], 5).unwrap();
    let many = h.create(root, &u("many"), &[], false, 6).unwrap();
    for i in 0..(LEAF_MAX + 3) {
        h.create(many, &u(&format!("{i}")), &[], false, 7).unwrap();
    }
    h.write(9).unwrap()
}

fn fix_checksum(f: &mut [u8]) {
    let s = checksum(f);
    f[0x1FC..0x200].copy_from_slice(&s.to_le_bytes());
}

#[test]
fn damaged_files_give_errors_not_panics() {
    let good = sample_file();
    assert!(Hive::read(&good).is_ok());
    let mut r = Rng(0xDEAD_BEEF);
    let mut errors = 0;
    for i in 0..4000 {
        let mut f = good.clone();
        match i % 4 {
            0 => {
                // A few random bytes in the bins.
                for _ in 0..1 + r.below(4) {
                    let at = BLOCK + r.below(f.len() - BLOCK);
                    f[at] = r.next() as u8;
                }
            }
            1 => {
                // An offset or count field set to something else.
                let at = (BLOCK + r.below(f.len() - BLOCK - 4)) & !3;
                let v = match r.below(4) {
                    0 => 0,
                    1 => u32::MAX,
                    2 => r.next() as u32,
                    _ => (r.below(f.len() - BLOCK) & !7) as u32,
                };
                f[at..at + 4].copy_from_slice(&v.to_le_bytes());
            }
            2 => {
                // The base block's fields.
                let at = 4 * r.below(127);
                f[at..at + 4].copy_from_slice(&(r.next() as u32).to_le_bytes());
            }
            _ => {
                f.truncate(r.below(good.len()));
            }
        }
        if f.len() >= BLOCK {
            fix_checksum(&mut f);
        }
        match Hive::read(&f) {
            Ok(h) => {
                // Whatever was read can be written and read again.
                let again = h.write(0).unwrap();
                assert!(Hive::read(&again).is_ok());
            }
            Err(_) => errors += 1,
        }
    }
    assert!(errors > 1000, "only {errors} damaged files were refused");
}

/// Patches the subkey list of the root's first subkey to point at the
/// root: a loop.
#[test]
fn a_loop_in_the_tree_is_refused() {
    let mut h = Hive::new(&u("ROOT"), 1);
    let root = h.root();
    let a = h.create(root, &u("A"), &[], false, 2).unwrap();
    h.create(a, &u("B"), &[], false, 2).unwrap();
    let mut f = h.write(0).unwrap();
    let root_off = u32::from_le_bytes(f[0x24..0x28].try_into().unwrap());
    // Find the lh list holding "B" (its hash) and point it at the root.
    let hash = name::hash(&u("B")).to_le_bytes();
    let at = (BLOCK..f.len() - 8).find(|&i| &f[i..i + 2] == b"lh" && f[i + 8..i + 12] == hash).unwrap();
    f[at + 4..at + 8].copy_from_slice(&root_off.to_le_bytes());
    assert_eq!(Hive::read(&f).err(), Some(Error::Corrupt("a cell is used twice")));
}

#[test]
fn shared_data_cells_are_refused() {
    let mut h = Hive::new(&u("ROOT"), 1);
    let root = h.root();
    h.set_value(root, &u("a"), 3, &[1; 100], 0).unwrap();
    h.set_value(root, &u("b"), 3, &[2; 100], 0).unwrap();
    let mut f = h.write(0).unwrap();
    // Point value b's data at value a's data.
    let vks: Vec<usize> = (BLOCK..f.len() - 0x14).filter(|&i| &f[i..i + 2] == b"vk" && f[i + 4..i + 8] == 100u32.to_le_bytes()).collect();
    assert_eq!(vks.len(), 2);
    let a_data: [u8; 4] = f[vks[0] + 8..vks[0] + 12].try_into().unwrap();
    f[vks[1] + 8..vks[1] + 12].copy_from_slice(&a_data);
    assert_eq!(Hive::read(&f).err(), Some(Error::Corrupt("a cell is used twice")));
}

#[test]
fn incomplete_writes_are_refused() {
    let mut f = sample_file();
    f[4..8].copy_from_slice(&5u32.to_le_bytes());
    fix_checksum(&mut f);
    assert!(matches!(Hive::read(&f), Err(Error::Corrupt(_))));
    let mut f = sample_file();
    f[0x100] ^= 1; // checksum now wrong
    assert_eq!(Hive::read(&f).err(), Some(Error::Corrupt("the base block checksum is wrong")));
}

// ------------------------------------------- memory for damaged files ----

/// The largest single allocation made on this thread while tracking is on
/// (the tests run on several threads).
mod track {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static ON: Cell<bool> = const { Cell::new(false) };
        static LARGEST: Cell<usize> = const { Cell::new(0) };
    }

    fn note(n: usize) {
        let _ = ON.try_with(|on| {
            if on.get() {
                let _ = LARGEST.try_with(|l| l.set(l.get().max(n)));
            }
        });
    }

    pub struct Track;

    // SAFETY: passes every call on to the system allocator.
    unsafe impl GlobalAlloc for Track {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            note(l.size());
            // SAFETY: forwarded.
            unsafe { System.alloc(l) }
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            // SAFETY: forwarded.
            unsafe { System.dealloc(p, l) }
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
            note(n);
            // SAFETY: forwarded.
            unsafe { System.realloc(p, l, n) }
        }
    }

    /// Runs `f`; returns its result and the largest allocation it made.
    pub fn largest<R>(f: impl FnOnce() -> R) -> (R, usize) {
        LARGEST.with(|l| l.set(0));
        ON.with(|on| on.set(true));
        let r = f();
        ON.with(|on| on.set(false));
        (r, LARGEST.with(|l| l.get()))
    }
}

#[global_allocator]
static TRACK: track::Track = track::Track;

/// The file offset of the first allocated cell with signature `sig`.
fn find_cell(f: &[u8], sig: &[u8; 2]) -> usize {
    let mut at = BLOCK;
    while at < f.len() {
        let bin_end = at + u32::from_le_bytes(f[at + 8..at + 12].try_into().unwrap()) as usize;
        let mut c = at + 32;
        while c < bin_end {
            let size = i32::from_le_bytes(f[c..c + 4].try_into().unwrap());
            if size < 0 && &f[c + 4..c + 6] == sig {
                return c;
            }
            c += size.unsigned_abs() as usize;
        }
        at = bin_end;
    }
    panic!("no {:?} cell", core::str::from_utf8(sig));
}

/// Appends a bin of `blocks` blocks holding one allocated, zeroed cell;
/// returns the cell's offset (from the start of the bins).
fn append_cell(f: &mut Vec<u8>, blocks: usize) -> u32 {
    let old = u32::from_le_bytes(f[0x28..0x2C].try_into().unwrap()) as usize;
    let size = blocks * BLOCK;
    let mut bin = vec![0u8; size];
    bin[0..4].copy_from_slice(b"hbin");
    bin[4..8].copy_from_slice(&(old as u32).to_le_bytes());
    bin[8..12].copy_from_slice(&(size as u32).to_le_bytes());
    bin[32..36].copy_from_slice(&(-((size - 32) as i32)).to_le_bytes());
    f.extend_from_slice(&bin);
    f[0x28..0x2C].copy_from_slice(&((old + size) as u32).to_le_bytes());
    (old + 32) as u32
}

/// A big-data value that claims 65535 segments (about 1 GB) but whose
/// segment list names nothing: refused without allocating its size first.
#[test]
fn big_data_size_is_checked_before_allocating() {
    let mut h = Hive::new(&u("ROOT"), 1);
    let root = h.root();
    h.set_value(root, &u("big"), 3, &vec![7; BIG_SEGMENT + 1], 1).unwrap();
    let mut f = h.write(0).unwrap();
    let list = append_cell(&mut f, 65);
    let db = find_cell(&f, b"db");
    f[db + 6..db + 8].copy_from_slice(&0xFFFFu16.to_le_bytes());
    f[db + 8..db + 12].copy_from_slice(&list.to_le_bytes());
    let vk = find_cell(&f, b"vk");
    f[vk + 8..vk + 12].copy_from_slice(&((0xFFFF * BIG_SEGMENT) as u32).to_le_bytes());
    fix_checksum(&mut f);
    let (r, largest) = track::largest(|| Hive::read(&f));
    assert!(matches!(r, Err(Error::Corrupt(_))), "{:?}", r.err());
    assert!(largest <= 4 * f.len(), "reading a {} byte file allocated {largest} bytes at once", f.len());
}

/// A key that claims a value for every 4 bytes of a large, empty value
/// list: refused without allocating room for all those values first.
#[test]
fn value_count_is_checked_before_allocating() {
    let mut h = Hive::new(&u("ROOT"), 1);
    let root = h.root();
    h.set_value(root, &u("a"), 3, &[1], 1).unwrap();
    let mut f = h.write(0).unwrap();
    let list = append_cell(&mut f, 256);
    let nk = find_cell(&f, b"nk");
    let count = (256 * BLOCK - 36) / 4;
    f[nk + 4 + 0x24..nk + 4 + 0x28].copy_from_slice(&(count as u32).to_le_bytes());
    f[nk + 4 + 0x28..nk + 4 + 0x2C].copy_from_slice(&list.to_le_bytes());
    fix_checksum(&mut f);
    let (r, largest) = track::largest(|| Hive::read(&f));
    assert!(matches!(r, Err(Error::Corrupt(_))), "{:?}", r.err());
    assert!(largest <= 4 * f.len(), "reading a {} byte file allocated {largest} bytes at once", f.len());
}
