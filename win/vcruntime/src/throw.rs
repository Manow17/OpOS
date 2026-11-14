//! `throw` and the exception object's life: raising, the active `catch`
//! blocks' list, destroying the object, and adjusting a pointer to a base
//! class.

use crate::abi::{self, Record};
use crate::guard::{self, Guard};
use crate::ptd::{FrameInfo, ptd};
use opos_rtl::cxxeh::{self as eh, EH_EXCEPTION_NUMBER, EH_MAGIC_NUMBER1, EH_PURE_MAGIC_NUMBER1, TI_IS_PURE, ThrowInfo};

/// `throw object` (`_CxxThrowException`): raises the C++ exception, whose
/// ThrowInfo says how to destroy and catch it. Rethrow (`throw;`) is a call
/// with neither. The image base the table's RVAs are relative to is that of
/// the module the ThrowInfo is in.
///
/// # Safety
/// `info` is null or a ThrowInfo (and `object` the object it describes);
/// compiler-generated code calls this.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn _CxxThrowException(object: usize, info: *const ThrowInfo) {
    let mut magic = EH_MAGIC_NUMBER1 as usize;
    let mut base = 0usize;
    if !info.is_null() {
        let mut found = 0usize;
        // SAFETY: plain call, with the throw information's address.
        base = unsafe { abi::RtlPcToFileHeader(info as usize, &mut found) };
        // SAFETY: the caller's contract.
        let pure = unsafe { (*info).attributes } & TI_IS_PURE != 0;
        if pure || base == 0 {
            magic = EH_PURE_MAGIC_NUMBER1 as usize;
        }
    }
    let args = [magic, object, info as usize, base];
    // SAFETY: plain call; EXCEPTION_NONCONTINUABLE.
    unsafe { abi::RaiseException(EH_EXCEPTION_NUMBER, 1, 4, args.as_ptr()) };
}

/// `_CreateFrameInfo`: makes `frame` the newest active `catch` block, for
/// the object `object`. A list entry that is not above the stack position
/// of the new one is stale (its block left by a `longjmp`) and is dropped.
///
/// # Safety
/// `frame` is storage that lives as long as the block.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn _CreateFrameInfo(frame: *mut FrameInfo, object: usize) -> *mut FrameInfo {
    let p = ptd();
    // SAFETY: the caller's contract; this thread's state.
    unsafe {
        (*frame).exception_object = object;
        let head = (*p).frame_info;
        (*frame).next = if frame < head { head } else { core::ptr::null_mut() };
        (*p).frame_info = frame;
    }
    frame
}

/// `_FindAndUnlinkFrame`: takes the newest `catch` block off the list (it
/// has to be `frame`).
///
/// # Safety
/// `frame` is what `_CreateFrameInfo` was given.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn _FindAndUnlinkFrame(frame: *mut FrameInfo) {
    // SAFETY: this thread's state; the list is of live blocks.
    unsafe {
        let p = ptd();
        if frame != (*p).frame_info || (*p).frame_info.is_null() {
            abi::abort();
        }
        (*p).frame_info = (*(*p).frame_info).next;
    }
}

/// `_FindAndUnlinkFrame`, for the runtime's own use.
///
/// # Safety
/// As for [`_FindAndUnlinkFrame`].
pub unsafe fn find_and_unlink_frame(frame: *mut FrameInfo) {
    // SAFETY: the caller's contract.
    unsafe { _FindAndUnlinkFrame(frame) }
}

/// `_IsExceptionObjectToBeDestroyed`: whether no active `catch` block uses
/// the object (then the one that ends destroys it).
///
/// # Safety
/// Plain.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn _IsExceptionObjectToBeDestroyed(object: usize) -> i32 {
    // SAFETY: this thread's list of live blocks.
    unsafe {
        let mut f = (*ptd()).frame_info;
        while !f.is_null() {
            if (*f).exception_object == object {
                return 0;
            }
            f = (*f).next;
        }
    }
    1
}

/// `_IsExceptionObjectToBeDestroyed`, for the runtime's own use.
///
/// # Safety
/// Plain.
pub unsafe fn is_exception_object_to_be_destroyed(object: usize) -> bool {
    // SAFETY: plain.
    unsafe { _IsExceptionObjectToBeDestroyed(object) != 0 }
}

/// `__DestructExceptionObject`: runs the destructor of the object a C++
/// exception record carries (not freeing it: the object lives in the stack
/// of the thrower). `terminate_on_throw` ends the program if the destructor
/// throws.
///
/// # Safety
/// `record` is null or an exception record.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn __DestructExceptionObject(record: *mut Record, terminate_on_throw: u8) {
    // SAFETY: the caller's contract.
    unsafe { destruct_exception_object(record, terminate_on_throw != 0) }
}

/// `__DestructExceptionObject`.
///
/// # Safety
/// As for [`__DestructExceptionObject`].
pub unsafe fn destruct_exception_object(record: *mut Record, terminate_on_throw: bool) {
    // SAFETY: the caller's contract; a C++ record's parameters.
    unsafe {
        if record.is_null() || !guard::is_cxx_exception(record) {
            return;
        }
        let r = &*record;
        let info = r.information[2] as *const ThrowInfo;
        if info.is_null() {
            return;
        }
        let object = r.information[1];
        if (*info).unwind != 0 {
            let dtor = eh::at(r.information[3], (*info).unwind);
            let g = if terminate_on_throw { Guard::Object } else { Guard::None };
            guard::call(dtor, object, 0, g);
        } else if (*info).attributes & 0x10 != 0 {
            // A WinRT object: released through its virtual table.
            let p = *(object as *const usize);
            if p != 0 {
                let vtable = *(p as *const usize);
                let release: unsafe extern "system" fn(usize) = core::mem::transmute(*((vtable + 0x10) as *const usize));
                release(p);
            }
        }
    }
}

/// `__AdjustPointer`: the address of the base class part of `this`.
///
/// # Safety
/// `pmd` describes how to find the base within `this`'s object.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn __AdjustPointer(this: usize, pmd: *const eh::Pmd) -> usize {
    // SAFETY: the caller's contract.
    unsafe { eh::adjust_pointer(this, *pmd) }
}
