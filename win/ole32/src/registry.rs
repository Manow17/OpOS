//! Reading what the registry says about classes: the keys below
//! `Software\Classes`, the user's and the machine's. (Windows shows both as
//! one in HKEY_CLASSES_ROOT; OpOS's has the machine's alone.)

use crate::names::guid_text;
use crate::sys::*;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};
use opos_com::Guid;

pub const USER: usize = 0xFFFF_FFFF_8000_0001;
pub const MACHINE: usize = 0xFFFF_FFFF_8000_0002;
/// The user's classes come before the machine's.
pub const ROOTS: [usize; 2] = [USER, MACHINE];

pub const KEY_READ: u32 = 0x2_0019;
const RRF_RT_REG_SZ: u32 = 2;
const RRF_NOEXPAND: u32 = 0x1000_0000;
pub const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_MORE_DATA: u32 = 234;

/// `branch\{id}` and `below`: a class's or an interface's key, for
/// [`path`].
pub fn key(branch: &str, id: &Guid, below: &str) -> Vec<u16> {
    let id = guid_text(id);
    branch.encode_utf16().chain([u16::from(b'\\')]).chain(id[..38].iter().copied()).chain(below.encode_utf16()).collect()
}

/// The path of `key` below a root, NUL-terminated.
pub fn path(key: &[u16]) -> Vec<u16> {
    "Software\\Classes\\".encode_utf16().chain(key.iter().copied()).chain([0]).collect()
}

/// The text value `name` (empty: the default value) of `key` below `root`,
/// without its NUL. A REG_EXPAND_SZ counts only with `expand`, which fills
/// in its variables. None: there is no such key; Err: the error of a value
/// that is missing or no text.
pub fn value(root: usize, key: &[u16], name: &str, expand: bool) -> Option<Result<Vec<u16>, u32>> {
    let mut opened = 0;
    // SAFETY: a NUL-terminated name and a place for the key.
    if unsafe { RegOpenKeyExW(root, path(key).as_ptr(), 0, KEY_READ, &mut opened) } != 0 {
        return None;
    }
    let name = wide_z(name);
    let flags = RRF_RT_REG_SZ | if expand { 0 } else { RRF_NOEXPAND };
    let mut text = alloc::vec![0u16; 300];
    let found = loop {
        let mut size = size_of_val(&text[..]) as u32;
        // SAFETY: a buffer of `size` bytes; the text in it ends with a NUL.
        match unsafe { RegGetValueW(opened, null(), name.as_ptr(), flags, null_mut(), text.as_mut_ptr().cast(), &mut size) } {
            0 => {
                text.truncate(text.iter().position(|&c| c == 0).unwrap_or(text.len()));
                break Ok(text);
            }
            ERROR_MORE_DATA => text = alloc::vec![0; (size as usize / 2 + 1).max(2 * text.len())],
            e => break Err(e),
        }
    };
    // SAFETY: opened above.
    unsafe { RegCloseKey(opened) };
    Some(found)
}

/// The default value of `key`, the user's or else the machine's (the first
/// root that has the key counts), as [`value`] gives it.
pub fn default(key: &[u16], expand: bool) -> Option<Result<Vec<u16>, u32>> {
    ROOTS.into_iter().find_map(|root| value(root, key, "", expand))
}
