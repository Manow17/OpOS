//! kernel32's, user32's and dwmapi's functions.

pub type Rect = [i32; 4]; // left, top, right, bottom

pub const INVALID_HANDLE: usize = usize::MAX;

/// MONITORINFOEXW.
#[repr(C)]
pub struct Monitor {
    pub size: u32,
    pub whole: Rect,
    pub work: Rect,
    pub flags: u32,
    pub device: [u16; 32],
}

/// DEVMODEW as far as displays go; what lies between is not looked at.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Mode {
    pub device: [u16; 32],
    pub version: [u16; 2],
    pub size: u16,
    pub extra: u16,
    pub others: [u32; 25],
    pub width: u32,
    pub height: u32,
    pub flags: u32,
    pub hertz: u32,
    pub rest: [u32; 8],
}

/// MSG.
#[repr(C)]
pub struct Message {
    pub window: usize,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub place: [i32; 2],
}

/// MEMORYSTATUSEX.
#[repr(C)]
#[derive(Default)]
struct MemoryStatus {
    length: u32,
    load: u32,
    physical: u64,
    others: [u64; 6],
}

pub type OnMonitor = unsafe extern "system" fn(monitor: usize, dc: usize, place: *const Rect, param: isize) -> i32;
pub type Hook = unsafe extern "system" fn(code: i32, wparam: usize, lparam: isize) -> isize;
pub type OnWait = unsafe extern "system" fn(context: *const core::ffi::c_void, timed_out: u8);

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GlobalMemoryStatusEx(out: *mut MemoryStatus) -> i32;
    fn DuplicateHandle(from: usize, handle: usize, to: usize, out: *mut usize, access: u32, inherit: i32, options: u32) -> i32;
    pub safe fn GetCurrentProcess() -> usize;
    pub safe fn GetCurrentProcessId() -> u32;
    pub safe fn GetCurrentThreadId() -> u32;
    pub fn CreateEventW(security: usize, manual: i32, initial: i32, name: usize) -> usize;
    pub fn CreateSemaphoreW(security: usize, initial: i32, most: i32, name: usize) -> usize;
    pub fn ReleaseSemaphore(semaphore: usize, count: i32, before: *mut i32) -> i32;
    pub fn RegisterWaitForSingleObject(out: *mut usize, handle: usize, call: OnWait, context: *const core::ffi::c_void, ms: u32, flags: u32) -> i32;
    pub fn UnregisterWaitEx(wait: usize, done: usize) -> i32;
    pub fn CloseHandle(handle: usize) -> i32;
}

#[link(name = "dwmapi", kind = "raw-dylib")]
unsafe extern "system" {
    /// Returns when the next frame begins.
    pub safe fn DwmFlush() -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub safe fn IsWindow(window: usize) -> i32;
    pub safe fn GetForegroundWindow() -> usize;
    pub safe fn SetForegroundWindow(window: usize) -> i32;
    pub safe fn GetAncestor(window: usize, which: u32) -> usize;
    pub safe fn GetMenu(window: usize) -> usize;
    pub safe fn MonitorFromWindow(window: usize, or: u32) -> usize;
    pub fn GetWindowThreadProcessId(window: usize, process: *mut u32) -> u32;
    pub fn GetClientRect(window: usize, out: *mut Rect) -> i32;
    pub fn GetWindowRect(window: usize, out: *mut Rect) -> i32;
    pub fn GetWindowLongW(window: usize, which: i32) -> u32;
    pub fn SetWindowLongW(window: usize, which: i32, value: u32) -> u32;
    pub fn SetWindowPos(window: usize, after: isize, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
    pub fn AdjustWindowRectEx(place: *mut Rect, style: u32, menu: i32, more: u32) -> i32;
    pub fn EnumDisplayMonitors(dc: usize, clip: usize, call: OnMonitor, param: isize) -> i32;
    pub fn GetMonitorInfoW(monitor: usize, out: *mut Monitor) -> i32;
    pub fn EnumDisplaySettingsW(device: *const u16, which: u32, out: *mut Mode) -> i32;
    pub fn SetWindowsHookExW(kind: i32, call: Hook, module: usize, thread: u32) -> usize;
    pub fn UnhookWindowsHookEx(hook: usize) -> i32;
    pub fn CallNextHookEx(hook: usize, code: i32, wparam: usize, lparam: isize) -> isize;
}

/// Bytes of memory in the machine.
pub fn physical_memory() -> u64 {
    let mut status = MemoryStatus { length: size_of::<MemoryStatus>() as u32, ..MemoryStatus::default() };
    // SAFETY: a structure of the size it says.
    unsafe { GlobalMemoryStatusEx(&mut status) };
    status.physical
}

/// Another handle of this process for the same object; 0 if there is none.
pub fn duplicate(handle: usize) -> usize {
    const SAME_ACCESS: u32 = 2;
    let (process, mut out) = (GetCurrentProcess(), 0);
    // SAFETY: plain values and an out value.
    unsafe { DuplicateHandle(process, handle, process, &mut out, 0, 0, SAME_ACCESS) };
    out
}

/// The window's thread, if this process has the window.
pub fn thread_of(window: usize) -> Option<u32> {
    let mut process = 0;
    // SAFETY: a valid out value; any number may be asked about.
    let thread = unsafe { GetWindowThreadProcessId(window, &mut process) };
    (thread != 0 && process == GetCurrentProcessId()).then_some(thread)
}

/// The size of a window's client area.
pub fn client(window: usize) -> [u32; 2] {
    let mut r = [0; 4];
    // SAFETY: a valid out value, which stays zero for no window.
    unsafe { GetClientRect(window, &mut r) };
    [r[2] - r[0], r[3] - r[1]].map(|n| n.max(0) as u32)
}
