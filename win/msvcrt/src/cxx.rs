//! What C++ programs of the classic runtime import under C++ names:
//! `operator new` and `delete`, and the destructor of `type_info`. The rest
//! of the C++ runtime is vcruntime140.dll's (see build.rs).

use core::ffi::c_void;
use opos_crt::heap;

/// `operator new(size_t)`: calls the program's new handler for as long as
/// it asks for another try, and gives null without memory (measured:
/// msvcrt.dll throws nothing).
#[unsafe(export_name = "??2@YAPEAX_K@Z")]
pub extern "C" fn operator_new(size: usize) -> *mut c_void {
    loop {
        let block = heap::malloc(size);
        if !block.is_null() || heap::_callnewh(size) == 0 {
            return block;
        }
    }
}

/// `operator new[](size_t)`.
#[unsafe(export_name = "??_U@YAPEAX_K@Z")]
pub extern "C" fn operator_new_array(size: usize) -> *mut c_void {
    operator_new(size)
}

/// `operator delete(void *)`.
///
/// # Safety
/// `block` is null or a block of this runtime.
#[unsafe(export_name = "??3@YAXPEAX@Z")]
pub unsafe extern "C" fn operator_delete(block: *mut c_void) {
    // SAFETY: the caller's contract.
    unsafe { heap::c_free(block) }
}

/// `operator delete[](void *)`.
///
/// # Safety
/// `block` is null or a block of this runtime.
#[unsafe(export_name = "??_V@YAXPEAX@Z")]
pub unsafe extern "C" fn operator_delete_array(block: *mut c_void) {
    // SAFETY: the caller's contract.
    unsafe { heap::c_free(block) }
}

/// `type_info::~type_info()`: a `type_info` owns nothing here.
#[unsafe(export_name = "??1type_info@@UEAA@XZ")]
pub extern "C" fn type_info_destructor(_this: *mut c_void) {}
