//! WinVerifyTrust. It never answers 0, which would mean a signature that was
//! checked and found good: a file without one gets Windows's error for that,
//! and whatever has one, or might, TRUST_E_SUBJECT_NOT_TRUSTED. That holds
//! for closing what a check left open too, which Windows answers with 0.
//!
//! Measured: the answer is the last error as well.

use crate::file::{Signature, signature};
use crate::{Any, ERROR_INVALID_PARAMETER, SetLastError};
use opos_com::{Guid, guid};

const TRUST_E_PROVIDER_UNKNOWN: u32 = 0x800B_0001;
const TRUST_E_SUBJECT_FORM_UNKNOWN: u32 = 0x800B_0003;
/// The subject is not trusted for the action.
const TRUST_E_SUBJECT_NOT_TRUSTED: u32 = 0x800B_0004;
const TRUST_E_NOSIGNATURE: u32 = 0x800B_0100;
const CRYPT_E_FILE_ERROR: u32 = 0x8009_2003;
/// ERROR_INVALID_FUNCTION: what Windows says of a structure too small.
const ERROR_INVALID_FUNCTION: u32 = 1;

/// The actions softpub.h names: verify a file, a chain, a driver, the
/// server of a connection, a document of Office.
const ACTIONS: [Guid; 5] = [
    guid("00AAC56B-CD44-11D0-8CC2-00C04FC295EE"),
    guid("FC451C16-AC75-11D1-B4B8-00C04FB66EA6"),
    guid("F750E6C3-38EE-11D1-85E5-00C04FC295EE"),
    guid("573E31F8-AABA-11D0-8CCB-00C04FC295EE"),
    guid("5555C2CD-17FB-11D1-85C4-00C04FC295EE"),
];

/// WINTRUST_DATA, up to the field with the state.
#[repr(C)]
pub struct Data {
    size: u32,
    policy: usize,
    client: usize,
    ui: u32,
    revocation: u32,
    choice: u32,
    subject: *const File,
    action: u32,
    state: usize,
}

/// WINTRUST_FILE_INFO, as far as it is read.
#[repr(C)]
pub struct File {
    size: u32,
    path: *const u16,
    handle: usize,
}

/// What a check of `data` finds, never 0.
///
/// # Safety
/// `data` is a WINTRUST_DATA, and what it points to is valid.
unsafe fn check(data: *mut Data) -> u32 {
    const FILE: u32 = 1;
    /// WTD_CHOICE_CERT, the last after catalogue, blob and signer.
    const CERTIFICATE: u32 = 5;
    const CLOSE: u32 = 2;
    // SAFETY: the caller's word; the size covers the fields that are read.
    unsafe {
        if ((*data).size as usize) < size_of::<Data>() {
            return ERROR_INVALID_FUNCTION;
        }
        (*data).state = 0;
        if (*data).action == CLOSE {
            return TRUST_E_SUBJECT_NOT_TRUSTED;
        }
        let subject = (*data).subject;
        match (*data).choice {
            FILE if subject.is_null() => ERROR_INVALID_PARAMETER,
            FILE => match signature((*subject).path, (*subject).handle) {
                Signature::Unreadable => CRYPT_E_FILE_ERROR,
                Signature::Unknown => TRUST_E_SUBJECT_FORM_UNKNOWN,
                Signature::None => TRUST_E_NOSIGNATURE,
                Signature::Some => TRUST_E_SUBJECT_NOT_TRUSTED,
            },
            FILE..=CERTIFICATE => TRUST_E_SUBJECT_NOT_TRUSTED,
            _ => ERROR_INVALID_PARAMETER,
        }
    }
}

/// # Safety
/// `action` is null or a GUID, `data` null or a WINTRUST_DATA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinVerifyTrust(_window: usize, action: *const Guid, data: *mut Data) -> i32 {
    // SAFETY: the caller's pointers, checked for null; a plain call.
    unsafe {
        let error = if action.is_null() || data.is_null() {
            ERROR_INVALID_PARAMETER
        } else if !ACTIONS.contains(&action.read_unaligned()) {
            TRUST_E_PROVIDER_UNKNOWN
        } else {
            check(data)
        };
        SetLastError(error);
        error as i32
    }
}

// No check leaves anything to look at.
opos_shelltext::refused! {
    core::ptr::null() => Any;
    WTHelperProvDataFromStateData(usize);
    WTHelperGetProvSignerFromChain(Any, u32, i32, u32);
    WTHelperGetProvCertFromChain(Any, u32);
}
