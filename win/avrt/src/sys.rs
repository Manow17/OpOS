//! What avrt uses from kernel32 and ntdll.

pub const CURRENT_PROCESS: usize = usize::MAX;
pub const CURRENT_THREAD: usize = usize::MAX - 1;
pub const DUPLICATE_SAME_ACCESS: u32 = 2;
/// NtSetInformationThread's ThreadBasePriority.
pub const THREAD_BASE_PRIORITY: u32 = 3;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn AcquireSRWLockExclusive(lock: *mut usize);
    pub fn ReleaseSRWLockExclusive(lock: *mut usize);
    pub fn CloseHandle(h: usize) -> i32;
    pub fn CreateEventW(attributes: usize, manual: i32, initial: i32, name: *const u16) -> usize;
    pub fn DuplicateHandle(source_process: usize, source: usize, target_process: usize, target: *mut usize, access: u32, inherit: i32, options: u32) -> i32;
    pub fn GetCurrentThreadId() -> u32;
    pub fn GetHandleInformation(h: usize, flags: *mut u32) -> i32;
    fn GetLastError() -> u32;
    pub fn SetLastError(e: u32);
    pub fn WaitForSingleObject(h: usize, ms: u32) -> u32;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQueryInformationThread(thread: usize, class: u32, buffer: *mut i32, length: u32, out_length: *mut u32) -> i32;
    fn NtSetInformationThread(thread: usize, class: u32, buffer: *const i32, length: u32) -> i32;
}

pub fn last_error() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetLastError() }
}

/// Sets one of a thread's 4-byte classes. That cannot fail for a handle
/// with every right and a value the class takes.
pub fn set_thread(thread: usize, class: u32, value: i32) {
    // SAFETY: a buffer of the class's size; the kernel checks the handle.
    unsafe { NtSetInformationThread(thread, class, &value, 4) };
}

/// A thread's level as ThreadBasePriority takes it (0 if it cannot be
/// asked): the last field of THREAD_BASIC_INFORMATION.
pub fn level(thread: usize) -> i32 {
    #[repr(C, align(8))]
    struct Basic([i32; 12]);
    let mut b = Basic([0; 12]);
    // SAFETY: a buffer of the class's size.
    unsafe { NtQueryInformationThread(thread, 0, b.0.as_mut_ptr(), 48, core::ptr::null_mut()) };
    b.0[11]
}
