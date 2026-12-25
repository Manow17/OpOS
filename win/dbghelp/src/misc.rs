//! What is left: directories, patterns, the version; and what OpOS does not
//! have, dumps and source lines, whose functions fail.

use crate::session::with;
use crate::sys::{self, ERROR_INVALID_ADDRESS, set_error, status};
use crate::text::fits;
use core::ffi::c_void;
use opos_shelltext::{Unit, ended};

/// OpOS writes no dumps: FALSE and, as Windows does it here, an HRESULT as
/// the last error.
#[unsafe(no_mangle)]
pub extern "system" fn MiniDumpWriteDump(
    _process: usize,
    _id: u32,
    _file: usize,
    _kind: u32,
    _exception: *const c_void,
    _streams: *const c_void,
    _callback: *const c_void,
) -> i32 {
    const E_NOTIMPL: u32 = 0x8000_4001;
    set_error(E_NOTIMPL);
    0
}

/// Lines stand in PDB files, which OpOS does not read.
fn no_line(process: usize, address: u64) -> i32 {
    status(with(process, |s| s.module_of(address).map(|_| ())).and(Err(ERROR_INVALID_ADDRESS)))
}

#[unsafe(no_mangle)]
pub extern "system" fn SymGetLineFromAddr64(process: usize, address: u64, _beyond: *mut u32, _to: *mut c_void) -> i32 {
    no_line(process, address)
}

#[unsafe(no_mangle)]
pub extern "system" fn SymGetLineFromAddrW64(process: usize, address: u64, _beyond: *mut u32, _to: *mut c_void) -> i32 {
    no_line(process, address)
}

/// Makes every directory of a path up to its last backslash.
///
/// # Safety
/// `path` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MakeSureDirectoryPathExists(path: *const u8) -> i32 {
    // SAFETY: the caller's word.
    let path = unsafe { Unit::read(path) };
    let backslash = u16::from(b'\\');
    let mut made = 1;
    // What `C:\` begins with is there; so are directories made before, and
    // only the last one says whether it worked.
    for (i, _) in path.iter().enumerate().filter(|&(i, &c)| c == backslash && i > 0 && path[i - 1] != u16::from(b':')) {
        const ERROR_ALREADY_EXISTS: u32 = 183;
        // SAFETY: a NUL-terminated path.
        made = unsafe { sys::CreateDirectoryW(ended(&path[..i]).as_ptr(), 0) };
        // SAFETY: a plain call.
        if made == 0 && unsafe { sys::GetLastError() } == ERROR_ALREADY_EXISTS {
            made = 1;
        }
    }
    made
}

/// Whether a name fits a pattern with `*` and `?`.
///
/// # Safety
/// Both are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymMatchStringA(name: *const u8, pattern: *const u8, exact: i32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { matched(name, pattern, exact) }
}

/// # Safety
/// As [`SymMatchStringA`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymMatchString(name: *const u8, pattern: *const u8, exact: i32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { matched(name, pattern, exact) }
}

/// # Safety
/// As [`SymMatchStringA`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymMatchStringW(name: *const u16, pattern: *const u16, exact: i32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { matched(name, pattern, exact) }
}

/// # Safety
/// Both are null or NUL-terminated.
unsafe fn matched<T: Unit>(name: *const T, pattern: *const T, exact: i32) -> i32 {
    // SAFETY: the caller's word.
    let (name, pattern) = unsafe { (T::read(name), T::read(pattern)) };
    i32::from(fits(&name, &pattern, exact != 0))
}

/// API_VERSION: 4.0.5, as in Windows 10 and 11.
static VERSION: [u16; 4] = [4, 0, 5, 0];

#[unsafe(no_mangle)]
pub extern "system" fn ImagehlpApiVersion() -> *const [u16; 4] {
    &VERSION
}
