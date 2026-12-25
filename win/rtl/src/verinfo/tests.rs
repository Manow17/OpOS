use super::*;
use crate::pe::res::{Id, Tree};
use crate::pe::{self, DIR_RESOURCE, parse_headers};
use std::vec;
use std::vec::Vec;

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// A resource made by hand (what Windows did with it was measured): a
/// root with fixed information and five leaves with values of 1, 2, 0, 2
/// and 3 units, text and binary.
fn crafted() -> Vec<u8> {
    let words: Vec<u16> = [
        &[172u16, 52, 0][..],
        &w("VS_VERSION_INFO"),
        &[0, 0, 0x04BD, 0xFEEF, 0, 1],
        &[0; 22],
        &[14, 1, 1, 0x4B, 0x31, 0, 0x78, 0],
        &[16, 2, 1, 0x4B, 0x32, 0, 0, 0x78],
        &[12, 0, 0, 0x4B, 0x33, 0],
        &[14, 2, 0, 0x4B, 0x34, 0, 0x0500, 0],
        &[18, 3, 1, 0x4B, 0x35, 0, 0x61, 0x62, 0, 0],
    ]
    .concat();
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

#[test]
fn crafted_values_are_where_windows_puts_them() {
    let res = crafted();
    assert_eq!(res.len(), 172);
    assert_eq!(info_size(172), 348);
    let mut buf = vec![0xCCu8; 348];
    fill(&res, &mut buf, true).unwrap();
    assert_eq!(&buf[172..176], SIGNATURE);
    // (path, offset, length) as VerQueryValueW gave them.
    for (path, at, len) in [("\\", 40, 52), ("\\K1", 102, 1), ("\\K2", 120, 2), ("\\K3", 134, 0), ("\\K4", 148, 2), ("\\K5", 164, 3)] {
        let n = query(&buf, &w(path)).unwrap();
        assert_eq!((n.value_at(), n.value_len), (at, len), "{path}");
    }
    // VerQueryValueA's places for the text ones.
    assert_eq!(ansi_place(172, true, 102).0, 278);
    assert_eq!(ansi_place(172, true, 164).0, 340);
    // Without the signature (a resource of 328 bytes, two strings, as
    // measured).
    assert_eq!(ansi_place(328, false, 184).0, 420);
    assert_eq!(ansi_place(328, false, 244).0, 450);
    assert_eq!(query(&buf, &w("\\K6")), None);
    assert_eq!(query(&buf, &w("\\K1\\K2")), None);
}

#[test]
fn fill_truncates_as_windows_does() {
    // A resource the size of the test program's: the root's own part ends
    // at 92; (buffer size, bytes written, root length, result).
    let mut res = crafted();
    res.resize(556, 0);
    res[..2].copy_from_slice(&556u16.to_le_bytes());
    for (n, written, len, ok) in [
        (91usize, 0usize, None, Err(FillError::TooSmall)),
        (92, 48, Some(44u16), Err(FillError::Truncated)),
        (95, 48, Some(44), Err(FillError::Truncated)),
        (96, 92, Some(44), Ok(())),
        (187, 92, Some(88), Ok(())),
        (189, 96, Some(92), Ok(())),
        (300, 152, Some(148), Ok(())),
        (1115, 556, Some(552), Ok(())),
        (1116, 560, Some(556), Ok(())),
        (1180, 560, Some(556), Ok(())),
    ] {
        let mut buf = vec![0xCCu8; n];
        assert_eq!(fill(&res, &mut buf, true), ok, "{n}");
        let last = buf.iter().rposition(|&b| b != 0xCC).map_or(0, |i| i + 1);
        assert_eq!(last, written, "{n}");
        if let Some(l) = len {
            assert_eq!(u16::from_le_bytes([buf[0], buf[1]]), l, "{n}");
            // The fixed information is there only if the root still holds
            // it.
            assert_eq!(query(&buf, &w("\\")).is_some(), l >= 92, "{n}");
        }
    }
}

#[test]
fn damaged_buffers_are_not_found_not_panics() {
    let res = crafted();
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..20000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let mut b = res.clone();
        let i = (x % b.len() as u64) as usize;
        b[i] = (x >> 32) as u8;
        let cut = (x as usize >> 40) % (b.len() + 1);
        for b in [&b[..], &b[..cut]] {
            for p in ["\\", "\\K1", "\\K5", "\\K9"] {
                let _ = query(b, &w(p));
            }
            let mut out = vec![0u8; (x as usize >> 20) % 400];
            let _ = fill(b, &mut out, x & 1 == 0);
        }
    }
}

// --------------------------------------- the host's version.dll ----

type SizeW = unsafe extern "system" fn(u32, *const u16, *mut u32) -> u32;
type InfoW = unsafe extern "system" fn(u32, *const u16, u32, u32, *mut u8) -> i32;
type QueryW = unsafe extern "system" fn(*const u8, *const u16, *mut *const u8, *mut u32) -> i32;
type QueryA = unsafe extern "system" fn(*const u8, *const u8, *mut *const u8, *mut u32) -> i32;

