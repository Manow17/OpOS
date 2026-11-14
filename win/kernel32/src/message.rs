//! FormatMessageA for system errors.

use crate::error::{ERROR_CALL_NOT_IMPLEMENTED, SetLastError};

pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
pub const ERROR_MR_MID_NOT_FOUND: u32 = 317;

/// The texts of the system errors programs meet most (English; Windows'
/// own, without the line break it adds). Others are not here.
static MESSAGES: &[(u32, &str)] = &[
    (0, "The operation completed successfully."),
    (1, "Incorrect function."),
    (2, "The system cannot find the file specified."),
    (3, "The system cannot find the path specified."),
    (4, "The system cannot open the file."),
    (5, "Access is denied."),
    (6, "The handle is invalid."),
    (8, "Not enough memory resources are available to process this command."),
    (13, "The data is invalid."),
    (14, "Not enough memory resources are available to complete this operation."),
    (17, "The system cannot move the file to a different disk drive."),
    (18, "There are no more files."),
    (32, "The process cannot access the file because it is being used by another process."),
    (33, "The process cannot access the file because another process has locked a portion of the file."),
    (38, "Reached the end of the file."),
    (50, "The request is not supported."),
    (53, "The network path was not found."),
    (80, "The file exists."),
    (82, "The directory or file cannot be created."),
    (87, "The parameter is incorrect."),
    (109, "The pipe has been ended."),
    (120, "This function is not supported on this system."),
    (122, "The data area passed to a system call is too small."),
    (123, "The filename, directory name, or volume label syntax is incorrect."),
    (126, "The specified module could not be found."),
    (127, "The specified procedure could not be found."),
    (145, "The directory is not empty."),
    (183, "Cannot create a file when that file already exists."),
    (206, "The filename or extension is too long."),
    (232, "The pipe is being closed."),
    (234, "More data is available."),
    (267, "The directory name is invalid."),
    (995, "The I/O operation has been aborted because of either a thread exit or an application request."),
    (997, "Overlapped I/O operation is in progress."),
    (998, "Invalid access to memory location."),
    (1008, "An attempt was made to reference a token that does not exist."),
    (1400, "Invalid window handle."),
    (1450, "Insufficient system resources exist to complete the requested service."),
];

const FORMAT_MESSAGE_ALLOCATE_BUFFER: u32 = 0x100;
const FORMAT_MESSAGE_IGNORE_INSERTS: u32 = 0x200;
const FORMAT_MESSAGE_FROM_SYSTEM: u32 = 0x1000;

/// FormatMessageA for system errors only (FORMAT_MESSAGE_FROM_SYSTEM, with
/// or without FORMAT_MESSAGE_ALLOCATE_BUFFER; the texts have no inserts).
/// The text is the English one for the errors in [`MESSAGES`], with the
/// line break Windows adds; the language is ignored. Other messages, the
/// string and module sources, and the line-width option are not there:
/// ERROR_MR_MID_NOT_FOUND for an error not in the table,
/// ERROR_CALL_NOT_IMPLEMENTED for the others.
///
/// # Safety
/// `buffer` is `size` writable bytes, or with ALLOCATE_BUFFER a place for
/// a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FormatMessageA(flags: u32, _source: *const u8, id: u32, _language: u32, buffer: *mut u8, size: u32, _arguments: *const u8) -> u32 {
    let wanted = FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_ALLOCATE_BUFFER | FORMAT_MESSAGE_IGNORE_INSERTS;
    if flags & FORMAT_MESSAGE_FROM_SYSTEM == 0 || flags & !wanted != 0 {
        SetLastError(ERROR_CALL_NOT_IMPLEMENTED);
        return 0;
    }
    let Some(&(_, text)) = MESSAGES.iter().find(|(n, _)| *n == id) else {
        SetLastError(ERROR_MR_MID_NOT_FOUND);
        return 0;
    };
    let length = text.len() + 2;
    let out = if flags & FORMAT_MESSAGE_ALLOCATE_BUFFER != 0 {
        let p = crate::memory::LocalAlloc(0, length + 1);
        if p.is_null() {
            return 0;
        }
        // SAFETY: with ALLOCATE_BUFFER the caller passes the address of a pointer.
        unsafe { (buffer as *mut *mut u8).write_unaligned(p) };
        p
    } else {
        if (size as usize) < length + 1 {
            SetLastError(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        buffer
    };
    // SAFETY: `out` has room for the text, a line break and the NUL.
    unsafe {
        core::ptr::copy_nonoverlapping(text.as_ptr(), out, text.len());
        out.add(text.len()).write(b'\r');
        out.add(text.len() + 1).write(b'\n');
        out.add(length).write(0);
    }
    length as u32
}
