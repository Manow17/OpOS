//! What dinput8 calls in kernel32 and user32, and its threads.

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> usize;
    fn GetProcAddress(module: usize, name: *const u8) -> usize;
    pub fn GetModuleHandleExW(flags: u32, address: usize, module: *mut usize) -> i32;
    pub fn FreeLibraryAndExitThread(module: usize, code: u32) -> !;
    pub fn CreateThread(security: usize, stack: usize, start: unsafe extern "system" fn(usize) -> u32, param: usize, flags: u32, id: *mut u32) -> usize;
    pub fn CreateEventW(security: usize, manual: i32, set: i32, name: *const u16) -> usize;
    pub fn SetEvent(event: usize) -> i32;
    pub fn WaitForSingleObject(object: usize, ms: u32) -> u32;
    pub fn CloseHandle(object: usize) -> i32;
    pub fn GetCurrentThreadId() -> u32;
    pub fn AcquireSRWLockExclusive(lock: *mut usize);
    pub fn ReleaseSRWLockExclusive(lock: *mut usize);
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtResetEvent(event: usize, before: *mut i32) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetForegroundWindow() -> usize;
    pub fn GetAncestor(window: usize, what: u32) -> usize;
    pub fn GetDesktopWindow() -> usize;
    pub fn IsWindow(window: usize) -> i32;
    pub fn ShowCursor(show: i32) -> i32;
    pub fn GetCursorPos(point: *mut [i32; 2]) -> i32;
    pub fn SetCursorPos(x: i32, y: i32) -> i32;
    pub fn GetWindowRect(window: usize, rect: *mut [i32; 4]) -> i32;
    pub fn RegisterClassExW(class: *const WindowClass) -> u16;
    pub fn UnregisterClassW(name: *const u16, module: usize) -> i32;
    pub fn CreateWindowExW(
        ex_style: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, width: i32, height: i32, parent: usize, menu: usize,
        module: usize, param: usize,
    ) -> usize;
    pub fn DestroyWindow(window: usize) -> i32;
    pub fn DefWindowProcW(window: usize, message: u32, wparam: usize, lparam: isize) -> isize;
    pub fn GetMessageW(message: *mut Message, window: usize, first: u32, last: u32) -> i32;
    pub fn DispatchMessageW(message: *const Message) -> isize;
    pub fn PostQuitMessage(code: i32);
    pub fn SendMessageW(window: usize, message: u32, wparam: usize, lparam: isize) -> isize;
    pub fn PostMessageW(window: usize, message: u32, wparam: usize, lparam: isize) -> i32;
    pub fn GetMessageTime() -> i32;
    pub fn GetAsyncKeyState(key: i32) -> i16;
    pub fn MapVirtualKeyW(code: u32, map: u32) -> u32;
}

/// A function of user32's that may not be there: raw input comes with Phase
/// 7 piece 13, and until then no key and no motion arrives. (Then these two
/// become imports as the others are.)
fn user32(name: &core::ffi::CStr) -> Option<usize> {
    const USER32: [u16; 11] = wide("user32.dll");
    // SAFETY: user32 is loaded, as this DLL imports from it.
    let address = unsafe { GetProcAddress(GetModuleHandleW(USER32.as_ptr()), name.as_ptr().cast()) };
    (address != 0).then_some(address)
}

/// # Safety
/// `devices` points at `count` structures.
#[allow(non_snake_case)]
pub unsafe fn RegisterRawInputDevices(devices: *const RawDevice, count: u32, size: u32) -> i32 {
    type Register = unsafe extern "system" fn(*const RawDevice, u32, u32) -> i32;
    let Some(f) = user32(c"RegisterRawInputDevices") else { return 0 };
    // SAFETY: that function's type, and the caller's contract.
    unsafe { core::mem::transmute::<usize, Register>(f)(devices, count, size) }
}

