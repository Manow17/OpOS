//! Being told what changes in a folder: `ReadDirectoryChangesW`,
//! `FindFirstChangeNotification` and its companions, on
//! NtNotifyChangeDirectoryFile (k32notify.c and k32change.c have the rules).
//!
//! Measured on Windows 11: a change notification handle is a handle of the
//! folder itself, which a change signals and no wait resets. What happens
//! before FindNextChangeNotification is called signals it at once then, so
//! nothing is missed.

use crate::error::fail;
use crate::file::{CloseHandle, SYNCHRONIZE, ansi_arg, open, std_handle, wide_z};
use crate::io::{Overlapped, context_of, io_completion, nt_error, wait_pending};
use crate::nt::{IoStatus, NtNotifyChangeDirectoryFile};
use core::cell::UnsafeCell;

const FILE_LIST_DIRECTORY: u32 = 1;
const FILE_SHARE_ALL: u32 = 7;
const FILE_OPEN: u32 = 1;
const FILE_DIRECTORY_FILE: u32 = 1;
const FILE_OPEN_FOR_BACKUP_INTENT: u32 = 0x4000;
const FILE_NOTIFY_CHANGE_FILE_NAME: u32 = 1;
const STATUS_PENDING: usize = 0x103;
const INVALID_HANDLE_VALUE: usize = usize::MAX;

/// # Safety
/// `buffer` has `length` bytes; it and `overlapped`, if there is one, stay
/// until the call or its I/O ends. `returned` is null or writable, `routine` 0
/// or an LPOVERLAPPED_COMPLETION_ROUTINE.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadDirectoryChangesW(folder: usize, buffer: *mut u8, length: u32, tree: i32, filter: u32, returned: *mut u32, overlapped: *mut Overlapped, routine: usize) -> i32 {
    let (folder, tree) = (std_handle(folder), u8::from(tree != 0));
    if overlapped.is_null() {
        let mut iosb = IoStatus::default();
        // SAFETY: the caller's contract; the block stays until the I/O ends.
        let s = unsafe { NtNotifyChangeDirectoryFile(folder, 0, 0, 0, &mut iosb, buffer, length, filter, tree) };
        let s = wait_pending(folder, s, &iosb);
        if nt_error(s) {
            return fail(s);
        }
        if !returned.is_null() {
            // SAFETY: the caller's contract; the I/O has ended.
            unsafe { returned.write(core::ptr::read_volatile(&iosb.information) as u32) };
        }
        return 1;
    }
    // SAFETY: the caller's contract.
    let s = unsafe {
        let (event, apc, context) = if routine == 0 { ((*overlapped).event, 0, context_of(overlapped)) } else { (0, io_completion as *const () as usize, routine) };
        (*overlapped).status.status = STATUS_PENDING;
        NtNotifyChangeDirectoryFile(folder, event, apc, context, &mut (*overlapped).status, buffer, length, filter, tree)
    };
    if nt_error(s) { fail(s) } else { 1 }
}

/// Where the kernel writes what nobody reads: the answers to the requests of
/// change notification handles. (Room for one short name, so that the handle
/// remembers that something changed.)
#[repr(C, align(8))]
struct Unread(UnsafeCell<(IoStatus, [u32; 4])>);

// SAFETY: only the kernel writes it, and nothing reads it.
unsafe impl Sync for Unread {}

static UNREAD: Unread = Unread(UnsafeCell::new((IoStatus { status: 0, information: 0 }, [0; 4])));

/// Asks to have `folder` signaled at the next change.
fn ask(folder: usize, tree: bool, filter: u32) -> Result<(), i32> {
    let unread = UNREAD.0.get();
    // SAFETY: the static stays for as long as the program.
    let s = unsafe { NtNotifyChangeDirectoryFile(folder, 0, 0, 0, &raw mut (*unread).0, (&raw mut (*unread).1).cast(), 16, filter, tree.into()) };
    if nt_error(s) { Err(s) } else { Ok(()) }
}

/// # Safety
/// `path` is null or ends with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstChangeNotificationW(path: *const u16, tree: i32, filter: u32) -> usize {
    let folder = match open(wide_z(path), FILE_LIST_DIRECTORY | SYNCHRONIZE, FILE_SHARE_ALL, FILE_OPEN, FILE_DIRECTORY_FILE | FILE_OPEN_FOR_BACKUP_INTENT, 0, false) {
        Ok((folder, _)) => folder,
        Err(-1) => return INVALID_HANDLE_VALUE,
        Err(s) => {
            fail(s);
            return INVALID_HANDLE_VALUE;
        }
    };
    if let Err(s) = ask(folder, tree != 0, filter) {
        CloseHandle(folder);
        fail(s);
        return INVALID_HANDLE_VALUE;
    }
    folder
}

/// # Safety
/// `path` is null or ends with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstChangeNotificationA(path: *const u8, tree: i32, filter: u32) -> usize {
    // SAFETY: a name that ends with a NUL.
    unsafe { FindFirstChangeNotificationW(ansi_arg(path).as_ptr(), tree, filter) }
}

/// Waits for the next change after the one that signaled the handle. (What
/// is watched was said with the handle's first request.)
#[unsafe(no_mangle)]
pub extern "system" fn FindNextChangeNotification(folder: usize) -> i32 {
    match ask(folder, false, FILE_NOTIFY_CHANGE_FILE_NAME) {
        Ok(()) => 1,
        Err(s) => fail(s),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn FindCloseChangeNotification(folder: usize) -> i32 {
    CloseHandle(folder)
}
