//! The system's functions the sounds need. (`opos-winapp` has most of
//! them, but it also brings a program's allocator, and winmm.dll has its
//! own.)

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};

type ThreadMain = extern "system" fn(usize) -> u32;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateThread(security: usize, stack: usize, main: ThreadMain, parameter: usize, flags: u32, id: *mut u32) -> usize;
    fn CreateEventW(security: usize, manual: i32, initial: i32, name: *const u16) -> usize;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn CloseHandle(h: usize) -> i32;
    fn GetTickCount64() -> u64;
    fn CreateFileW(name: *const u16, access: u32, share: u32, security: usize, creation: u32, flags: u32, template: usize) -> usize;
    fn GetFileSizeEx(h: usize, size: *mut i64) -> i32;
    fn ReadFile(h: usize, buf: *mut u8, len: u32, read: *mut u32, overlapped: usize) -> i32;
    fn ExpandEnvironmentStringsW(text: *const u16, out: *mut u16, size: u32) -> u32;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegOpenKeyExW(key: usize, path: *const u16, options: u32, access: u32, out: *mut usize) -> u32;
    fn RegCreateKeyExW(key: usize, path: *const u16, reserved: u32, class: usize, options: u32, access: u32, security: usize, out: *mut usize, disposition: *mut u32) -> u32;
    fn RegQueryValueExW(key: usize, name: *const u16, reserved: usize, kind: *mut u32, data: *mut u8, len: *mut u32) -> u32;
    fn RegSetValueExW(key: usize, name: *const u16, reserved: u32, kind: u32, data: *const u8, len: u32) -> u32;
    fn RegDeleteKeyW(key: usize, path: *const u16) -> u32;
    fn RegCloseKey(key: usize) -> u32;
}

const INVALID_HANDLE: usize = usize::MAX;
const GENERIC_READ: u32 = 0x8000_0000;
const FILE_SHARE_READ: u32 = 1;
const OPEN_EXISTING: u32 = 3;

const HKEY_CURRENT_USER: usize = 0x8000_0001;
const KEY_QUERY_VALUE: u32 = 1;
const KEY_SET_VALUE: u32 = 2;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
/// The name of a key's default value.
const DEFAULT_VALUE: [u16; 1] = [0];

/// UTF-16 with its terminating zero.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

// ---------------------------------------------------- threads and files ----

/// Starts a thread that runs `main`; whether it could.
pub fn start_thread(main: ThreadMain) -> bool {
    // SAFETY: `main` takes nothing that could go away; no thread id wanted.
    Handle::new(unsafe { CreateThread(0, 0, main, 0, 0, null_mut()) }).is_some()
}

/// Milliseconds since the system started.
pub fn ticks() -> u64 {
    // SAFETY: a plain call.
    unsafe { GetTickCount64() }
}

/// A handle of ours, closed when dropped.
pub struct Handle(usize);

impl Handle {
    fn new(h: usize) -> Option<Handle> {
        (h != 0 && h != INVALID_HANDLE).then_some(Handle(h))
    }

    /// An event that a wait resets.
    pub fn event() -> Option<Handle> {
        // SAFETY: no name and no attributes.
        Handle::new(unsafe { CreateEventW(0, 0, 0, null()) })
    }

    pub fn raw(&self) -> usize {
        self.0
    }

