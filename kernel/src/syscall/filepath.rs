//! Paths of files as the kernel's queries give them.

use super::SysResult;
use crate::mm::uaccess::{self, write};
use crate::ntstatus::*;
use alloc::string::String;
use alloc::vec::Vec;

/// A UNICODE_STRING followed by its text and a NUL, its buffer pointing
/// after it (ProcessImageFileName*'s layout); needs 16 + 2 (n + 1) bytes,
/// else STATUS_INFO_LENGTH_MISMATCH with the length needed.
pub(super) fn reply_string(buf: u64, len: u32, out_len: u64, text: &str) -> SysResult {
    let units: Vec<u16> = text.encode_utf16().collect();
    let need = 16 + 2 * (units.len() + 1);
    if (len as usize) < need {
        if out_len != 0 {
            write::<u32>(out_len, need as u32)?;
        }
        return Err(INFO_LENGTH_MISMATCH);
    }
    let mut b = alloc::vec![0u8; need];
    let n = (units.len() * 2) as u16;
    b[0..2].copy_from_slice(&n.to_le_bytes());
    b[2..4].copy_from_slice(&(n + 2).to_le_bytes());
    b[8..16].copy_from_slice(&buf.wrapping_add(16).to_le_bytes());
    for (i, u) in units.iter().enumerate() {
        b[16 + 2 * i..18 + 2 * i].copy_from_slice(&u.to_le_bytes());
    }
    uaccess::copy_to_user(buf, &b)?;
    if out_len != 0 {
        write::<u32>(out_len, need as u32)?;
    }
    Ok(SUCCESS)
}

/// A Win32 path `X:\rest` as the kernel's device path
/// (`\Device\HarddiskVolumeN\rest`, N counting drives from A).
pub fn native_path(win32: &str) -> String {
    let b = win32.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        let n = b[0].to_ascii_uppercase() - b'A' + 1;
        alloc::format!("\\Device\\HarddiskVolume{n}{}", &win32[2..])
    } else {
        String::from(win32)
    }
}
