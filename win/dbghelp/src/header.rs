//! The parts of an image that lies in this process: mapped, or as its file
//! has it.

use crate::sys::{ERROR_BAD_EXE_FORMAT, ERROR_INVALID_PARAMETER, set_error};

/// Offsets in the file header and the headers behind the signature.
const LFANEW: usize = 0x3C;
const SECTIONS: usize = 6;
const OPTIONAL_SIZE: usize = 20;
const OPTIONAL: usize = 24;
const PE32_PLUS: u16 = 0x20B;
/// Where the directories begin in the optional header, after their count.
const DIRECTORIES: usize = 112;
const DIRECTORIES_32: usize = 96;
/// The headers lie in the first pages.
const FARTHEST: u32 = 0x1000_0000;

/// IMAGE_SECTION_HEADER.
#[repr(C)]
pub struct Section {
    name: [u8; 8],
    virtual_size: u32,
    rva: u32,
    raw_size: u32,
    raw_offset: u32,
    others: [u32; 4],
}

/// Reads a value at an offset.
///
/// # Safety
/// It lies there.
unsafe fn at<T: Copy>(base: *const u8, offset: usize) -> T {
    // SAFETY: the caller's word.
    unsafe { base.add(offset).cast::<T>().read_unaligned() }
}

/// The IMAGE_NT_HEADERS of an image, null with an error for anything else.
///
/// # Safety
/// `base` is null or readable as far as an image's headers go.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageNtHeader(base: *const u8) -> *const u8 {
    if base.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return core::ptr::null();
    }
    // SAFETY: the caller's word.
    unsafe {
        let offset: u32 = at(base, LFANEW);
        if at::<[u8; 2]>(base, 0) == *b"MZ" && offset < FARTHEST && at::<[u8; 4]>(base, offset as usize) == *b"PE\0\0" {
            return base.add(offset as usize);
        }
    }
    set_error(ERROR_BAD_EXE_FORMAT);
    core::ptr::null()
}

/// The section an address belongs to, null for the headers.
///
/// # Safety
/// `headers` are an image's IMAGE_NT_HEADERS, the sections behind them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageRvaToSection(headers: *const u8, _base: *const u8, rva: u32) -> *const Section {
    // SAFETY: the caller's word.
    unsafe {
        let count = usize::from(at::<u16>(headers, SECTIONS));
        let table = headers.add(OPTIONAL + usize::from(at::<u16>(headers, OPTIONAL_SIZE))).cast::<Section>();
        let sections = (0..count).map(|i| table.add(i));
        let holds = |s: &*const Section| {
            let (start, size): (u32, u32) = ((&raw const (**s).rva).read_unaligned(), (&raw const (**s).raw_size).read_unaligned());
            rva >= start && rva - start < size
        };
        sections.into_iter().find(holds).unwrap_or(core::ptr::null())
    }
}

/// Where an address of the mapped image lies in its file's bytes.
///
/// # Safety
/// As [`ImageRvaToSection`]; `base` is where the file's bytes begin; `last`
/// is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageRvaToVa(headers: *const u8, base: *const u8, rva: u32, last: *mut *const Section) -> *const u8 {
    // SAFETY: the caller's word.
    unsafe {
        let section = ImageRvaToSection(headers, base, rva);
        if section.is_null() {
            return core::ptr::null();
        }
        if !last.is_null() {
            last.write(section);
        }
        let (start, offset) = ((&raw const (*section).rva).read_unaligned(), (&raw const (*section).raw_offset).read_unaligned());
        base.wrapping_add((rva - start) as usize + offset as usize)
    }
}

/// A data directory and its size; null and 0 without an error if the image
/// has none. The section is given only for a file's bytes.
///
/// # Safety
/// `base` is an image; `size` is writable; `section` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageDirectoryEntryToDataEx(
    base: *const u8,
    mapped: u8,
    directory: u16,
    size: *mut u32,
    section: *mut *const Section,
) -> *const u8 {
    // SAFETY: the caller's word.
    unsafe {
        size.write(0);
        if !section.is_null() {
            section.write(core::ptr::null());
        }
        let headers = ImageNtHeader(base);
        if headers.is_null() {
            return headers;
        }
        let first = if at::<u16>(headers, OPTIONAL) == PE32_PLUS { DIRECTORIES } else { DIRECTORIES_32 };
        let count: u32 = at(headers, OPTIONAL + first - 4);
        if u32::from(directory) >= count.min(16) {
            return core::ptr::null();
        }
        let [rva, length]: [u32; 2] = at(headers, OPTIONAL + first + 8 * usize::from(directory));
        if rva == 0 {
            return core::ptr::null();
        }
        size.write(length);
        if mapped != 0 { base.wrapping_add(rva as usize) } else { ImageRvaToVa(headers, base, rva, section) }
    }
}

/// # Safety
/// As [`ImageDirectoryEntryToDataEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageDirectoryEntryToData(base: *const u8, mapped: u8, directory: u16, size: *mut u32) -> *const u8 {
    // SAFETY: the caller's word.
    unsafe { ImageDirectoryEntryToDataEx(base, mapped, directory, size, core::ptr::null_mut()) }
}
