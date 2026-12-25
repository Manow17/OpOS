//! What programs ask of the system before they use a part of it: whether an
//! API set is there, whether an old fault is kept for them, and Windows
//! Error Reporting, which OpOS does not have.

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;

/// IsApiSetImplemented (measured: complete names only, extension or not,
/// win/tests/c/k32apiset.c).
///
/// # Safety
/// `contract` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsApiSetImplemented(contract: *const core::ffi::c_char) -> i32 {
    if contract.is_null() {
        return 0;
    }
    // SAFETY: the caller's string.
    let name = unsafe { core::ffi::CStr::from_ptr(contract) };
    i32::from(name.to_str().is_ok_and(opos_rtl::apiset::implemented))
}

/// QuirkIsEnabled: no old fault is kept for anybody.
#[unsafe(no_mangle)]
pub extern "system" fn QuirkIsEnabled(_quirk: usize) -> i32 {
    0
}

/// Functions of Windows Error Reporting that all fail: no report is made.
macro_rules! no_reports {
    ($($name:ident)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            E_NOTIMPL
        }
    )*};
}

no_reports! {
    WerGetFlags WerSetFlags
    WerRegisterFile WerUnregisterFile
    WerRegisterMemoryBlock WerUnregisterMemoryBlock
    WerRegisterCustomMetadata WerUnregisterCustomMetadata
    WerRegisterExcludedMemoryBlock WerUnregisterExcludedMemoryBlock
    WerRegisterRuntimeExceptionModule WerUnregisterRuntimeExceptionModule
}
