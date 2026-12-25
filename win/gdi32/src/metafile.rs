//! Enhanced metafiles: OpOS records and plays none. Making one fails with
//! ERROR_NOT_SUPPORTED, so no program ever holds one, and what takes one
//! fails as Windows does for a handle that is none (measured).

use crate::sys::{ERROR_INVALID_HANDLE, ERROR_NOT_SUPPORTED, set_error};
use opos_gdi::Rect;

const ERROR_INVALID_DATA: u32 = 13;
/// EMR_HEADER, and the signature " EMF" forty bytes into it.
const EMR_HEADER: u32 = 1;
const ENHMETA_SIGNATURE: u32 = 0x464D_4520;

fn no_metafile() -> u32 {
    set_error(ERROR_INVALID_HANDLE);
    0
}

fn not_supported() -> usize {
    set_error(ERROR_NOT_SUPPORTED);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateEnhMetaFileW(_hdc: usize, _file: *const u16, _frame: *const Rect, _description: *const u16) -> usize {
    not_supported()
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateEnhMetaFileA(_hdc: usize, _file: *const u8, _frame: *const Rect, _description: *const u8) -> usize {
    not_supported()
}

/// # Safety
/// `data` holds `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetEnhMetaFileBits(size: u32, data: *const u8) -> usize {
    // SAFETY: as documented, inside `size` bytes.
    let word = |at: usize| unsafe { (data.add(at) as *const u32).read_unaligned() };
    if data.is_null() || size < 88 || word(0) != EMR_HEADER || word(40) != ENHMETA_SIGNATURE {
        set_error(ERROR_INVALID_DATA);
        return 0;
    }
    not_supported()
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseEnhMetaFile(_hdc: usize) -> usize {
    no_metafile() as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteEnhMetaFile(_metafile: usize) -> i32 {
    no_metafile() as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetEnhMetaFileHeader(_metafile: usize, _size: u32, _header: *mut u8) -> u32 {
    no_metafile()
}

#[unsafe(no_mangle)]
pub extern "system" fn GetEnhMetaFileBits(_metafile: usize, _size: u32, _data: *mut u8) -> u32 {
    no_metafile()
}

#[unsafe(no_mangle)]
pub extern "system" fn PlayEnhMetaFile(_hdc: usize, _metafile: usize, _rect: *const Rect) -> i32 {
    no_metafile() as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumEnhMetaFile(_hdc: usize, _metafile: usize, _each: usize, _param: usize, _rect: *const Rect) -> i32 {
    no_metafile() as i32
}

/// Only an enumeration has records to play, and there is none.
#[unsafe(no_mangle)]
pub extern "system" fn PlayEnhMetaFileRecord(_hdc: usize, _table: usize, _record: *const u8, _handles: u32) -> i32 {
    no_metafile() as i32
}

/// A comment is for a metafile's DC; on others it does nothing and succeeds,
/// as on Windows.
#[unsafe(no_mangle)]
pub extern "system" fn GdiComment(_hdc: usize, _size: u32, _data: *const u8) -> i32 {
    1
}
