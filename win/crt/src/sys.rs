//! The kernel32 functions the C runtime is built on.

use core::ffi::c_void;

/// CRITICAL_SECTION (40 bytes on x64).
#[repr(C)]
pub struct CriticalSection(pub [usize; 5]);

impl CriticalSection {
    pub const fn new() -> Self {
        CriticalSection([0; 5])
    }
}

/// SECURITY_ATTRIBUTES.
#[repr(C)]
pub struct SecurityAttributes {
    pub length: u32,
    pub descriptor: usize,
    pub inherit: i32,
}

impl SecurityAttributes {
    /// For a handle that child processes inherit or not.
    pub const fn new(inherit: bool) -> Self {
        SecurityAttributes { length: size_of::<Self>() as u32, descriptor: 0, inherit: inherit as i32 }
    }
}

/// STARTUPINFOW.
#[repr(C)]
pub struct StartupInfo {
    pub size: u32,
    pub reserved: usize,
    pub desktop: usize,
    pub title: usize,
    /// The place and size of the first window and of the console, and the
    /// console's colours.
    pub places: [u32; 7],
    pub flags: u32,
    pub show_window: u16,
    pub reserved2_size: u16,
    pub reserved2: *const u8,
    /// Standard input, output and error.
    pub std: [usize; 3],
}

impl StartupInfo {
    /// One with nothing set.
    pub const fn new() -> Self {
        StartupInfo {
            size: size_of::<Self>() as u32,
            reserved: 0,
            desktop: 0,
            title: 0,
            places: [0; 7],
            flags: 0,
            show_window: 0,
            reserved2_size: 0,
            reserved2: core::ptr::null(),
            std: [0; 3],
        }
    }
}

pub const STARTF_USESTDHANDLES: u32 = 0x100;

/// PROCESS_INFORMATION.
#[repr(C)]
#[derive(Default)]
pub struct ProcessInformation {
    pub process: usize,
    pub thread: usize,
    pub process_id: u32,
    pub thread_id: u32,
}

