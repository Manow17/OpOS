//! Registry keys and their DWORD values.

use crate::sys::*;

pub const HKEY_CURRENT_USER: usize = 0x8000_0001;
const KEY_READ: u32 = 0x2_0019;
const KEY_ALL_ACCESS: u32 = 0xF_003F;
const REG_DWORD: u32 = 4;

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
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: a key of ours.
        unsafe { RegCloseKey(self.0) };
    }
}
