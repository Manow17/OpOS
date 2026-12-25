//! Security identifiers, access control lists, security descriptors and the
//! security of objects. The logic is in `opos_rtl::security`; here it meets
//! the programs' memory.
//!
//! | Module | What |
//! |---|---|
//! | [`sid`], [`accounts`] | SIDs, and the accounts they name |
//! | [`acl`], [`aclapi`] | lists, and changing them for trustees |
//! | [`descriptor`], [`sddl`] | descriptors, and their text |
//! | [`objects`] | who may use files, keys and kernel objects |
//! | [`access`] | `AccessCheck` |

mod access;
mod accounts;
mod acl;
mod aclapi;
mod descriptor;
mod objects;
mod sddl;
pub mod sid;

use crate::nt::LocalAlloc;
use opos_rtl::security::raw::{acl_at, sid_at};
use opos_rtl::security::sid as sids;

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_NOACCESS: u32 = 998;
const ERROR_UNKNOWN_REVISION: u32 = 1305;
const ERROR_PRIVILEGE_NOT_HELD: u32 = 1314;
const ERROR_NONE_MAPPED: u32 = 1332;
const ERROR_INVALID_ACL: u32 = 1336;
const ERROR_INVALID_SID: u32 = 1337;
const ERROR_INVALID_SECURITY_DESCR: u32 = 1338;

/// The result of an `Rtl` function as a Win32 one.
fn done(status: i32) -> i32 {
    if status < 0 { crate::fail(opos_rtl::error::from_status(status)) } else { 1 }
}

/// A copy of some values that the program frees with `LocalFree`; null if
/// there is no memory.
pub fn local<T: Copy>(values: &[T]) -> *mut T {
    // SAFETY: new memory of the values' size.
    unsafe {
        let copy = LocalAlloc(0, size_of_val(values)).cast::<T>();
        if !copy.is_null() {
            copy.copy_from_nonoverlapping(values.as_ptr(), values.len());
        }
        copy
    }
}
