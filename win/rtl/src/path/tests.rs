//! Paths against both runtimes of the host.

use super::{Parts, join, split};
use crate::host;
use std::vec::Vec;

const PATHS: &[&str] = &[
    "c:\\a\\b.txt", "c:b.txt", "\\a\\b", "a/b\\c.d.e", ".x", "a.b\\c", "c:", "", "\\\\srv\\sh\\f.t", "x:y:z", "dir\\", "..", "file.", ":", "::",
    "a", ".", "c:\\", "a\\.b\\c", "/", "c:.", "\\.x",
];

const RUNTIMES: [&str; 2] = ["ucrtbase.dll", "msvcrt.dll"];

fn text(buf: &[u16]) -> Vec<u16> {
    buf.iter().copied().take_while(|&c| c != 0).collect()
}

fn with_end(s: &[u16]) -> Vec<u16> {
    s.iter().copied().chain([0]).collect()
}

#[test]
fn split_as_the_host() {
    type Split = unsafe extern "C" fn(*const u16, *mut u16, *mut u16, *mut u16, *mut u16);
    for dll in RUNTIMES {
        // SAFETY: the function's signature.
        let host: Split = unsafe { host::func(dll, "_wsplitpath") };
        for path in PATHS {
            let path: Vec<u16> = path.encode_utf16().collect();
            let mut out = [[0u16; 260]; 4];
            let [drive, dir, name, ext] = &mut out;
            // SAFETY: a string and buffers of the documented sizes.
            unsafe { host(with_end(&path).as_ptr(), drive.as_mut_ptr(), dir.as_mut_ptr(), name.as_mut_ptr(), ext.as_mut_ptr()) };
            let parts = split(&path);
            assert_eq!([parts.drive, parts.dir, parts.name, parts.ext], [&text(drive)[..], &text(dir), &text(name), &text(ext)], "{dll} {path:?}");
        }
    }
}

#[test]
fn join_as_the_host() {
    type Make = unsafe extern "C" fn(*mut u16, *const u16, *const u16, *const u16, *const u16);
    let wide = |s: &str| s.encode_utf16().collect::<Vec<_>>();
    for dll in RUNTIMES {
        // SAFETY: the function's signature.
        let host: Make = unsafe { host::func(dll, "_wmakepath") };
        for drive in ["", "c", "c:", "cd"] {
            for dir in ["", "a", "a\\", "a/", "\\", "a\\b"] {
                for name in ["", "f", "f."] {
                    for ext in ["", "x", ".x", "."] {
                        let [drive, dir, name, ext] = [drive, dir, name, ext].map(wide);
                        let mut out = [0u16; 260];
                        // SAFETY: strings and a buffer of _MAX_PATH.
                        unsafe { host(out.as_mut_ptr(), with_end(&drive).as_ptr(), with_end(&dir).as_ptr(), with_end(&name).as_ptr(), with_end(&ext).as_ptr()) };
                        let ours = join(&Parts { drive: &drive, dir: &dir, name: &name, ext: &ext });
                        assert_eq!(ours, text(&out), "{dll}");
                    }
                }
            }
        }
    }
}
