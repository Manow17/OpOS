//! The initial RAM disk: boot programs packed by `xtask` (see
//! xtask/src/initrd.rs for the format). It stays mapped for the kernel's
//! lifetime and serves as the only "file system" until Phase 3.

use crate::mm::HHDM;
use crate::sync::RacyCell;
use alloc::vec::Vec;

pub struct File {
    pub name: &'static str,
    pub data: &'static [u8],
}

static FILES: RacyCell<Vec<File>> = RacyCell::new(Vec::new());

/// Parses the initrd at `phys`. Returns the number of files.
pub fn init(phys: u64, size: u64) -> Result<usize, &'static str> {
    if phys == 0 || size == 0 {
        return Ok(0);
    }
    // SAFETY: the loader placed the initrd in RAM that is never reclaimed.
    let img: &'static [u8] = unsafe { core::slice::from_raw_parts((HHDM + phys) as *const u8, size as usize) };
    if img.len() < 16 || &img[..8] != b"OPOSINIT" || img[8..12] != 1u32.to_le_bytes() {
        return Err("bad initrd header");
    }
    let count = u32::from_le_bytes(img[12..16].try_into().unwrap()) as usize;
    if count > 1024 || 16 + count * 64 > img.len() {
        return Err("bad initrd file count");
    }
    let mut files = Vec::with_capacity(count);
    for i in 0..count {
        let e = &img[16 + i * 64..16 + (i + 1) * 64];
        let name_len = e[..48].iter().position(|&b| b == 0).unwrap_or(48);
        let name = core::str::from_utf8(&e[..name_len]).map_err(|_| "bad initrd file name")?;
        let offset = u64::from_le_bytes(e[48..56].try_into().unwrap()) as usize;
        let len = u64::from_le_bytes(e[56..64].try_into().unwrap()) as usize;
        let end = offset.checked_add(len).ok_or("bad initrd entry")?;
        if end > img.len() {
            return Err("initrd entry out of bounds");
        }
        files.push(File { name, data: &img[offset..end] });
    }
    // SAFETY: single-threaded boot.
    unsafe { *FILES.get() = files };
    Ok(count)
}

pub fn files() -> &'static [File] {
    // SAFETY: written once during boot.
    unsafe { &*FILES.get() }
}

/// Finds a file by name (ASCII case-insensitive).
pub fn find(name: &str) -> Option<&'static File> {
    files().iter().find(|f| f.name.eq_ignore_ascii_case(name))
}