/// The first byte where two buffers differ: (offset, one, other).
fn first_diff(a: &[u8], b: &[u8]) -> Option<(usize, u8, u8)> {
    a.iter().zip(b).enumerate().find(|(_, (x, y))| x != y).map(|(i, (x, y))| (i, *x, *y))
}

/// FILE_VER_GET_NEUTRAL: the file's own resource, not a .mui file's.
const NEUTRAL: u32 = 2;

/// The version resource of a host file, found with our own resource code.
fn version_resource(file: &[u8]) -> Option<Vec<u8>> {
    let h = parse_headers(file).ok()?;
    let (rva, size) = h.dir(DIR_RESOURCE);
    let off = pe::rva_to_offset(file, &h, rva, size)? as usize;
    let t = Tree::new(&file[off..off + size as usize]);
    let at = t.find_data(Id::Num(16), Id::Num(1), 0, &[0x0409, 0x0009]).ok()?.ok()?;
    let d = t.data(at).ok()?;
    let o = pe::rva_to_offset(file, &h, d.rva, d.size)? as usize;
    Some(file[o..o + d.size as usize].to_vec())
}

#[test]
fn host_version_info_matches_version_dll() {
    // SAFETY: the functions' real signatures.
    let (size_w, info_w, query_w, query_a): (SizeW, InfoW, QueryW, QueryA) = unsafe {
        (
            crate::host::func("version.dll", "GetFileVersionInfoSizeExW"),
            crate::host::func("version.dll", "GetFileVersionInfoExW"),
            crate::host::func("version.dll", "VerQueryValueW"),
            crate::host::func("version.dll", "VerQueryValueA"),
        )
    };
    let root = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| "C:\\Windows".into());
    let mut files = 0;
    for f in ["System32\\kernel32.dll", "System32\\ntdll.dll", "System32\\user32.dll", "System32\\cmd.exe", "System32\\notepad.exe", "System32\\version.dll"] {
        let path = root.join(f);
        let Ok(file) = std::fs::read(&path) else { continue };
        let Some(mut res) = version_resource(&file) else { continue };
        let wide: Vec<u16> = path.as_os_str().to_str().unwrap().encode_utf16().chain([0]).collect();
        let mut handle = 0xDEADu32;
        // SAFETY: a NUL-terminated path, a valid out pointer.
        let n = unsafe { size_w(NEUTRAL, wide.as_ptr(), &mut handle) };
        if n != info_size(info_len(&res) as u32) {
            continue;
        }
        files += 1;
        let mut windows = vec![0xCCu8; n as usize + 64];
        let mut ours = windows.clone();
        // SAFETY: a buffer of `n` bytes.
        assert_eq!(unsafe { info_w(NEUTRAL, wide.as_ptr(), 0, n, windows.as_mut_ptr()) }, 1, "{f}");
        // Windows reports older file versions of some of its own DLLs to
        // programs that do not say they know Windows 10 (as GetVersionEx
        // does): the fixed information is taken from what it gave.
        let fixed = query(&res, &[]).unwrap();
        let span = fixed.value_at()..fixed.value_at() + fixed.value_bytes();
        res[span.clone()].copy_from_slice(&windows[span]);
        fill(&res, &mut ours[..n as usize], false).unwrap();
        assert_eq!(first_diff(&windows, &ours), None, "{f}: the buffers differ");

        let fixed = query(&ours, &[]).unwrap();
        // Short buffers, with GetFileVersionInfoExW and GetFileVersionInfoW.
        // The second takes the resource of a .mui file where there is one,
        // so only what it wrote where and its result are compared.
        // SAFETY: the function's real signature.
        let plain: unsafe extern "system" fn(*const u16, u32, u32, *mut u8) -> i32 = unsafe { crate::host::func("version.dll", "GetFileVersionInfoW") };
        let last = |x: &[u8]| x.iter().rposition(|&c| c != 0xCC).map_or(0, |i| i + 1);
        for len in (0..fixed.value_at() + 60).chain([n as usize / 2, n as usize - 1]) {
            let mut a = vec![0xCCu8; n as usize];
            let mut b = a.clone();
            // SAFETY: as above.
            let ok = unsafe { info_w(NEUTRAL, wide.as_ptr(), 0, len as u32, a.as_mut_ptr()) };
            let mine = fill(&res, &mut b[..len], false);
            assert_eq!(ok == 1, mine.is_ok(), "{f}: {len} bytes");
            assert_eq!(first_diff(&a, &b), None, "{f}: {len} bytes");
            if len < fixed.value_at() + 60 {
                let mut a = vec![0xCCu8; n as usize];
                let mut b = a.clone();
                // SAFETY: as above.
                let ok = unsafe { plain(wide.as_ptr(), 0, len as u32, a.as_mut_ptr()) };
                let mine = fill(&res, &mut b[..len], true);
                assert_eq!((ok == 1, last(&a), &a[..2]), (mine.is_ok(), last(&b), &b[..2]), "{f}: {len} bytes, GetFileVersionInfoW");
            }
        }
        // Queries: the fixed part, the translations, every string of every
        // table, and paths spelled oddly.
        let mut paths: Vec<String> = ["", "\\", "\\\\", "\\VarFileInfo", "\\VarFileInfo\\Translation", "\\varfileinfo\\TRANSLATION\\", "\\StringFileInfo", "\\Nothing", "/VarFileInfo/Translation"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let sfi = query(&ours, &w("\\StringFileInfo")).unwrap();
        let mut at = align4(sfi.key_at + 2 * sfi.key_len + 2) + sfi.value_bytes();
        while let Some(table) = Node::read(&ours, align4(at), sfi.end()) {
            let key = String::from_utf16(&(0..table.key_len).map(|i| u16_at(&ours, table.key_at + 2 * i).unwrap()).collect::<Vec<_>>()).unwrap();
            paths.push(format!("\\StringFileInfo\\{key}"));
            let mut s = align4(table.key_at + 2 * table.key_len + 2) + table.value_bytes();
            while let Some(v) = Node::read(&ours, align4(s), table.end()) {
                let name = String::from_utf16(&(0..v.key_len).map(|i| u16_at(&ours, v.key_at + 2 * i).unwrap()).collect::<Vec<_>>()).unwrap();
                paths.push(format!("\\StringFileInfo\\{key}\\{name}"));
                paths.push(format!("StringFileInfo\\\\{}\\{}\\", key.to_uppercase(), name.to_lowercase()));
                paths.push(format!("\\StringFileInfo\\{key}\\{name}X"));
                s = v.end();
            }
            at = table.end();
        }
        assert!(paths.len() > 12, "{f}: few strings");
        for p in &paths {
            let pw: Vec<u16> = w(p).into_iter().chain([0]).collect();
            let mut v: *const u8 = core::ptr::null();
            let mut len = 0u32;
            let mut buf = windows.clone();
            // SAFETY: a buffer from GetFileVersionInfoW.
            let ok = unsafe { query_w(buf.as_mut_ptr(), pw.as_ptr(), &mut v, &mut len) };
            match query(&ours, &w(p)) {
                Some(node) => {
                    assert_eq!(ok, 1, "{f}: {p}");
                    assert_eq!((v as usize - buf.as_ptr() as usize, len), (node.value_at(), u32::from(node.value_len)), "{f}: {p}");
                    // The ANSI query: text is converted behind the resource.
                    let pa: Vec<u8> = p.bytes().chain([0]).collect();
                    // SAFETY: as above.
                    let ok = unsafe { query_a(buf.as_mut_ptr(), pa.as_ptr(), &mut v, &mut len) };
                    assert_eq!(ok, 1, "{f}: {p}");
                    let want = if node.text && node.value_len > 0 { ansi_place(info_len(&res), true, node.value_at()).0 } else { node.value_at() };
                    assert_eq!(v as usize - buf.as_ptr() as usize, want, "{f}: A {p}");
                    if node.text && node.value_len > 0 {
                        // The same in a copy of the information without the
                        // signature behind it.
                        let root = info_len(&res);
                        let mut bare = vec![0u8; 2 * n as usize];
                        bare[..root].copy_from_slice(&windows[..root]);
                        // SAFETY: a version block with room behind it.
                        let ok = unsafe { query_a(bare.as_mut_ptr(), pa.as_ptr(), &mut v, &mut len) };
                        assert_eq!(ok, 1, "{f}: {p}, no signature");
                        assert_eq!(v as usize - bare.as_ptr() as usize, ansi_place(root, false, node.value_at()).0, "{f}: A {p}, no signature");
                    }
                }
                None => assert_eq!(ok, 0, "{f}: {p}"),
            }
        }
    }
    assert!(files >= 3, "only {files} host files had a version resource to compare");
}

