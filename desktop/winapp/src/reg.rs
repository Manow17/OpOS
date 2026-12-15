//! Registry keys and their DWORD and string values.

use crate::sys::*;

pub const HKEY_CURRENT_USER: usize = 0x8000_0001;
pub const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
const KEY_READ: u32 = 0x2_0019;
const KEY_ALL_ACCESS: u32 = 0xF_003F;
const REG_SZ: u32 = 1;
const REG_DWORD: u32 = 4;
const REG_MULTI_SZ: u32 = 7;

/// An open registry key, closed when dropped.
pub struct Key(usize);

impl Key {
    /// Opens `path` under `root` to read it.
    pub fn open(root: usize, path: &str) -> Option<Key> {
        let p = wide(path);
        let mut k = 0usize;
        // SAFETY: a terminated path and an out handle.
        let s = unsafe { RegOpenKeyExW(root, p.as_ptr(), 0, KEY_READ, &mut k) };
        (s == 0).then_some(Key(k))
    }

    /// Opens `path` under `root` to change it, making it (and the keys
    /// above it) if need be.
    pub fn create(root: usize, path: &str) -> Option<Key> {
        let p = wide(path);
        let mut k = 0usize;
        let mut disposition = 0u32;
        // SAFETY: a terminated path and out values.
        let s = unsafe { RegCreateKeyExW(root, p.as_ptr(), 0, 0, 0, KEY_ALL_ACCESS, 0, &mut k, &mut disposition) };
        (s == 0).then_some(Key(k))
    }

    /// A REG_DWORD value.
    pub fn dword(&self, name: &str) -> Option<u32> {
        let n = wide(name);
        let mut v = 0u32;
        let (mut kind, mut len) = (0u32, 4u32);
        // SAFETY: a terminated name, 4 bytes for the value.
        let s = unsafe { RegQueryValueExW(self.0, n.as_ptr(), 0, &mut kind, (&raw mut v).cast(), &mut len) };
        (s == 0 && kind == REG_DWORD && len == 4).then_some(v)
    }

    /// Sets a REG_DWORD value; whether it was set.
    pub fn set_dword(&self, name: &str, v: u32) -> bool {
        let n = wide(name);
        // SAFETY: a terminated name, 4 bytes of data.
        unsafe { RegSetValueExW(self.0, n.as_ptr(), 0, REG_DWORD, (&raw const v).cast(), 4) == 0 }
    }

    /// A REG_SZ or REG_MULTI_SZ value: its strings.
    pub fn strings(&self, name: &str) -> Option<alloc::vec::Vec<alloc::string::String>> {
        let n = wide(name);
        let (mut kind, mut len) = (0u32, 0u32);
        // SAFETY: a terminated name; sizing only.
        if unsafe { RegQueryValueExW(self.0, n.as_ptr(), 0, &mut kind, core::ptr::null_mut(), &mut len) } != 0 || !matches!(kind, REG_SZ | REG_MULTI_SZ) {
            return None;
        }
        let mut buf = alloc::vec![0u16; (len as usize).div_ceil(2) + 1];
        let mut got = (buf.len() * 2) as u32;
        // SAFETY: a buffer of `got` bytes.
        if unsafe { RegQueryValueExW(self.0, n.as_ptr(), 0, &mut kind, buf.as_mut_ptr().cast(), &mut got) } != 0 {
            return None;
        }
        buf.truncate(got as usize / 2);
        Some(buf.split(|&c| c == 0).filter(|s| !s.is_empty()).map(alloc::string::String::from_utf16_lossy).collect())
    }

    /// Sets a REG_SZ value; whether it was set.
    pub fn set_sz(&self, name: &str, v: &str) -> bool {
        let d = wide(v);
        self.set(name, REG_SZ, &d)
    }

    /// Sets a REG_MULTI_SZ value (each string, then an empty one); whether
    /// it was set.
    pub fn set_multi_sz(&self, name: &str, v: &[&str]) -> bool {
        let mut d: alloc::vec::Vec<u16> = alloc::vec::Vec::new();
        for s in v {
            d.extend(s.encode_utf16());
            d.push(0);
        }
        d.push(0);
        self.set(name, REG_MULTI_SZ, &d)
    }

    fn set(&self, name: &str, kind: u32, d: &[u16]) -> bool {
        let n = wide(name);
        // SAFETY: a terminated name and the value's bytes.
        unsafe { RegSetValueExW(self.0, n.as_ptr(), 0, kind, d.as_ptr().cast(), (d.len() * 2) as u32) == 0 }
    }

    /// Saves the key's hive now (RegFlushKey); whether it was saved.
    pub fn flush(&self) -> bool {
        // SAFETY: a key of ours.
        unsafe { RegFlushKey(self.0) == 0 }
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: a key of ours.
        unsafe { RegCloseKey(self.0) };
    }
}
