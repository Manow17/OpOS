//! Paths against the host's ntdll.

use super::{device, file_part, full, kind, nt};
use crate::host::func;
use std::string::String;
use std::vec::Vec;

/// What the paths tested are made of.
const PARTS: [&str; 15] = ["\\", "/", ".", "..", "...", " ", "a", "b.", "c. ", "nul", "NUL.x", "C:", "com1", "?", "conin$:"];

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Every path of up to four parts.
fn paths() -> Vec<String> {
    let mut all = std::vec![String::new()];
    let mut from = 0;
    for _ in 0..4 {
        let end = all.len();
        for i in from..end {
            for part in PARTS {
                let path = std::format!("{}{part}", all[i]);
                all.push(path);
            }
        }
        from = end;
    }
    all
}

#[test]
fn as_the_host() {
    type Number = unsafe extern "system" fn(*const u16) -> u32;
    type Full = unsafe extern "system" fn(*const u16, u32, *mut u16, *mut *const u16) -> u32;
    // SAFETY: the functions' signatures.
    let (form, dos_device, full_name): (Number, Number, Full) = unsafe {
        (
            func("ntdll.dll", "RtlDetermineDosPathNameType_U"),
            func("ntdll.dll", "RtlIsDosDeviceName_U"),
            func("ntdll.dll", "RtlGetFullPathName_U"),
        )
    };
    let cwd = wide(&std::format!("{}\\", std::env::current_dir().unwrap().to_str().unwrap()));
    let mut wrong = Vec::new();
    for path in paths() {
        let p = wide(&path);
        let z = [&p[..], &[0]].concat();
        let mut b = [0u16; 1024];
        let mut part = core::ptr::null();
        // SAFETY: a NUL-terminated path, and room for the answers.
        let host = unsafe {
            let n = full_name(z.as_ptr(), 2048, b.as_mut_ptr(), &mut part) as usize / 2;
            let part = (!part.is_null()).then(|| (part as usize - b.as_ptr() as usize) / 2);
            (form(z.as_ptr()), dos_device(z.as_ptr()), b[..n].to_vec(), part)
        };
        let name = device(&p);
        let whole = full(&p, &cwd);
        let part = if name.is_some() { None } else { file_part(&whole) };
        let ours = (kind(&p) as u32, name.map_or(0, |n| ((n.start * 2) << 16 | (n.len() * 2)) as u32), whole, part);
        if ours != host {
            wrong.push(std::format!("{path:?}: {:?} {:?}, the host {:?} {:?}", (ours.0, ours.1, ours.3), String::from_utf16_lossy(&ours.2), (host.0, host.1, host.3), String::from_utf16_lossy(&host.2)));
        }
    }
    assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong[..wrong.len().min(40)].join("\n"));
}

#[test]
fn nt_paths() {
    let nt = |p: &str| nt(&wide(p), &wide("C:\\Windows\\")).map(|(path, last)| (String::from_utf16(&path).unwrap(), last));
    let is = |p: &str, last| Some((String::from(p), last));
    assert_eq!(nt("a"), is("\\??\\C:\\Windows\\a", 1));
    assert_eq!(nt("C:\\"), is("\\??\\C:\\", 0));
    assert_eq!(nt("\\\\s\\h\\file"), is("\\??\\UNC\\s\\h\\file", 4));
    assert_eq!(nt("\\\\?\\C:\\a\\..\\b"), is("\\??\\C:\\a\\..\\b", 1));
    assert_eq!(nt("\\??\\C:\\a"), is("\\??\\C:\\a", 1));
    assert_eq!(nt("NUL"), is("\\??\\NUL", 0));
    assert_eq!(nt("\\\\.\\COM1"), is("\\??\\COM1", 4));
    assert_eq!(nt("C:\\a\\nul"), None);
    assert_eq!(nt(" "), None);
}
