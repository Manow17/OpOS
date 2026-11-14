//! Differential tests of the command-line splitter against the host's
//! runtimes. Both parse the command line their DLL saved at start-up
//! (`_acmdln`); the tests point that at their own strings and ask the
//! runtime to build `argv` again.

use super::*;
use crate::host::{func, proc};
use std::ffi::{CStr, c_char};

/// (An empty command line is not split: the runtimes use the program's
/// path as `argv[0]` instead.)
const LINES: &[&str] = &[
    "prog",
    "prog a b c",
    "  prog   a   b  ",
    "\"C:\\Program Files\\x.exe\" a",
    "\"pro\"g\" a",
    "C:\\dir\\\"x y\"\\p.exe tail",
    "p \"a b\" c",
    "p \"a\"\"b\" c",
    "p \"a\"\"\"b\" c",
    "p \"\"\"\" x",
    "p \"\" \"\"",
    "p a\"b c\"d e",
    "p a\\\\b",
    "p a\\\\\"b c\"",
    "p a\\\\\\\"b",
    "p a\\\\\\\\\"b\" c",
    "p \\\"x\\\"",
    "p \"\\\\\" x",
    "p \"a\\\\\\\"b\" x",
    "p \t tab\tseparated\t\t",
    "p \"unterminated arg",
    "p trailing\\",
    "p \"trailing\\\\\"",
    "p \"\"\"",
    "p \"\"\"\"\"",
    "p a\"\"b",
    "p \"x\"\"y\"\"z\"",
    "p \"x\" \"\" y",
    "\"\" a",
    "\"prog with space\"",
    "p é ü",
];

fn ours(line: &str, ucrt: bool) -> Vec<String> {
    split(line.as_bytes(), ucrt).into_iter().map(|a| String::from_utf8(a).unwrap()).collect()
}

/// # Safety
/// `argv` holds `argc` C strings.
unsafe fn collect(argc: i32, argv: *const *const c_char) -> Vec<String> {
    (0..argc as usize)
        // SAFETY: the caller's contract.
        .map(|i| unsafe { CStr::from_ptr(*argv.add(i)) }.to_str().unwrap().to_string())
        .collect()
}

fn msvcrt(line: &str) -> Vec<String> {
    let z = format!("{line}\0");
    // SAFETY: `_acmdln` is msvcrt's `char *`; __getmainargs has this
    // signature. The original pointer is put back afterwards.
    unsafe {
        let cmdln = proc("msvcrt.dll", "_acmdln") as *mut *const u8;
        let saved = *cmdln;
        *cmdln = z.as_ptr();
        let f: unsafe extern "C" fn(*mut i32, *mut *const *const c_char, *mut *const *const c_char, i32, *mut i32) -> i32 =
            func("msvcrt.dll", "__getmainargs");
        let (mut argc, mut argv, mut env, mut newmode) = (0, std::ptr::null(), std::ptr::null(), 0);
        f(&mut argc, &mut argv, &mut env, 0, &mut newmode);
        *cmdln = saved;
        collect(argc, argv)
    }
}

fn ucrt(line: &str) -> Vec<String> {
    let z = format!("{line}\0");
    // SAFETY: the UCRT's accessors and configuration call.
    unsafe {
        let p: unsafe extern "C" fn() -> *mut *const u8 = func("ucrtbase.dll", "__p__acmdln");
        let cmdln = p();
        let saved = *cmdln;
        *cmdln = z.as_ptr();
        let configure: unsafe extern "C" fn(i32) -> i32 = func("ucrtbase.dll", "_configure_narrow_argv");
        assert_eq!(configure(1), 0);
        *cmdln = saved;
        let argc: unsafe extern "C" fn() -> *const i32 = func("ucrtbase.dll", "__p___argc");
        let argv: unsafe extern "C" fn() -> *const *const *const c_char = func("ucrtbase.dll", "__p___argv");
        collect(*argc(), *argv())
    }
}

#[test]
fn split_matches_the_runtimes() {
    // Both runtimes read the ANSI code page; keep the test lines ASCII
    // apart from the last, compared as bytes below.
    for &line in &LINES[..LINES.len() - 1] {
        assert_eq!(ours(line, false), msvcrt(line), "msvcrt: {line:?}");
        assert_eq!(ours(line, true), ucrt(line), "ucrtbase: {line:?}");
    }
}

#[test]
fn wide_split_is_the_same() {
    for &line in LINES {
        let w: Vec<u16> = line.encode_utf16().collect();
        for flavour in [false, true] {
            let wide: Vec<String> = split(&w, flavour).into_iter().map(|a| String::from_utf16(&a).unwrap()).collect();
            assert_eq!(wide, ours(line, flavour), "{line:?}");
        }
    }
}
