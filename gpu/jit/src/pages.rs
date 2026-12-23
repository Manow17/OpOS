//! Memory for code: written first, then run, never both.

use core::ffi::c_void;
use opos_gputypes::Error;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn VirtualAlloc(at: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
    fn VirtualProtect(at: *mut c_void, size: usize, protect: u32, before: *mut u32) -> i32;
    fn VirtualFree(at: *mut c_void, size: usize, kind: u32) -> i32;
    fn FlushInstructionCache(process: isize, at: *const c_void, size: usize) -> i32;
}

const COMMIT_RESERVE: u32 = 0x3000;
const RELEASE: u32 = 0x8000;
const READ_WRITE: u32 = 0x04;
const EXECUTE_READ: u32 = 0x20;
const THIS_PROCESS: isize = -1;

/// Code that can run, until this is dropped.
pub struct Pages {
    start: *mut c_void,
}

// SAFETY: nobody writes to them any more.
unsafe impl Send for Pages {}
// SAFETY: as above.
unsafe impl Sync for Pages {}

impl Pages {
    pub fn new(code: &[u8]) -> Result<Pages, Error> {
        // SAFETY: new memory of this size, ours alone until it is returned.
        unsafe {
            let start = VirtualAlloc(core::ptr::null_mut(), code.len(), COMMIT_RESERVE, READ_WRITE);
            if start.is_null() {
                return Err(Error::NoMemory);
            }
            let pages = Pages { start };
            start.cast::<u8>().copy_from_nonoverlapping(code.as_ptr(), code.len());
            let mut before = 0;
            if VirtualProtect(start, code.len(), EXECUTE_READ, &mut before) == 0 {
                return Err(Error::NoMemory);
            }
            FlushInstructionCache(THIS_PROCESS, start, code.len());
            Ok(pages)
        }
    }

    pub fn start(&self) -> *const c_void {
        self.start
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        // SAFETY: from VirtualAlloc, freed once.
        unsafe { VirtualFree(self.start, 0, RELEASE) };
    }
}
