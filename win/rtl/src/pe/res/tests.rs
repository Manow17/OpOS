use super::*;
use crate::pe::{self, DIR_RESOURCE, parse_data_headers};
use std::ffi::c_void;
use std::vec;
use std::vec::Vec;

// ------------------------------------------------- made-up trees ----

/// Builds a tree: `types` of (type, [(name, [(language, data RVA)])]),
/// each list already in the order a resource compiler writes (names
/// sorted, then numbers sorted).
#[derive(Clone)]
enum K {
    N(&'static str),
    I(u16),
}

fn build(types: &[(K, Vec<(K, Vec<(u16, u32)>)>)]) -> Vec<u8> {
    // Tables first (breadth by breadth), then names, then data entries.
    let mut out = vec![0u8; 0];
    let mut names: Vec<(usize, &'static str)> = Vec::new();
    let mut datas: Vec<(usize, u32)> = Vec::new();
    fn table(out: &mut Vec<u8>, keys: &[K]) -> usize {
        let at = out.len();
        let named = keys.iter().filter(|k| matches!(k, K::N(_))).count() as u16;
        let numbered = keys.len() as u16 - named;
        out.extend_from_slice(&[0u8; 12]);
        out.extend_from_slice(&named.to_le_bytes());
        out.extend_from_slice(&numbered.to_le_bytes());
        out.extend(core::iter::repeat_n(0u8, 8 * keys.len()));
        at
    }
    let put = |out: &mut Vec<u8>, at: usize, v: u32| out[at..at + 4].copy_from_slice(&v.to_le_bytes());
    let keys: Vec<K> = types.iter().map(|t| t.0.clone()).collect();
    let root = table(&mut out, &keys);
    let fix_key = |out: &mut Vec<u8>, entry: usize, k: &K, names: &mut Vec<(usize, &'static str)>| match k {
        K::N(s) => names.push((entry, s)),
        K::I(n) => put(out, entry, u32::from(*n)),
    };
    for (ti, (tk, list)) in types.iter().enumerate() {
        let te = root + 16 + 8 * ti;
        fix_key(&mut out, te, tk, &mut names);
        let nkeys: Vec<K> = list.iter().map(|n| n.0.clone()).collect();
        let nt = table(&mut out, &nkeys);
        put(&mut out, te + 4, 0x8000_0000 | nt as u32);
        for (ni, (nk, langs)) in list.iter().enumerate() {
            let ne = nt + 16 + 8 * ni;
            fix_key(&mut out, ne, nk, &mut names);
            let lkeys: Vec<K> = langs.iter().map(|l| K::I(l.0)).collect();
            let lt = table(&mut out, &lkeys);
            put(&mut out, ne + 4, 0x8000_0000 | lt as u32);
            for (li, &(lang, rva)) in langs.iter().enumerate() {
                let le = lt + 16 + 8 * li;
                put(&mut out, le, u32::from(lang));
                datas.push((le + 4, rva));
            }
        }
    }
    for (entry, s) in names {
        let at = out.len() as u32;
        let w: Vec<u16> = s.encode_utf16().collect();
        out.extend_from_slice(&(w.len() as u16).to_le_bytes());
        for c in w {
            out.extend_from_slice(&c.to_le_bytes());
        }
        put(&mut out, entry, 0x8000_0000 | at);
    }
    while out.len() % 4 != 0 {
        out.push(0);
    }
    for (entry, rva) in datas {
        let at = out.len() as u32;
        out.extend_from_slice(&rva.to_le_bytes());
        out.extend_from_slice(&(rva / 16).to_le_bytes());
        out.extend_from_slice(&[0u8; 8]);
        put(&mut out, entry, at);
    }
    out
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

const EN_US: &[u16] = &[0x0409, 0x0009];

/// The languages of resource `id` (RCDATA) in the tree from [`languages`]
/// and the one each query finds (0 = none), as measured on Windows
/// (FindResourceEx; the neutral queries only where the choice does not
/// depend on the user's language list).
fn language_cases() -> Vec<(u16, Vec<u16>, Vec<(u16, u16)>)> {
    vec![
        (300, vec![0x0407], vec![(0x0000, 0x0407), (0x0400, 0x0407), (0x0409, 0), (0x0407, 0x0407), (0x0007, 0), (0x0C07, 0), (0x007F, 0)]),
        (301, vec![0x0407, 0x0409], vec![(0x0000, 0x0409), (0x0409, 0x0409), (0x0809, 0), (0x0009, 0), (0x0407, 0x0407)]),
        (302, vec![0x0000, 0x0407], vec![(0x0000, 0x0000), (0x0409, 0x0000), (0x0407, 0x0407), (0x0007, 0x0000), (0x0411, 0x0000)]),
        (304, vec![0x0007, 0x0407, 0x040C], vec![(0x0000, 0x0007), (0x0409, 0), (0x0C07, 0x0007), (0x0007, 0x0007), (0x040C, 0x040C)]),
        (306, vec![0x0407, 0x0800], vec![(0x0800, 0x0800), (0x0409, 0)]),
        (307, vec![0x0009, 0x0407], vec![(0x0000, 0x0009), (0x0409, 0x0009), (0x0809, 0x0009), (0x0407, 0x0407), (0x0007, 0)]),
        (309, vec![0x007F, 0x0407], vec![(0x007F, 0x007F), (0x0409, 0)]),
        (311, vec![0x040C, 0x0411], vec![(0x0000, 0x040C), (0x0411, 0x0411), (0x0412, 0)]),
        (400, vec![0x0000, 0x0009], vec![(0x0000, 0x0000), (0x0400, 0x0009), (0x0409, 0x0009), (0x0407, 0x0000)]),
        (403, vec![0x0000, 0x0409], vec![(0x0000, 0x0000), (0x0400, 0x0409), (0x0809, 0x0000)]),
        (409, vec![0x0001, 0x0401], vec![(0x0000, 0x0001), (0x0801, 0x0001), (0x0409, 0)]),
    ]
}

#[test]
fn languages_are_chosen_as_on_windows() {
    let cases = language_cases();
    let names = cases.iter().map(|(id, langs, _)| (K::I(*id), langs.iter().map(|&l| (l, 0x1000 + u32::from(l))).collect())).collect();
    let data = build(&[(K::I(10), names)]);
    let t = Tree::new(&data);
    for (id, _, queries) in &cases {
        for &(q, want) in queries {
            let got = t.find_data(Id::Num(10), Id::Num(*id), q, EN_US).unwrap();
            match got {
                Ok(at) => assert_eq!(t.data(at).unwrap().rva, 0x1000 + u32::from(want), "resource {id}, language {q:04X}"),
                Err(m) => {
                    assert_eq!(want, 0, "resource {id}, language {q:04X}: {m:?}");
                    assert_eq!(m, Miss::Language);
                }
            }
        }
    }
}

#[test]
fn names_numbers_and_misses() {
    let data = build(&[
        (K::N("MYTYPE"), vec![(K::N("ITEM1"), vec![(0x409, 0x100)]), (K::N("ITEM2"), vec![(0x409, 0x200)]), (K::I(5), vec![(0x409, 0x300)])]),
        (K::I(10), vec![(K::N("MYNAME"), vec![(0x409, 0x400)]), (K::I(300), vec![(0x407, 0x500)])]),
    ]);
    let t = Tree::new(&data);
    let found = |ty: Id, name: Id| t.find_data(ty, name, 0, EN_US).unwrap().map(|at| t.data(at).unwrap().rva);
    assert_eq!(found(Id::Name(&w("MYTYPE")), Id::Name(&w("ITEM2"))), Ok(0x200));
    assert_eq!(found(Id::Name(&w("MYTYPE")), Id::Num(5)), Ok(0x300));
    assert_eq!(found(Id::Num(10), Id::Name(&w("MYNAME"))), Ok(0x400));
    assert_eq!(found(Id::Num(10), Id::Num(300)), Ok(0x500));
    // Exact comparison: callers upper-case.
    assert_eq!(found(Id::Name(&w("mytype")), Id::Num(5)), Err(Miss::Type));
    assert_eq!(found(Id::Name(&w("MYTYP")), Id::Num(5)), Err(Miss::Type));
    assert_eq!(found(Id::Name(&w("MYTYPEX")), Id::Num(5)), Err(Miss::Type));
    assert_eq!(found(Id::Num(11), Id::Num(5)), Err(Miss::Type));
    assert_eq!(found(Id::Num(10), Id::Num(301)), Err(Miss::Name));
    assert_eq!(found(Id::Num(10), Id::Name(&w("ITEM1"))), Err(Miss::Name));
    assert_eq!(t.find_data(Id::Num(10), Id::Num(300), 0x409, EN_US).unwrap(), Err(Miss::Language));
    assert_eq!(t.find_table(&[]).unwrap(), Ok(0));
    let types = t.entries(0).unwrap();
    assert_eq!(types.len(), 2);
    let Key::Name(at) = types[0].key else { panic!("first type is not named") };
    assert_eq!(t.name(at).unwrap(), w("MYTYPE"));
    assert_eq!(types[1].key, Key::Num(10));
    let names = t.entries(types[0].target).unwrap();
    assert_eq!(names.iter().map(|e| e.key).filter(|k| matches!(k, Key::Num(_))).count(), 1);
}

#[test]
fn damaged_trees_are_errors_not_panics() {
    let data = build(&[(K::I(10), vec![(K::N("A"), vec![(0x409, 0x100)]), (K::I(1), vec![(0x409, 0x200), (0x407, 0x300)])])]);
    let mut x = 0x2545_F491_4F6C_DD1Du64;
    for _ in 0..20000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let mut d = data.clone();
        let i = (x % d.len() as u64) as usize;
        d[i] = (x >> 32) as u8;
        let cut = (x as usize >> 40) % (d.len() + 1);
        for d in [&d[..], &d[..cut]] {
            let t = Tree::new(d);
            let _ = t.find_data(Id::Num(10), Id::Num(1), 0, EN_US);
            let _ = t.find_data(Id::Num(10), Id::Name(&w("A")), 0x407, EN_US);
            if let Ok(types) = t.entries(0) {
                for e in types.iter().take(8) {
                    let _ = t.entries(e.target);
                    if let Key::Name(at) = e.key {
                        let _ = t.name(at);
                    }
                }
            }
        }
    }
}

#[test]
fn string_blocks() {
    let mut b = Vec::new();
    for s in ["", "one", "", "three"] {
        let u = w(s);
        b.extend_from_slice(&(u.len() as u16).to_le_bytes());
        for c in u {
            b.extend_from_slice(&c.to_le_bytes());
        }
    }
    assert_eq!(block_string(&b, 0), Some((2, 0)));
    assert_eq!(block_string(&b, 1), Some((4, 3)));
    assert_eq!(block_string(&b, 2), Some((12, 0)));
    assert_eq!(block_string(&b, 3), Some((14, 5)));
    assert_eq!(block_string(&b, 4), None);
    assert_eq!(block_string(&b[..b.len() - 1], 3), None);
}

// ----------------------------------------- the host's own resources ----

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
    fn EnumResourceTypesExW(module: *mut c_void, f: extern "system" fn(*mut c_void, *const u16, isize) -> i32, param: isize, flags: u32, lang: u16) -> i32;
    fn EnumResourceNamesExW(module: *mut c_void, ty: *const u16, f: extern "system" fn(*mut c_void, *const u16, *const u16, isize) -> i32, param: isize, flags: u32, lang: u16) -> i32;
    fn EnumResourceLanguagesExW(module: *mut c_void, ty: *const u16, name: *const u16, f: extern "system" fn(*mut c_void, *const u16, *const u16, u16, isize) -> i32, param: isize, flags: u32, lang: u16) -> i32;
}

const LOAD_LIBRARY_AS_DATAFILE: u32 = 0x2;
const LOAD_LIBRARY_AS_IMAGE_RESOURCE: u32 = 0x20;
const RESOURCE_ENUM_LN: u32 = 1;

type LdrFind = unsafe extern "system" fn(*mut c_void, *const usize, u32, *mut *const u8) -> i32;

/// What Windows's enumeration and ntdll's lookup say about one module.
fn as_ids(k: Key, t: &Tree) -> (Option<u16>, Vec<u16>) {
    match k {
        Key::Num(n) => (Some(n), Vec::new()),
        Key::Name(at) => (None, t.name(at).unwrap()),
    }
}

/// A resource id as Windows passes it: a number, or a NUL-terminated name.
fn raw_id(id: &(Option<u16>, Vec<u16>), keep: &mut Vec<Vec<u16>>) -> usize {
    match id {
        (Some(n), _) => usize::from(*n),
        (None, s) => {
            let mut z = s.clone();
            z.push(0);
            keep.push(z);
            keep.last().unwrap().as_ptr() as usize
        }
    }
}

fn from_raw(p: *const u16) -> (Option<u16>, Vec<u16>) {
    if (p as usize) >> 16 == 0 {
        return (Some(p as usize as u16), Vec::new());
    }
    let mut v = Vec::new();
    // SAFETY: a NUL-terminated name from the enumeration.
    unsafe {
        let mut i = 0;
        while *p.add(i) != 0 {
            v.push(*p.add(i));
            i += 1;
        }
    }
    (None, v)
}

extern "system" fn on_type(_m: *mut c_void, ty: *const u16, out: isize) -> i32 {
    // SAFETY: `out` is the Vec the test passed.
    unsafe { (*(out as *mut Vec<(Option<u16>, Vec<u16>)>)).push(from_raw(ty)) };
    1
}

extern "system" fn on_name(_m: *mut c_void, _ty: *const u16, name: *const u16, out: isize) -> i32 {
    // SAFETY: as above.
    unsafe { (*(out as *mut Vec<(Option<u16>, Vec<u16>)>)).push(from_raw(name)) };
    1
}

extern "system" fn on_lang(_m: *mut c_void, _ty: *const u16, _name: *const u16, lang: u16, out: isize) -> i32 {
    // SAFETY: as above.
    unsafe { (*(out as *mut Vec<u16>)).push(lang) };
    1
}

/// Host files with resources in the file itself (not only in .mui files).
fn host_files() -> Vec<std::path::PathBuf> {
    let root = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| "C:\\Windows".into());
    ["System32\\kernel32.dll", "System32\\user32.dll", "System32\\shell32.dll", "System32\\cmd.exe", "System32\\notepad.exe", "explorer.exe", "System32\\comdlg32.dll", "SysWOW64\\kernel32.dll", "SysWOW64\\shell32.dll"]
        .iter()
        .map(|f| root.join(f))
        .filter(|p| p.is_file())
        .collect()
}