/// What [`make`](super::make::make) makes is found again.
#[test]
fn made() {
    let strings = [("CompanyName", "Some"), ("FileVersion", "10.0.1.2"), ("Empty", "")];
    let b = super::make::make(&super::make::Version { file: [6, 2, 1, 2], product: [10, 0, 3, 4], is_dll: true, strings: &strings });
    assert_eq!(info_len(&b), b.len());
    let root = query(&b, &w("\\")).unwrap();
    let dword = |i: usize| u32::from_le_bytes(b[root.value_at() + 4 * i..][..4].try_into().unwrap());
    assert_eq!((root.value_len, dword(0), dword(2), dword(3)), (52, 0xFEEF_04BD, 0x6_0002, 0x1_0002));
    assert_eq!((dword(4), dword(5), dword(9)), (0xA_0000, 0x3_0004, 2));
    let translation = query(&b, &w("\\VarFileInfo\\Translation")).unwrap();
    assert_eq!(b[translation.value_at()..][..usize::from(translation.value_len)], [0x09, 0x04, 0xB0, 0x04]);
    for (name, value) in strings {
        let n = query(&b, &w(&std::format!("\\StringFileInfo\\040904b0\\{name}"))).unwrap();
        assert!(n.text && usize::from(n.value_len) == value.len() + 1);
        let bytes: Vec<u8> = w(value).into_iter().flat_map(u16::to_le_bytes).collect();
        assert_eq!(b[n.value_at()..][..bytes.len()], bytes);
    }
}
