//! Functions kernel32 exports so that programs and DLLs that import them
//! load (the C++ standard library DLL imports links and some file queries,
//! MinGW's runtime processor-time and clock functions):
//! they fail with ERROR_CALL_NOT_IMPLEMENTED.

use crate::error::SetLastError;

const ERROR_CALL_NOT_IMPLEMENTED: u32 = 120;

fn fail() {
    SetLastError(ERROR_CALL_NOT_IMPLEMENTED);
}

macro_rules! failing {
    ($($(#[$doc:meta])* $name:ident -> $ret:ty = $value:expr;)*) => {$(
        $(#[$doc])*
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $ret {
            fail();
            $value
        }
    )*};
}

failing! {
    /// `GetProcessTimes`: processor time is not accounted.
    GetProcessTimes -> i32 = 0;
    /// `GetThreadTimes`: see [`GetProcessTimes`].
    GetThreadTimes -> i32 = 0;
    /// `SetSystemTime`: the clock cannot be set.
    SetSystemTime -> i32 = 0;
    /// `GetDiskFreeSpaceExW`: disk space is not reported.
    GetDiskFreeSpaceExW -> i32 = 0;
    /// `GetFileInformationByHandle`: not supported.
    GetFileInformationByHandle -> i32 = 0;
    /// `GetFileInformationByHandleEx`: not supported.
    GetFileInformationByHandleEx -> i32 = 0;
    /// `SetFileInformationByHandle`: not supported.
    SetFileInformationByHandle -> i32 = 0;
    /// `SetFileTime`: file times cannot be set.
    SetFileTime -> i32 = 0;
    /// `GetTempPathW`: there is no temporary directory.
    GetTempPathW -> u32 = 0;
    /// `GetLogicalProcessorInformationEx`: the processor layout is not reported.
    GetLogicalProcessorInformationEx -> i32 = 0;
    /// `CreateSymbolicLinkW`: file systems here have no links.
    CreateSymbolicLinkW -> u8 = 0;
    /// `CreateHardLinkW`: see [`CreateSymbolicLinkW`].
    CreateHardLinkW -> i32 = 0;
    /// `CopyFile2`: not supported.
    CopyFile2 -> i32 = -1;
    /// `CreateFile2`: not supported.
    CreateFile2 -> usize = usize::MAX;
}

/// `GetCurrentProcessorNumber`: the processor is not told (0).
#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentProcessorNumber() -> u32 {
    0
}

/// `RtlCaptureStackBackTrace`: no frames are captured.
#[unsafe(no_mangle)]
pub extern "system" fn RtlCaptureStackBackTrace(_skip: u32, _count: u32, _frames: usize, _hash: usize) -> u16 {
    0
}