#[test]
fn host_resources_match_ntdll_and_kernel32() {
    let find: LdrFind = unsafe { crate::host::func("ntdll.dll", "LdrFindResource_U") };
    let mut checked = 0;
    let mut named = 0;
    for path in host_files() {
        let file = std::fs::read(&path).unwrap();
        let h = parse_data_headers(&file).unwrap();
        let (rva, size) = h.dir(DIR_RESOURCE);
        if rva == 0 {
            continue;
        }
        // The tree as a mapped image has it, and as the file has it.
        let off = pe::rva_to_offset(&file, &h, rva, size).unwrap() as usize;
        assert_eq!(pe::rva_to_file_offset(&file, &h, rva), Some(off as u32), "{}", path.display());
        let tree_bytes = &file[off..off + size as usize];
        let t = Tree::new(tree_bytes);
        // A copy: a file already loaded as a module (kernel32.dll) would
        // give its module handle instead of a data-file handle.
        let copy = std::env::temp_dir().join(format!("opos-res-{}-{}", std::process::id(), path.file_name().unwrap().to_str().unwrap()));
        std::fs::write(&copy, &file).unwrap();
        let wide: Vec<u16> = copy.as_os_str().to_str().unwrap().encode_utf16().chain([0]).collect();
        // SAFETY: a NUL-terminated path; data-file loads run nothing.
        let image = unsafe { LoadLibraryExW(wide.as_ptr(), core::ptr::null_mut(), LOAD_LIBRARY_AS_IMAGE_RESOURCE) };
        // SAFETY: as above.
        let data = unsafe { LoadLibraryExW(wide.as_ptr(), core::ptr::null_mut(), LOAD_LIBRARY_AS_DATAFILE) };
        assert!(!image.is_null() && !data.is_null(), "{}", path.display());
        assert_eq!(image as usize & 3, 2);
        assert_eq!(data as usize & 3, 1);
        let image_base = image as usize & !3;
        let data_base = data as usize & !3;

        let mut types = Vec::new();
        // SAFETY: the callback matches; `types` outlives the call.
        unsafe { EnumResourceTypesExW(image, on_type, &raw mut types as isize, RESOURCE_ENUM_LN, 0) };
        let mine: Vec<_> = t.entries(0).unwrap().iter().map(|e| as_ids(e.key, &t)).collect();
        assert_eq!(mine, types, "{}: types", path.display());
        for te in t.entries(0).unwrap() {
            let ty = as_ids(te.key, &t);
            let mut keep = Vec::new();
            let raw_ty = raw_id(&ty, &mut keep);
            let mut names = Vec::new();
            // SAFETY: as above.
            unsafe { EnumResourceNamesExW(image, raw_ty as *const u16, on_name, &raw mut names as isize, RESOURCE_ENUM_LN, 0) };
            let my_names: Vec<_> = t.entries(te.target).unwrap().iter().map(|e| as_ids(e.key, &t)).collect();
            assert_eq!(my_names, names, "{}: names of {ty:?}", path.display());
            for ne in t.entries(te.target).unwrap() {
                let name = as_ids(ne.key, &t);
                named += usize::from(name.0.is_none() || ty.0.is_none());
                let raw_name = raw_id(&name, &mut keep);
                let mut langs = Vec::new();
                // SAFETY: as above.
                unsafe { EnumResourceLanguagesExW(image, raw_ty as *const u16, raw_name as *const u16, on_lang, &raw mut langs as isize, RESOURCE_ENUM_LN, 0) };
                let my_langs: Vec<u16> = t.entries(ne.target).unwrap().iter().map(|e| match e.key {
                    Key::Num(n) => n,
                    Key::Name(_) => panic!("a named language"),
                }).collect();
                assert_eq!(my_langs, langs, "{}: languages of {ty:?} {name:?}", path.display());
                let tid = match &ty {
                    (Some(n), _) => Id::Num(*n),
                    (None, s) => Id::Name(s),
                };
                let nid = match &name {
                    (Some(n), _) => Id::Num(*n),
                    (None, s) => Id::Name(s),
                };
                // Every specific language there is and a few that may not
                // be; the neutral choice where it does not depend on the
                // host's language list.
                let mut queries: Vec<u16> = my_langs.clone();
                queries.extend([0x0409, 0x0407, 0x0009, 0x0809, 0x0411]);
                if my_langs.len() == 1 || my_langs.contains(&0) || my_langs.contains(&0x0409) {
                    queries.push(0);
                }
                for q in queries {
                    let ids = [raw_ty, raw_name, usize::from(q)];
                    for (base, handle, tree_at) in [(image_base, image, rva as usize), (data_base, data, off)] {
                        let mut entry: *const u8 = core::ptr::null();
                        // SAFETY: a three-level path; the out pointer is valid.
                        let s = unsafe { find(handle, ids.as_ptr(), 3, &mut entry) };
                        let mine = t.find_data(tid, nid, q, EN_US).unwrap();
                        match mine {
                            Ok(at) => {
                                assert_eq!(s, 0, "{}: {ty:?} {name:?} {q:04X}", path.display());
                                assert_eq!(entry as usize - base, tree_at + at as usize, "{}: {ty:?} {name:?} {q:04X}", path.display());
                                let d = t.data(at).unwrap();
                                assert!(pe::rva_to_offset(&file, &h, d.rva, d.size).is_some());
                            }
                            Err(Miss::Language) => assert_eq!(s as u32, 0xC000_0204, "{}: {ty:?} {name:?} {q:04X}", path.display()),
                            Err(m) => panic!("{}: {ty:?} {name:?}: {m:?}", path.display()),
                        }
                        checked += 1;
                    }
                }
            }
            drop(keep);
        }
        // Misses at each level.
        let mut entry: *const u8 = core::ptr::null();
        for (ids, status, miss) in [([0x7FF0usize, 1, 0], 0xC000_008Au32, Miss::Type)] {
            // SAFETY: as above.
            assert_eq!(unsafe { find(image, ids.as_ptr(), 3, &mut entry) } as u32, status);
            assert_eq!(t.find_data(Id::Num(0x7FF0), Id::Num(1), 0, EN_US).unwrap(), Err(miss));
        }
        // SAFETY: handles from LoadLibraryExW.
        unsafe {
            FreeLibrary(image);
            FreeLibrary(data);
        }
        let _ = std::fs::remove_file(&copy);
    }
    assert!(checked > 500, "only {checked} lookups compared");
    assert!(named > 0, "no named resources among the host files");
}
