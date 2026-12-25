//! The version of the system's own files.
//!
//! OpOS's DLLs and programs carry no version resource. For those that the
//! kernel serves as `C:\Windows\System32\X` from memory, one is made here: the
//! Windows version that OpOS reports, and OpOS as company and product. A file
//! that a program puts there itself is on the disk, and answers for itself.
//!
//! Measured on Windows 11 (k32sysfile.c, k32man10.c, k32man81.c): the file's
//! version of a system file whose path the program gives has the major and
//! minor number that GetVersion tells it, 6.2 if its manifest does not name a
//! newer system; 10.0 is the version of the product, in the strings, and of a
//! file that is only found by searching.

use crate::{CloseHandle, SearchPathW};
use alloc::string::String;
use alloc::vec::Vec;
use opos_rtl::verinfo::make::{Version, make};
use opos_winabi::peb as P;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetFullPathNameW(name: *const u16, size: u32, out: *mut u16, part: *mut *mut u16) -> u32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, security: usize, creation: u32, flags: u32, template: usize) -> usize;
    fn GetVersion() -> u32;
    fn GetFileInformationByHandle(file: usize, out: *mut FileInformation) -> i32;
}

/// BY_HANDLE_FILE_INFORMATION.
#[repr(C)]
#[derive(Default)]
struct FileInformation {
    attributes: u32,
    times: [u32; 6],
    volume_serial: u32,
    size: [u32; 2],
    links: u32,
    index: [u32; 2],
}

/// The path, with its NUL, that `ask` writes to the buffer it is given.
fn path_from(ask: impl FnOnce(u32, *mut u16) -> u32) -> Option<Vec<u16>> {
    let mut path = alloc::vec![0u16; 260];
    let n = ask(path.len() as u32, path.as_mut_ptr()) as usize;
    (n != 0 && n < path.len()).then(|| {
        path.truncate(n + 1);
        path
    })
}

/// Whether `name` is the path of `file`, not only a name to search for.
fn is_path_of(name: *const u16, file: &[u16]) -> bool {
    // SAFETY: a NUL-terminated name and a buffer of the size stated.
    let full = path_from(|size, out| unsafe { GetFullPathNameW(name, size, out, core::ptr::null_mut()) });
    full.is_some_and(|full| String::from_utf16_lossy(&full).eq_ignore_ascii_case(&String::from_utf16_lossy(file)))
}

/// Whether the file is one of the system's: they are on a volume of their own,
/// the only one without a serial number.
fn is_system(path: &[u16]) -> bool {
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    let mut info = FileInformation::default();
    // SAFETY: a NUL-terminated path, and an out structure.
    unsafe {
        let file = CreateFileW(path.as_ptr(), 0, SHARE_ALL, 0, OPEN_EXISTING, 0, 0);
        if file == usize::MAX {
            return false;
        }
        let told = GetFileInformationByHandle(file, &mut info) != 0;
        CloseHandle(file);
        told && info.volume_serial == 0
    }
}

/// The version resource of file `name` (NUL-terminated) if it is the system's.
pub fn resource(name: *const u16) -> Option<Vec<u8>> {
    // SAFETY: a NUL-terminated name and a buffer of the size stated.
    let path = path_from(|size, out| unsafe { SearchPathW(core::ptr::null(), name, core::ptr::null(), size, out, core::ptr::null_mut()) });
    let path = path.filter(|p| is_system(p))?;
    let start = path.iter().rposition(|&c| c == u16::from(b'\\')).map_or(0, |i| i + 1);
    let file = String::from_utf16_lossy(&path[start..path.len() - 1]);
    let is_dll = file.len() >= 4 && file.as_bytes()[file.len() - 4..].eq_ignore_ascii_case(b".dll");
    let product = [P::OS_MAJOR as u16, P::OS_MINOR as u16, P::OS_BUILD, 0];
    // SAFETY: it asks for nothing.
    let told = unsafe { GetVersion() }.to_le_bytes();
    let version = if is_path_of(name, &path) { [told[0].into(), told[1].into(), P::OS_BUILD, 0] } else { product };
    let text = alloc::format!("{}.{}.{}.{}", product[0], product[1], product[2], product[3]);
    let strings = [
        ("CompanyName", "OpOS"),
        ("FileDescription", if is_dll { "OpOS system library" } else { "OpOS system program" }),
        ("FileVersion", text.as_str()),
        ("OriginalFilename", file.as_str()),
        ("ProductName", "OpOS"),
        ("ProductVersion", text.as_str()),
    ];
    Some(make(&Version { file: version, product, is_dll, strings: &strings }))
}
