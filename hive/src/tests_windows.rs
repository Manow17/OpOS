//! Host tests against Windows itself: hives that Windows writes are read
//! here, and hives written here are loaded by Windows and read back
//! through its registry API.
//!
//! Both directions use RegLoadAppKey, which loads a hive file privately
//! for this process (under `\REGISTRY\A`, not visible elsewhere) and creates
//! the file when it does not exist; nothing in HKEY_CURRENT_USER or
//! HKEY_LOCAL_MACHINE is touched. The files live in a temporary folder that
//! each test removes.

use crate::name::utf16;
use crate::write::BIG_SEGMENT;
use crate::*;
use std::path::{Path, PathBuf};

type Hkey = isize;

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegLoadAppKeyW(file: *const u16, key: *mut Hkey, access: u32, options: u32, reserved: u32) -> i32;
    fn RegCloseKey(key: Hkey) -> i32;
    fn RegFlushKey(key: Hkey) -> i32;
    fn RegCreateKeyExW(key: Hkey, sub: *const u16, reserved: u32, class: *const u16, options: u32, access: u32, sa: usize, out: *mut Hkey, disposition: *mut u32) -> i32;
    fn RegSetValueExW(key: Hkey, name: *const u16, reserved: u32, kind: u32, data: *const u8, size: u32) -> i32;
    fn RegEnumKeyExW(key: Hkey, index: u32, name: *mut u16, count: *mut u32, reserved: usize, class: *mut u16, class_count: *mut u32, time: usize) -> i32;
    fn RegEnumValueW(key: Hkey, index: u32, name: *mut u16, count: *mut u32, reserved: usize, kind: *mut u32, data: *mut u8, size: *mut u32) -> i32;
    fn RegQueryInfoKeyW(
        key: Hkey,
        class: *mut u16,
        class_count: *mut u32,
        reserved: usize,
        subkeys: *mut u32,
        max_subkey: *mut u32,
        max_class: *mut u32,
        values: *mut u32,
        max_value_name: *mut u32,
        max_value: *mut u32,
        security: usize,
        time: usize,
    ) -> i32;
}

const KEY_ALL_ACCESS: u32 = 0xF003F;
const REG_PROCESS_APPKEY: u32 = 1;

fn z(s: &[u16]) -> Vec<u16> {
    s.iter().copied().chain([0]).collect()
}

