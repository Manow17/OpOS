//! Whether a file has a signature, by its first bytes: a program has a
//! place for one in its headers.

/// What stands in a file.
pub enum Signature {
    /// It cannot be read.
    Unreadable,
    /// A file that is not of a kind that is signed.
    Unknown,
    /// A program without one.
    None,
    /// A program with one, or a file that may have one inside.
    Some,
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateFileW(path: *const u16, access: u32, share: u32, security: usize, how: u32, flags: u32, template: usize) -> usize;
    fn SetFilePointerEx(file: usize, to: i64, new: *mut i64, from: u32) -> i32;
    fn ReadFile(file: usize, to: *mut u8, size: u32, read: *mut u32, overlapped: usize) -> i32;
    fn CloseHandle(handle: usize) -> i32;
}

const INVALID_HANDLE_VALUE: usize = usize::MAX;
const FILE_BEGIN: u32 = 0;

/// Reads `N` bytes at a place; what lies behind the end is 0.
fn at<const N: usize>(file: usize, place: i64) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    let mut read = 0;
    // SAFETY: a buffer of the size told.
    let ok = unsafe {
        SetFilePointerEx(file, place, core::ptr::null_mut(), FILE_BEGIN) != 0
            && ReadFile(file, bytes.as_mut_ptr(), N as u32, &mut read, 0) != 0
    };
    ok.then_some(bytes)
}

fn word(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn long(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// What stands in an open file, from its start.
fn look(file: usize) -> Option<Signature> {
    /// Cabinets, and the compound files that installers are: whether these
    /// are signed is not looked into, so they may be.
    const MAY_BE: [[u8; 4]; 2] = [*b"MSCF", [0xD0, 0xCF, 0x11, 0xE0]];
    /// Where e_lfanew stands.
    const HEADERS: usize = 60;
    /// The optional header, after the signature and the file header.
    const OPTIONAL: usize = 24;
    /// Of the data directories, the one with the signatures.
    const SECURITY: usize = 4;
    let start: [u8; 64] = at(file, 0)?;
    if MAY_BE.iter().any(|m| start.starts_with(m)) {
        return Some(Signature::Some);
    }
    if !start.starts_with(b"MZ") {
        return Some(Signature::Unknown);
    }
    let headers: [u8; 256] = at(file, long(&start, HEADERS).into())?;
    if !headers.starts_with(b"PE\0\0") {
        return Some(Signature::Unknown);
    }
    let directories = OPTIONAL
        + match word(&headers, OPTIONAL) {
            0x10B => 96,
            0x20B => 112,
            _ => return Some(Signature::Unknown),
        };
    let count = long(&headers, directories - 4) as usize;
    let entry = directories + 8 * SECURITY;
    let there = count > SECURITY && (long(&headers, entry) != 0 || long(&headers, entry + 4) != 0);
    Some(if there { Signature::Some } else { Signature::None })
}

/// What stands in the file with this handle, or else with this name.
///
/// # Safety
/// `path` is null or a string with a NUL, `handle` a file's or none.
pub unsafe fn signature(path: *const u16, handle: usize) -> Signature {
    const GENERIC_READ: u32 = 0x8000_0000;
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    let theirs = handle != 0 && handle != INVALID_HANDLE_VALUE;
    if !theirs && path.is_null() {
        return Signature::Unreadable;
    }
    // SAFETY: the caller's string or handle; a handle opened here is closed.
    unsafe {
        let file = if theirs { handle } else { CreateFileW(path, GENERIC_READ, SHARE_ALL, 0, OPEN_EXISTING, 0, 0) };
        if file == INVALID_HANDLE_VALUE {
            return Signature::Unreadable;
        }
        let seen = look(file).unwrap_or(Signature::Unreadable);
        if !theirs {
            CloseHandle(file);
        }
        seen
    }
}
