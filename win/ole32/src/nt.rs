//! What ole32 calls in kernel32, and the registry through advapi32, which
//! is loaded when a class is first looked up.

use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null_mut;
use opos_com::E_FAIL;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetProcessHeap() -> usize;
    pub fn HeapReAlloc(heap: usize, flags: u32, p: *mut c_void, size: usize) -> *mut c_void;
    pub fn TlsAlloc() -> u32;
    pub fn TlsGetValue2(index: u32) -> usize;
    pub fn TlsSetValue(index: u32, value: usize) -> i32;
    fn GetLastError() -> u32;
    fn LoadLibraryW(name: *const u16) -> usize;
    fn GetProcAddress(module: usize, name: *const u8) -> usize;
}

/// RegGetValueW.
type GetValue = unsafe extern "system" fn(key: usize, subkey: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut c_void, bytes: *mut u32) -> u32;

/// HKEY_CURRENT_USER and HKEY_LOCAL_MACHINE (LONGs made handles), whose
/// `Software\Classes` Windows shows as one in HKEY_CLASSES_ROOT, the user's
/// first. OpOS's HKEY_CLASSES_ROOT is the machine's alone.
const ROOTS: [usize; 2] = [0x8000_0001_u32 as i32 as usize, 0x8000_0002_u32 as i32 as usize];
/// RRF_RT_REG_SZ: only a string; a REG_EXPAND_SZ comes expanded.
const RRF_RT_REG_SZ: u32 = 2;

/// Text as NUL-terminated UTF-16.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The module `name` (NUL-terminated), loaded; or the loader's error as an
/// HRESULT.
pub fn load(name: &[u16]) -> Result<usize, i32> {
    debug_assert!(name.last() == Some(&0));
    // SAFETY: a NUL-terminated name.
    unsafe {
        match LoadLibraryW(name.as_ptr()) {
            0 => Err(from_win32(GetLastError())),
            module => Ok(module),
        }
    }
}

/// The address of a module's export (0: it has none of that name).
pub fn export(module: usize, name: &core::ffi::CStr) -> usize {
    // SAFETY: a loaded module and a NUL-terminated name.
    unsafe { GetProcAddress(module, name.as_ptr().cast()) }
}

/// HRESULT_FROM_WIN32 (E_FAIL for an error that was never set).
fn from_win32(error: u32) -> i32 {
    if error == 0 { E_FAIL } else { (0x8007_0000 | error & 0xFFFF) as i32 }
}

/// The default value of `Software\Classes\key`, the user's or else the
/// machine's, when it is a string: NUL-terminated, its environment
/// variables filled in.
pub fn class_value(key: &str) -> Option<Vec<u16>> {
    let get = export(load(&wide("advapi32.dll")).ok()?, c"RegGetValueW");
    if get == 0 {
        return None;
    }
    // SAFETY: advapi32's function of that name has this type.
    let get: GetValue = unsafe { core::mem::transmute(get) };
    let key = wide(&alloc::format!("Software\\Classes\\{key}"));
    let mut value = alloc::vec![0u16; 1024]; // longer than any path LoadLibrary takes here
    let found = ROOTS.iter().any(|&root| {
        let mut bytes = 2 * value.len() as u32;
        // SAFETY: a NUL-terminated key and a buffer of `bytes` bytes.
        let error = unsafe { get(root, key.as_ptr(), core::ptr::null(), RRF_RT_REG_SZ, null_mut(), value.as_mut_ptr().cast(), &mut bytes) };
        error == 0 && value[0] != 0
    });
    found.then_some(value)
}
