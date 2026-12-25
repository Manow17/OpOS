use core::ffi::{c_char, c_void};

/// What a program hands to the compiler for `#include`: an object of its own
/// that is not even IUnknown. We only call it.
#[repr(C)]
pub struct ID3DInclude {
    pub table: *const ID3DIncludeTable,
}

#[repr(C)]
pub struct ID3DIncludeTable {
    /// `this`; 0 for `"file"`, 1 for `<file>`; its name; the bytes of the file
    /// that includes it; where the bytes and how many of them go.
    pub Open: unsafe extern "system" fn(*mut ID3DInclude, u32, *const c_char, *const c_void, *mut *const c_void, *mut u32) -> i32,
    /// `this`, and the bytes `Open` gave.
    pub Close: unsafe extern "system" fn(*mut ID3DInclude, *const c_void) -> i32,
}
