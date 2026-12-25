//! The user: OpOS has one, "User", whose folder is `C:\Users\User`.

use crate::fail;
use crate::text::w2a;

/// The user's name as text.
pub const NAME: &str = "User";

const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

/// Copies `name` (with its NUL) to a buffer of `*size` characters. If that
/// is too small it says `needed`.
///
/// # Safety
/// `out` is null or has room for `*size` characters, `size` is null or
/// writable.
unsafe fn give<T: Copy>(name: &[T], needed: usize, out: *mut T, size: *mut u32) -> i32 {
    if size.is_null() {
        return fail(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's variable and buffer.
    unsafe {
        if out.is_null() || (*size as usize) < name.len() {
            *size = needed as u32;
            return fail(ERROR_INSUFFICIENT_BUFFER);
        }
        core::ptr::copy_nonoverlapping(name.as_ptr(), out, name.len());
        *size = name.len() as u32;
    }
    1
}

/// # Safety
/// `out` is null or has room for `*size` characters.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserNameW(out: *mut u16, size: *mut u32) -> i32 {
    let name: alloc::vec::Vec<u16> = NAME.encode_utf16().chain([0]).collect();
    // SAFETY: the caller's buffer.
    unsafe { give(&name, name.len(), out, size) }
}

/// The size it asks for is that of the UTF-16 name, as on Windows.
///
/// # Safety
/// `out` is null or has room for `*size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserNameA(out: *mut u8, size: *mut u32) -> i32 {
    let name: alloc::vec::Vec<u16> = NAME.encode_utf16().chain([0]).collect();
    // SAFETY: the caller's buffer.
    unsafe { give(&w2a(&name), 2 * name.len(), out, size) }
}