    /// Waits until it is set, for `ms` at most.
    pub fn wait(&self, ms: u32) {
        // SAFETY: a handle of ours.
        unsafe { WaitForSingleObject(self.0, ms) };
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle of ours, closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// The whole of file `path`, if it can be read and has at most `limit`
/// bytes.
pub fn read(path: &str, limit: usize) -> Option<Vec<u8>> {
    let path = wide(path);
    // SAFETY: a terminated path.
    let file = Handle::new(unsafe { CreateFileW(path.as_ptr(), GENERIC_READ, FILE_SHARE_READ, 0, OPEN_EXISTING, 0, 0) })?;
    let mut size = 0i64;
    // SAFETY: our handle and an out size.
    if unsafe { GetFileSizeEx(file.0, &mut size) } == 0 {
        return None;
    }
    let size = usize::try_from(size).ok().filter(|&s| s <= limit)?;
    let mut data = Vec::new();
    data.try_reserve_exact(size).ok()?;
    data.resize(size, 0);
    let mut done = 0;
    while done < size {
        let rest = &mut data[done..];
        let mut n = 0;
        // SAFETY: our handle, and a buffer of that length.
        if unsafe { ReadFile(file.0, rest.as_mut_ptr(), rest.len() as u32, &mut n, 0) } == 0 {
            return None;
        }
        if n == 0 {
            break;
        }
        done += n as usize;
    }
    data.truncate(done);
    Some(data)
}

// ---------------------------------------------------------- the registry ----

/// An open key below HKEY_CURRENT_USER, closed when dropped.
struct Key(usize);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: a key of ours, closed once.
        unsafe { RegCloseKey(self.0) };
    }
}

/// The default value of a key below HKEY_CURRENT_USER, if it is text;
/// variables in a REG_EXPAND_SZ are replaced.
pub fn text(path: &str) -> Option<String> {
    let path = wide(path);
    let mut key = 0;
    // SAFETY: a terminated path and an out handle.
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_QUERY_VALUE, &mut key) } != 0 {
        return None;
    }
    let key = Key(key);
    let (mut kind, mut len) = (0, 0);
    // SAFETY: a terminated name; asks for the length only.
    if unsafe { RegQueryValueExW(key.0, DEFAULT_VALUE.as_ptr(), 0, &mut kind, null_mut(), &mut len) } != 0 {
        return None;
    }
    // The value need not end in a zero: one more is there.
    let mut data = vec![0u16; (len as usize).div_ceil(2) + 1];
    let mut len = (data.len() * 2 - 2) as u32;
    // SAFETY: a terminated name and a buffer of at least `len` bytes.
    if unsafe { RegQueryValueExW(key.0, DEFAULT_VALUE.as_ptr(), 0, &mut kind, data.as_mut_ptr().cast(), &mut len) } != 0 {
        return None;
    }
    match kind {
        REG_SZ => {}
        REG_EXPAND_SZ => data = expand(data),
        _ => return None,
    }
    let end = data.iter().position(|&c| c == 0).unwrap_or(data.len());
    Some(String::from_utf16_lossy(&data[..end]))
}

/// Replaces the `%NAME%`s in a terminated text.
fn expand(text: Vec<u16>) -> Vec<u16> {
    // SAFETY: a terminated text; asks for the length only.
    let need = unsafe { ExpandEnvironmentStringsW(text.as_ptr(), null_mut(), 0) };
    let mut out = vec![0u16; need as usize];
    // SAFETY: a terminated text and a buffer of `need` units.
    let got = unsafe { ExpandEnvironmentStringsW(text.as_ptr(), out.as_mut_ptr(), need) };
    if got == 0 || got > need { text } else { out }
}

/// Sets the default value of a key below HKEY_CURRENT_USER (REG_SZ),
/// making the key if need be; whether it was set.
pub fn set_text(path: &str, text: &str) -> bool {
    let (path, text) = (wide(path), wide(text));
    let (mut key, mut disposition) = (0, 0);
    // SAFETY: a terminated path and out values.
    if unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, 0, 0, KEY_SET_VALUE, 0, &mut key, &mut disposition) } != 0 {
        return false;
    }
    let key = Key(key);
    // SAFETY: a terminated name and the text's bytes.
    unsafe { RegSetValueExW(key.0, DEFAULT_VALUE.as_ptr(), 0, REG_SZ, text.as_ptr().cast(), (text.len() * 2) as u32) == 0 }
}

/// Deletes a key below HKEY_CURRENT_USER that has no subkeys.
pub fn delete_key(path: &str) {
    let path = wide(path);
    // SAFETY: a terminated path.
    unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, path.as_ptr()) };
}