/// # Safety
/// `data` has room for `size` bytes.
#[allow(non_snake_case)]
pub unsafe fn GetRawInputData(input: isize, command: u32, data: *mut RawInput, size: *mut u32, header: u32) -> u32 {
    type Get = unsafe extern "system" fn(isize, u32, *mut RawInput, *mut u32, u32) -> u32;
    let Some(f) = user32(c"GetRawInputData") else { return u32::MAX };
    // SAFETY: that function's type, and the caller's contract.
    unsafe { core::mem::transmute::<usize, Get>(f)(input, command, data, size, header) }
}

pub const GA_ROOT: u32 = 2;
pub const HWND_MESSAGE: usize = usize::MAX - 2;

/// WNDCLASSEXW.
#[repr(C)]
#[derive(Default)]
pub struct WindowClass {
    pub size: u32,
    pub style: u32,
    pub procedure: usize,
    pub class_extra: i32,
    pub window_extra: i32,
    pub module: usize,
    pub icon: usize,
    pub cursor: usize,
    pub background: usize,
    pub menu: usize,
    pub name: usize,
    pub small_icon: usize,
}

/// MSG.
#[repr(C)]
#[derive(Default)]
pub struct Message {
    pub window: usize,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub point: [i32; 2],
}

/// RAWINPUTDEVICE.
#[repr(C)]
pub struct RawDevice {
    pub page: u16,
    pub usage: u16,
    pub flags: u32,
    pub window: usize,
}

/// RAWINPUT for a mouse or a keyboard; the device's part is read by its
/// kind.
#[repr(C)]
#[derive(Default)]
pub struct RawInput {
    pub kind: u32,
    pub size: u32,
    pub device: usize,
    pub wparam: usize,
    /// RAWMOUSE (24 bytes) or RAWKEYBOARD (16).
    pub data: [u16; 12],
}

/// `text` as a zero-terminated constant for the W functions.
pub const fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut out = [0; N];
    let bytes = text.as_bytes();
    assert!(bytes.len() < N);
    let mut i = 0;
    while i < bytes.len() {
        out[i] = bytes[i] as u16;
        i += 1;
    }
    out
}

/// Whether a handle is an event's: only an event can be reset. One that was
/// set is set again at once.
pub fn is_event(handle: usize) -> bool {
    let mut before = 0;
    // SAFETY: the calls check the handle; `before` takes the old state.
    unsafe {
        let reset = NtResetEvent(handle, &mut before) >= 0;
        if reset && before != 0 {
            SetEvent(handle);
        }
        reset
    }
}

/// Whether `module` is a loaded module's handle: its base address.
pub fn is_module(module: usize) -> bool {
    let mut found = 0;
    // GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT | _FROM_ADDRESS.
    // SAFETY: an address that is only looked up.
    unsafe { GetModuleHandleExW(6, module, &mut found) != 0 && found == module }
}

/// This DLL.
pub fn module() -> usize {
    let mut module = 0;
    // GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT | _FROM_ADDRESS.
    // SAFETY: the address of a function of this DLL.
    unsafe { GetModuleHandleExW(6, module_address(), &mut module) };
    module
}

fn module_address() -> usize {
    module as *const () as usize
}

/// Starts `body` on a thread that keeps this DLL loaded until it is over.
pub fn thread(body: unsafe extern "system" fn(usize) -> u32, param: usize) -> bool {
    // SAFETY: plain calls; the address is one of this DLL's.
    unsafe {
        let mut module = 0;
        // GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: with a reference.
        if GetModuleHandleExW(4, body as usize, &mut module) == 0 {
            return false;
        }
        let handle = CreateThread(0, 0, body, param, 0, core::ptr::null_mut());
        if handle == 0 {
            return false;
        }
        CloseHandle(handle);
        true
    }
}

/// How a `thread` ends: gives its reference on the DLL back.
pub fn end_thread() -> ! {
    // SAFETY: the reference `thread` took.
    unsafe { FreeLibraryAndExitThread(module(), 0) }
}
