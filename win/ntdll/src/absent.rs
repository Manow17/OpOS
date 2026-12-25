//! Services for what OpOS does not have. Each says so with the error that
//! Windows has for it, so no program relies on something that never happens:
//!
//! * file transactions: none can be made, so none can be current;
//! * extended attributes and quotas of files: as on a volume without them;
//! * renaming a volume through its files;
//! * new directories and links of the object manager (`proc::directory` in
//!   the kernel);
//! * the system's published states (WNF): there is no such state;
//! * snapshots of a process for debuggers.
//!
//! Handles are checked first, as Windows does (k32ntfile.c). Arguments that
//! nothing is done with are left out.

use crate::nt::{NtClose, NtDuplicateObject, NtQueryInformationFile};

const STATUS_EA_LIST_INCONSISTENT: i32 = 0x8000_0014u32 as i32;
const STATUS_INVALID_INFO_CLASS: i32 = 0xC000_0003u32 as i32;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
const STATUS_INVALID_DEVICE_REQUEST: i32 = 0xC000_0010u32 as i32;
const STATUS_ACCESS_DENIED: i32 = 0xC000_0022u32 as i32;
const STATUS_OBJECT_TYPE_MISMATCH: i32 = 0xC000_0024u32 as i32;
const STATUS_OBJECT_NAME_NOT_FOUND: i32 = 0xC000_0034u32 as i32;
const STATUS_EAS_NOT_SUPPORTED: i32 = 0xC000_004Fu32 as i32;
const STATUS_NO_EAS_ON_FILE: i32 = 0xC000_0052u32 as i32;
const STATUS_NOT_SUPPORTED: i32 = 0xC000_00BBu32 as i32;

const FILE_WRITE_DATA: u32 = 0x2;
const FILE_READ_EA: u32 = 0x8;
const FILE_WRITE_EA: u32 = 0x10;

/// `status` for a file that was opened with one of the rights `needed`, else
/// what is wrong with the handle.
fn on_file(file: usize, needed: u32, status: i32) -> i32 {
    const FILE_ACCESS_INFORMATION: usize = 8;
    let (mut iosb, mut access) = ([0usize; 2], 0u32);
    // SAFETY: valid pointers and the size of what one points at.
    let known = unsafe { NtQueryInformationFile(file, &raw mut iosb as usize, &raw mut access as usize, 4, FILE_ACCESS_INFORMATION) };
    if known < 0 {
        return known;
    }
    if access & needed == 0 { STATUS_ACCESS_DENIED } else { status }
}

// ---------------------------------------------------------- transactions ----

/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateTransaction(out: *mut usize) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { out.write(0) };
    STATUS_NOT_SUPPORTED
}

/// No handle is a transaction's: what is wrong with this one.
fn not_a_transaction(handle: usize) -> i32 {
    const CURRENT_PROCESS: usize = usize::MAX;
    const DUPLICATE_SAME_ACCESS: usize = 2;
    let mut copy = 0usize;
    // SAFETY: a valid pointer; the copy is closed again.
    unsafe {
        let status = NtDuplicateObject(CURRENT_PROCESS, handle, CURRENT_PROCESS, &raw mut copy as usize, 0, 0, DUPLICATE_SAME_ACCESS);
        if status < 0 {
            return status;
        }
        NtClose(copy);
    }
    STATUS_OBJECT_TYPE_MISMATCH
}

#[unsafe(no_mangle)]
pub extern "system" fn NtCommitTransaction(transaction: usize) -> i32 {
    not_a_transaction(transaction)
}

#[unsafe(no_mangle)]
pub extern "system" fn NtRollbackTransaction(transaction: usize) -> i32 {
    not_a_transaction(transaction)
}

/// The thread's transaction: none.
#[unsafe(no_mangle)]
pub extern "system" fn RtlGetCurrentTransaction() -> usize {
    0
}

/// Only to have none works. (Windows takes any handle, unchecked.)
#[unsafe(no_mangle)]
pub extern "system" fn RtlSetCurrentTransaction(transaction: usize) -> u8 {
    (transaction == 0).into()
}

// ----------------------------------------------------------------- files ----

#[unsafe(no_mangle)]
pub extern "system" fn NtQueryEaFile(file: usize) -> i32 {
    on_file(file, FILE_READ_EA, STATUS_NO_EAS_ON_FILE)
}

#[unsafe(no_mangle)]
pub extern "system" fn NtSetEaFile(file: usize, _iosb: usize, _buffer: usize, length: u32) -> i32 {
    on_file(file, FILE_WRITE_EA, if length == 0 { STATUS_EA_LIST_INCONSISTENT } else { STATUS_EAS_NOT_SUPPORTED })
}

#[unsafe(no_mangle)]
pub extern "system" fn NtQueryQuotaInformationFile(file: usize) -> i32 {
    on_file(file, u32::MAX, STATUS_INVALID_DEVICE_REQUEST)
}

#[unsafe(no_mangle)]
pub extern "system" fn NtSetQuotaInformationFile(file: usize) -> i32 {
    on_file(file, u32::MAX, STATUS_INVALID_DEVICE_REQUEST)
}

#[unsafe(no_mangle)]
pub extern "system" fn NtSetVolumeInformationFile(file: usize, _iosb: usize, _buffer: usize, length: u32, class: u32) -> i32 {
    // The least that FILE_FS_LABEL_, _CONTROL_ and _OBJECTID_INFORMATION take.
    let least = match class {
        2 => 8,
        6 => 48,
        8 => 64,
        _ => return STATUS_INVALID_INFO_CLASS,
    };
    if length < least {
        return STATUS_INFO_LENGTH_MISMATCH;
    }
    on_file(file, FILE_WRITE_DATA, STATUS_INVALID_DEVICE_REQUEST)
}

// ------------------------------------------------------ object directories ----

/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateDirectoryObject(out: *mut usize) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { out.write(0) };
    STATUS_ACCESS_DENIED
}

/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateSymbolicLinkObject(out: *mut usize) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { out.write(0) };
    STATUS_ACCESS_DENIED
}

// ------------------------------------------------------ states, snapshots ----

#[unsafe(no_mangle)]
pub extern "system" fn RtlQueryWnfStateData() -> i32 {
    STATUS_OBJECT_NAME_NOT_FOUND
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlSubscribeWnfStateChangeNotification() -> i32 {
    STATUS_OBJECT_NAME_NOT_FOUND
}

/// There is no subscription to end.
#[unsafe(no_mangle)]
pub extern "system" fn RtlUnsubscribeWnfNotificationWaitForCompletion() -> i32 {
    STATUS_INVALID_PARAMETER
}

/// No buffer, as when there is no memory.
#[unsafe(no_mangle)]
pub extern "system" fn RtlCreateQueryDebugBuffer() -> usize {
    0
}

/// There is no buffer to free.
#[unsafe(no_mangle)]
pub extern "system" fn RtlDestroyQueryDebugBuffer() -> i32 {
    STATUS_INVALID_PARAMETER
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlQueryProcessDebugInformation() -> i32 {
    STATUS_NOT_SUPPORTED
}