/// INPUT_RECORD, as it is for a key.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct KeyRecord {
    pub kind: u16,
    pub down: i32,
    pub repeat: u16,
    pub key: u16,
    pub scan: u16,
    pub character: u16,
    pub state: u32,
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetStdHandle(which: u32) -> usize;
    pub fn SetStdHandle(which: u32, handle: usize) -> i32;
    pub fn WriteFile(h: usize, buf: *const u8, n: u32, written: *mut u32, overlapped: usize) -> i32;
    pub fn ReadFile(h: usize, buf: *mut u8, n: u32, read: *mut u32, overlapped: usize) -> i32;
    pub fn CreateFileW(name: *const u16, access: u32, share: u32, sa: *const SecurityAttributes, disposition: u32, flags: u32, template: usize) -> usize;
    pub fn CloseHandle(h: usize) -> i32;
    pub fn SetFilePointerEx(h: usize, distance: i64, new: *mut i64, method: u32) -> i32;
    pub fn SetEndOfFile(h: usize) -> i32;
    pub fn GetFileType(h: usize) -> u32;
    pub fn GetFileSizeEx(h: usize, size: *mut i64) -> i32;
    pub fn FlushFileBuffers(h: usize) -> i32;
    pub fn GetLastError() -> u32;
    pub fn SetLastError(e: u32);
    pub fn GetProcessHeap() -> usize;
    pub fn HeapAlloc(heap: usize, flags: u32, n: usize) -> *mut u8;
    pub fn HeapFree(heap: usize, flags: u32, p: *mut u8) -> i32;
    pub fn HeapReAlloc(heap: usize, flags: u32, p: *mut u8, n: usize) -> *mut u8;
    pub fn HeapValidate(heap: usize, flags: u32, p: *const u8) -> i32;
    pub fn HeapSize(heap: usize, flags: u32, p: *const u8) -> usize;
    pub fn TlsAlloc() -> u32;
    pub fn TlsFree(index: u32) -> i32;
    pub fn TlsGetValue(index: u32) -> *mut c_void;
    pub fn TlsSetValue(index: u32, value: *mut c_void) -> i32;
    pub fn InitializeCriticalSection(cs: *mut CriticalSection);
    pub fn EnterCriticalSection(cs: *mut CriticalSection);
    pub fn TryEnterCriticalSection(cs: *mut CriticalSection) -> i32;
    pub fn LeaveCriticalSection(cs: *mut CriticalSection);
    pub fn DeleteCriticalSection(cs: *mut CriticalSection);
    pub fn RaiseException(code: u32, flags: u32, count: u32, args: *const usize);
    pub fn ExitProcess(code: u32) -> !;
    pub fn GetCommandLineA() -> *const u8;
    pub fn GetCommandLineW() -> *const u16;
    pub fn GetEnvironmentStringsW() -> *mut u16;
    pub fn FreeEnvironmentStringsW(block: *mut u16) -> i32;
    pub fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32;
    pub fn MultiByteToWideChar(cp: u32, flags: u32, s: *const u8, n: i32, w: *mut u16, wn: i32) -> i32;
    pub fn WideCharToMultiByte(cp: u32, flags: u32, w: *const u16, wn: i32, s: *mut u8, n: i32, default: *const u8, used: *mut i32) -> i32;
    pub fn DeleteFileW(name: *const u16) -> i32;
    pub fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    pub fn GetFileAttributesW(name: *const u16) -> u32;
    pub fn SetFileAttributesW(name: *const u16, attributes: u32) -> i32;
    pub fn GetFullPathNameW(name: *const u16, n: u32, buf: *mut u16, file_part: *mut *mut u16) -> u32;
    pub fn GetTempPathW(n: u32, buf: *mut u16) -> u32;
    pub fn GetDriveTypeW(root: *const u16) -> u32;
    pub fn GetLogicalDrives() -> u32;
    pub fn CreateDirectoryW(name: *const u16, sa: usize) -> i32;
    pub fn RemoveDirectoryW(name: *const u16) -> i32;
    pub fn GetCurrentDirectoryW(n: u32, buf: *mut u16) -> u32;
    pub fn SetCurrentDirectoryW(name: *const u16) -> i32;
    pub fn CreatePipe(read: *mut usize, write: *mut usize, sa: *const SecurityAttributes, size: u32) -> i32;
    pub fn PeekNamedPipe(h: usize, buf: *mut u8, n: u32, read: *mut u32, available: *mut u32, left: *mut u32) -> i32;
    pub fn GetCurrentProcess() -> usize;
    pub fn GetCurrentProcessId() -> u32;
    pub fn DuplicateHandle(from: usize, h: usize, to: usize, copy: *mut usize, access: u32, inherit: i32, options: u32) -> i32;
    pub fn GetConsoleMode(h: usize, mode: *mut u32) -> i32;
    pub fn SetConsoleMode(h: usize, mode: u32) -> i32;
    pub fn GetConsoleCP() -> u32;
    pub fn GetACP() -> u32;
    pub fn GetOEMCP() -> u32;
    pub fn GetNumberOfConsoleInputEvents(h: usize, n: *mut u32) -> i32;
    pub fn PeekConsoleInputW(h: usize, records: *mut KeyRecord, n: u32, read: *mut u32) -> i32;
    pub fn ReadConsoleInputW(h: usize, records: *mut KeyRecord, n: u32, read: *mut u32) -> i32;
    pub fn WriteConsoleA(h: usize, text: *const u8, n: u32, written: *mut u32, reserved: usize) -> i32;
    pub fn WriteConsoleW(h: usize, text: *const u16, n: u32, written: *mut u32, reserved: usize) -> i32;
    pub fn GetSystemTimeAsFileTime(ft: *mut u64);
    pub fn QueryPerformanceCounter(c: *mut i64) -> i32;
    pub fn QueryPerformanceFrequency(f: *mut i64) -> i32;
    pub fn GetModuleFileNameW(module: usize, buf: *mut u16, n: u32) -> u32;
    pub fn Sleep(ms: u32);
    pub fn IsProcessorFeaturePresent(feature: u32) -> i32;
    pub fn OutputDebugStringA(s: *const u8);
    pub fn LockFile(h: usize, offset: u32, offset_high: u32, n: u32, n_high: u32) -> i32;
    pub fn UnlockFile(h: usize, offset: u32, offset_high: u32, n: u32, n_high: u32) -> i32;
    pub fn GetEnvironmentVariableW(name: *const u16, buf: *mut u16, n: u32) -> u32;
    pub fn GetStartupInfoW(si: *mut StartupInfo);
    pub fn CreateProcessW(image: *const u16, line: *mut u16, process_sa: usize, thread_sa: usize, inherit: i32, flags: u32, environment: *const u16, folder: *const u16, si: *const StartupInfo, pi: *mut ProcessInformation) -> i32;
    pub fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    pub fn GetExitCodeProcess(h: usize, code: *mut u32) -> i32;
    pub fn CreateThread(sa: *mut c_void, stack: usize, start: unsafe extern "system" fn(*mut c_void) -> u32, parameter: *mut c_void, flags: u32, id: *mut u32) -> usize;
    pub fn ExitThread(code: u32) -> !;
}

