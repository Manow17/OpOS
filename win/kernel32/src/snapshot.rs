//! Snapshots of a process (PssCaptureSnapshot), which crash reporters take of
//! a copy of its memory. OpOS cannot copy a process's address space: none can
//! be taken, and so none looked at or freed. Reporters then read the process
//! itself.

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NOT_SUPPORTED: u32 = 50;

#[unsafe(no_mangle)]
pub extern "system" fn PssCaptureSnapshot(_process: usize, _flags: u32, _context_flags: u32, _snapshot: *mut usize) -> u32 {
    ERROR_NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "system" fn PssFreeSnapshot(_process: usize, _snapshot: usize) -> u32 {
    ERROR_INVALID_HANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn PssQuerySnapshot(_snapshot: usize, _class: u32, _buffer: *mut u8, _length: u32) -> u32 {
    ERROR_INVALID_HANDLE
}
