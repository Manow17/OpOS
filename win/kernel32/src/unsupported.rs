//! Functions kernel32 exports so that programs and DLLs that import them
//! load (the C++ standard library DLL imports links, MinGW's runtime clock
//! functions): they fail with ERROR_CALL_NOT_IMPLEMENTED.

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
    /// `SetSystemTime`: the clock cannot be set.
    SetSystemTime -> i32 = 0;
    /// `CreateSymbolicLinkW`: file systems here have no links.
    CreateSymbolicLinkW -> u8 = 0;
    /// `CreateHardLinkW`: see [`CreateSymbolicLinkW`].
    CreateHardLinkW -> i32 = 0;
    /// `CopyFile2`: not supported.
    CopyFile2 -> i32 = -1;
    /// `CreateFile2`: not supported.
    CreateFile2 -> usize = usize::MAX;
}