pub const STD_INPUT_HANDLE: u32 = -10i32 as u32;
pub const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
pub const STD_ERROR_HANDLE: u32 = -12i32 as u32;
pub const INVALID_HANDLE_VALUE: usize = usize::MAX;
pub const CP_ACP: u32 = 0;
pub const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;
pub const FILE_TYPE_DISK: u32 = 1;
pub const FILE_TYPE_CHAR: u32 = 2;
pub const FILE_TYPE_PIPE: u32 = 3;

/// A NUL-terminated narrow string in the ANSI code page as NUL-terminated
/// UTF-16 (file names and environment strings).
///
/// # Safety
/// `s` must be a NUL-terminated string.
pub unsafe fn ansi_to_wide(s: *const u8) -> alloc::vec::Vec<u16> {
    // SAFETY: the caller's string; -1 includes the terminator.
    let n = unsafe { MultiByteToWideChar(CP_ACP, 0, s, -1, core::ptr::null_mut(), 0) };
    let mut w = alloc::vec![0u16; n.max(1) as usize];
    if n > 0 {
        // SAFETY: `w` has room for `n` units.
        unsafe { MultiByteToWideChar(CP_ACP, 0, s, -1, w.as_mut_ptr(), n) };
    }
    w
}

/// UTF-16 (`n` units, no terminator needed) in the ANSI code page, with a
/// terminator.
pub fn wide_to_ansi(w: &[u16]) -> alloc::vec::Vec<u8> {
    if w.is_empty() {
        return alloc::vec![0];
    }
    // SAFETY: valid buffers.
    let n = unsafe { WideCharToMultiByte(CP_ACP, 0, w.as_ptr(), w.len() as i32, core::ptr::null_mut(), 0, core::ptr::null(), core::ptr::null_mut()) };
    let mut s = alloc::vec![0u8; n.max(0) as usize + 1];
    // SAFETY: `s` has room for `n` bytes and the terminator.
    unsafe { WideCharToMultiByte(CP_ACP, 0, w.as_ptr(), w.len() as i32, s.as_mut_ptr(), n, core::ptr::null(), core::ptr::null_mut()) };
    s
}

/// The length of a NUL-terminated string.
///
/// # Safety
/// `s` must be a NUL-terminated string.
pub unsafe fn cstr_len(s: *const u8) -> usize {
    let mut n = 0;
    // SAFETY: the caller's contract.
    while unsafe { *s.add(n) } != 0 {
        n += 1;
    }
    n
}

/// A NUL-terminated string as a slice (without the terminator).
///
/// # Safety
/// `s` must be a NUL-terminated string that outlives the slice.
pub unsafe fn cstr<'a>(s: *const u8) -> &'a [u8] {
    // SAFETY: the caller's contract.
    unsafe { core::slice::from_raw_parts(s, cstr_len(s)) }
}

/// A lock around a critical section that initialises itself on first use.
pub struct Lock {
    cs: core::cell::UnsafeCell<CriticalSection>,
    ready: core::sync::atomic::AtomicU8,
}

// SAFETY: the critical section serialises access.
unsafe impl Sync for Lock {}

impl Lock {
    pub const fn new() -> Self {
        Lock { cs: core::cell::UnsafeCell::new(CriticalSection::new()), ready: core::sync::atomic::AtomicU8::new(0) }
    }

    fn get(&self) -> *mut CriticalSection {
        use core::sync::atomic::Ordering::*;
        if self.ready.load(Acquire) != 2 {
            if self.ready.compare_exchange(0, 1, AcqRel, Acquire).is_ok() {
                // SAFETY: only this thread initialises it.
                unsafe { InitializeCriticalSection(self.cs.get()) };
                self.ready.store(2, Release);
            } else {
                while self.ready.load(Acquire) != 2 {
                    core::hint::spin_loop();
                }
            }
        }
        self.cs.get()
    }

    pub fn enter(&self) {
        // SAFETY: an initialised critical section.
        unsafe { EnterCriticalSection(self.get()) };
    }

    /// Takes the lock unless another thread has it (or is initialising it:
    /// a thread that was ended there never gets done).
    pub fn try_enter(&self) -> bool {
        // SAFETY: an initialised critical section.
        self.ready.load(core::sync::atomic::Ordering::Acquire) != 1 && unsafe { TryEnterCriticalSection(self.get()) } != 0
    }

    pub fn leave(&self) {
        // SAFETY: as above; the caller holds it.
        unsafe { LeaveCriticalSection(self.get()) };
    }

    pub fn with<R>(&self, f: impl FnOnce() -> R) -> R {
        self.enter();
        let r = f();
        self.leave();
        r
    }
}