/// A folder for one test's files, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("opos-hive-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Windows may hold the file for a moment after the last handle.
        for _ in 0..50 {
            if std::fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

fn wide_path(p: &Path) -> Vec<u16> {
    z(&utf16(p.to_str().unwrap()))
}

fn load(p: &Path) -> Hkey {
    let mut k = 0;
    // SAFETY: a NUL-terminated path and an out pointer.
    let e = unsafe { RegLoadAppKeyW(wide_path(p).as_ptr(), &mut k, KEY_ALL_ACCESS, REG_PROCESS_APPKEY, 0) };
    assert_eq!(e, 0, "RegLoadAppKey({}) failed", p.display());
    k
}

/// Reads a file Windows may still hold for a moment after unloading it.
fn read_when_free(p: &Path) -> Vec<u8> {
    for _ in 0..100 {
        if let Ok(b) = std::fs::read(p) {
            if let Ok(h) = Hive::read(&b) {
                // A complete primary file (Windows may update it in steps).
                drop(h);
                return b;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::fs::read(p).unwrap()
}

/// What a key holds, read the same way from a [`Hive`] and from Windows.
#[derive(Debug, PartialEq)]
struct Tree {
    name: Vec<u16>,
    class: Vec<u16>,
    maxima: Maxima,
    values: Vec<Value>,
    subkeys: Vec<Tree>,
}

fn tree_of(h: &Hive, id: KeyId, name: Vec<u16>) -> Tree {
    let k = h.key(id).unwrap();
    let subkeys = (0..k.subkey_count()).map(|i| k.subkey_at(i).unwrap()).map(|c| tree_of(h, c, h.key(c).unwrap().name().to_vec())).collect();
    Tree { name, class: k.class().to_vec(), maxima: k.maxima(), values: k.values().to_vec(), subkeys }
}

fn tree_of_windows(k: Hkey, name: Vec<u16>) -> Tree {
    let (mut sub, mut max_sub, mut max_class, mut vals, mut max_vname, mut max_data) = (0, 0, 0, 0, 0, 0);
    let mut class = vec![0u16; 1024];
    let mut class_len = class.len() as u32;
    // SAFETY: valid out pointers and buffers of the stated sizes.
    let e = unsafe { RegQueryInfoKeyW(k, class.as_mut_ptr(), &mut class_len, 0, &mut sub, &mut max_sub, &mut max_class, &mut vals, &mut max_vname, &mut max_data, 0, 0) };
    assert_eq!(e, 0);
    class.truncate(class_len as usize);
    let mut values = Vec::new();
    for i in 0..vals {
        let mut n = vec![0u16; 16_384];
        let mut nl = n.len() as u32;
        let mut d = vec![0u8; max_data as usize + 16];
        let mut dl = d.len() as u32;
        let mut kind = 0;
        // SAFETY: as above.
        let e = unsafe { RegEnumValueW(k, i, n.as_mut_ptr(), &mut nl, 0, &mut kind, d.as_mut_ptr(), &mut dl) };
        assert_eq!(e, 0);
        n.truncate(nl as usize);
        d.truncate(dl as usize);
        values.push(Value { name: n, kind, data: d });
    }
    let mut subkeys = Vec::new();
    for i in 0..sub {
        let mut n = vec![0u16; 300];
        let mut nl = n.len() as u32;
        // SAFETY: as above.
        assert_eq!(unsafe { RegEnumKeyExW(k, i, n.as_mut_ptr(), &mut nl, 0, core::ptr::null_mut(), core::ptr::null_mut(), 0) }, 0);
        n.truncate(nl as usize);
        let mut c = 0;
        // SAFETY: as above.
        assert_eq!(unsafe { RegCreateKeyExW(k, z(&n).as_ptr(), 0, core::ptr::null(), 0, KEY_ALL_ACCESS, 0, &mut c, core::ptr::null_mut()) }, 0);
        subkeys.push(tree_of_windows(c, n));
        // SAFETY: a key opened above.
        unsafe { RegCloseKey(c) };
    }
    let maxima = Maxima { name: 2 * max_sub, class: 2 * max_class, value_name: 2 * max_vname, value_data: max_data };
    Tree { name, class, maxima, values, subkeys }
}

/// Where two trees first differ (None if they are the same).
fn first_difference(a: &Tree, b: &Tree, path: &str) -> Option<String> {
    let here = format!("{path}/{}", String::from_utf16_lossy(&a.name));
    if a.name != b.name {
        return Some(format!("{here}: name {:?} vs {:?}", String::from_utf16_lossy(&a.name), String::from_utf16_lossy(&b.name)));
    }
    if a.class != b.class {
        return Some(format!("{here}: class {:?} vs {:?}", String::from_utf16_lossy(&a.class), String::from_utf16_lossy(&b.class)));
    }
    if a.values.len() != b.values.len() {
        return Some(format!("{here}: {} values vs {}", a.values.len(), b.values.len()));
    }
    for (x, y) in a.values.iter().zip(&b.values) {
        if x != y {
            return Some(format!("{here}: value {:?} type {} ({} bytes) vs {:?} type {} ({} bytes)", String::from_utf16_lossy(&x.name), x.kind, x.data.len(), String::from_utf16_lossy(&y.name), y.kind, y.data.len()));
        }
    }
    if a.maxima != b.maxima {
        return Some(format!("{here}: maxima {:?} vs {:?}", a.maxima, b.maxima));
    }
    if a.subkeys.len() != b.subkeys.len() {
        return Some(format!("{here}: {} subkeys vs {}", a.subkeys.len(), b.subkeys.len()));
    }
    a.subkeys.iter().zip(&b.subkeys).find_map(|(x, y)| first_difference(x, y, &here))
}

fn assert_trees(seen: &Tree, expected: &Tree) {
    if let Some(d) = first_difference(seen, expected, "") {
        panic!("Windows sees something else: {d}");
    }
}

/// The test content, built through `create` and `set` callbacks so the
/// same tree goes into Windows and into a [`Hive`].
fn build<K: Copy>(root: K, create: &mut dyn FnMut(K, &str, &str) -> K, set: &mut dyn FnMut(K, &str, u32, &[u8])) {
    let a = create(root, "Software", "");
    let v = create(a, "Vendor Ä ключ", "Vendor class");
    for (i, len) in [0usize, 1, 4, 5, 300, BIG_SEGMENT, BIG_SEGMENT + 1, 70_000].into_iter().enumerate() {
        let data: Vec<u8> = (0..len).map(|j| (j * 13 + i) as u8).collect();
        set(v, &format!("bin{len}"), 3, &data);
    }
    let text: Vec<u8> = "text value ω".encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    set(v, "", 1, &text);
    set(v, "Ünïcode name", 1, &text);
    set(v, "dword", 4, &7u32.to_le_bytes());
    set(v, "odd type", 0x1234_5678, b"xyz");
    let many = create(a, "Many", "");
    for i in 0..1500 {
        let k = create(many, &format!("Item {i:04}"), if i % 100 == 0 { "c" } else { "" });
        if i % 7 == 0 {
            set(k, "n", 4, &(i as u32).to_le_bytes());
        }
    }
    let mut deep = create(root, "Deep", "");
    for i in 0..40 {
        deep = create(deep, &format!("level{i}"), "");
    }
    set(deep, "bottom", 1, b"b\0\0\0");
    for n in ["zz", "_", "a", "B", "ä", "Ä2", "~"] {
        create(root, n, "");
    }
}

/// Builds the test tree in Windows below `k`; returns the handles it
/// opened (close them, or the hive stays loaded).
fn build_windows(k: Hkey) -> Vec<Hkey> {
    let opened = std::cell::RefCell::new(Vec::new());
    build(
        k,
        &mut |parent, name, class| {
            let mut c = 0;
            let cls = z(&utf16(class));
            // SAFETY: NUL-terminated strings and an out pointer.
            let e = unsafe { RegCreateKeyExW(parent, z(&utf16(name)).as_ptr(), 0, if class.is_empty() { core::ptr::null() } else { cls.as_ptr() }, 0, KEY_ALL_ACCESS, 0, &mut c, core::ptr::null_mut()) };
            assert_eq!(e, 0, "creating {name}");
            opened.borrow_mut().push(c);
            c
        },
        &mut |key, name, kind, data| {
            // SAFETY: as above; `data` is as long as stated.
            let e = unsafe { RegSetValueExW(key, z(&utf16(name)).as_ptr(), 0, kind, data.as_ptr(), data.len() as u32) };
            assert_eq!(e, 0, "setting {name}");
        },
    );
    opened.into_inner()
}

fn build_hive() -> Hive {
    let mut h = Hive::new(&utf16("OpOS"), 0x01DA_0000_0000_0000);
    let root = h.root();
    let h_cell = std::cell::RefCell::new(&mut h);
    build(
        root,
        &mut |parent, name, class| h_cell.borrow_mut().create(parent, &utf16(name), &utf16(class), false, 1).unwrap(),
        &mut |key, name, kind, data| h_cell.borrow_mut().set_value(key, &utf16(name), kind, data, 2).unwrap(),
    );
    h
}

/// Closes every handle `build_windows` opened: the keys are unloaded with
/// the hive when the last one goes.
fn close_all(handles: impl IntoIterator<Item = Hkey>) {
    for k in handles {
        // SAFETY: handles this test opened.
        unsafe { RegCloseKey(k) };
    }
}

/// Has Windows write the test tree into a new hive file; returns what
/// Windows reports for it.
fn windows_hive(file: &Path) -> Tree {
    let root = load(file);
    let handles = build_windows(root);
    let tree = tree_of_windows(root, Vec::new());
    // SAFETY: the hive's root key.
    assert_eq!(unsafe { RegFlushKey(root) }, 0);
    close_all(handles);
    close_all([root]);
    tree
}

#[test]
fn windows_written_hive_reads_back() {
    let dir = Scratch::new("from-windows");
    let file = dir.file("windows.hiv");
    let from_windows = windows_hive(&file);
    let bytes = read_when_free(&file);
    let h = Hive::read(&bytes).unwrap_or_else(|e| panic!("reading the hive Windows wrote: {e:?}"));
    let ours = tree_of(&h, h.root(), Vec::new());
    assert_trees(&ours, &from_windows);
    // Written again by us, it reads back the same.
    let again = Hive::read(&h.write(0).unwrap()).unwrap();
    assert_eq!(tree_of(&again, again.root(), Vec::new()), from_windows);
    // And it matches the same tree built here.
    let built = build_hive();
    assert_eq!(tree_of(&built, built.root(), Vec::new()), from_windows);
}

#[test]
fn windows_loads_our_hive() {
    let dir = Scratch::new("to-windows");
    let file = dir.file("ours.hiv");
    let h = build_hive();
    std::fs::write(&file, h.write(0x01DA_0000_0000_0000).unwrap()).unwrap();
    let root = load(&file);
    let seen = tree_of_windows(root, Vec::new());
    close_all([root]);
    assert_trees(&seen, &tree_of(&h, h.root(), Vec::new()));
}

#[test]
fn windows_loads_a_windows_hive_we_rewrote() {
    let dir = Scratch::new("round-trip");
    let first = dir.file("first.hiv");
    let expected = windows_hive(&first);
    let h = Hive::read(&read_when_free(&first)).unwrap();
    let second = dir.file("second.hiv");
    std::fs::write(&second, h.write(0).unwrap()).unwrap();
    let root = load(&second);
    let seen = tree_of_windows(root, Vec::new());
    close_all([root]);
    assert_trees(&seen, &expected);
}

/// New app hives from Windows are format 1.3, which has no big-data cells.
/// Here Windows adds values to a 1.5 hive written by us, so it writes its
/// own big-data cells, and we read them.
#[test]
fn windows_writes_big_data_into_a_version_5_hive() {
    let dir = Scratch::new("big-data");
    let file = dir.file("v5.hiv");
    let mut h = Hive::new(&utf16("OpOS"), 1);
    let root = h.root();
    h.create(root, &utf16("Data"), &[], false, 1).unwrap();
    std::fs::write(&file, h.write(1).unwrap()).unwrap();
    let k = load(&file);
    let mut d = 0;
    // SAFETY: NUL-terminated strings and out pointers.
    assert_eq!(unsafe { RegCreateKeyExW(k, z(&utf16("Data")).as_ptr(), 0, core::ptr::null(), 0, KEY_ALL_ACCESS, 0, &mut d, core::ptr::null_mut()) }, 0);
    for len in [BIG_SEGMENT, BIG_SEGMENT + 1, 2 * BIG_SEGMENT, 100_000] {
        let data: Vec<u8> = (0..len).map(|j| (j * 31 + len) as u8).collect();
        // SAFETY: as above.
        assert_eq!(unsafe { RegSetValueExW(d, z(&utf16(&format!("v{len}"))).as_ptr(), 0, 3, data.as_ptr(), len as u32) }, 0);
    }
    let expected = tree_of_windows(k, Vec::new());
    // SAFETY: the hive's root key.
    assert_eq!(unsafe { RegFlushKey(k) }, 0);
    close_all([d, k]);
    let bytes = read_when_free(&file);
    assert_eq!(u32::from_le_bytes(bytes[0x18..0x1C].try_into().unwrap()), 5, "Windows changed the format version");
    let back = Hive::read(&bytes).unwrap();
    assert_trees(&tree_of(&back, back.root(), Vec::new()), &expected);
    let data = back.find(back.root(), &utf16("data")).unwrap();
    assert_eq!(back.key(data).unwrap().value(&utf16("v100000")).unwrap().data.len(), 100_000);
}
