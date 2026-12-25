//! What dwmapi calls (kernel32, user32, win32u) and its errors.

use opos_winabi::user as abi;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn CloseHandle(handle: usize) -> i32;
    pub fn GetModuleHandleW(name: *const u16) -> *const u8;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetAncestor(window: usize, which: u32) -> usize;
    pub fn GetWindowRect(window: usize, rect: *mut [i32; 4]) -> i32;
    pub fn GetWindowLongW(window: usize, index: i32) -> i32;
}

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtUserShell(op: usize, window: usize, a: usize, b: usize, out: usize) -> i32;
    pub fn OpOpenDisplay(handle: *mut usize, flags: u32, info: *mut u8, size: u32) -> i32;
    pub fn OpQueryDisplay(handle: usize, class: u32, out: *mut u8, size: u32, out_size: *mut u32) -> i32;
    pub fn OpWaitForFrame(handle: usize, after: u64, info: *mut u8, timeout: *const i64) -> i32;
}

pub const S_OK: i32 = 0;
pub const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
pub const E_ACCESSDENIED: i32 = 0x8007_0005_u32 as i32;
/// HRESULT_FROM_WIN32(ERROR_INVALID_HANDLE).
pub const E_HANDLE: i32 = 0x8007_0006_u32 as i32;
pub const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
/// HRESULT_FROM_WIN32(ERROR_INSUFFICIENT_BUFFER).
pub const E_TOO_SMALL: i32 = 0x8007_007A_u32 as i32;
/// What Windows says of a DWM_TIMING_INFO of another size.
pub const WRONG_SIZE: i32 = 0x8898_0090_u32 as i32;
pub const DWM_E_COMPOSITIONDISABLED: i32 = 0x8026_3001_u32 as i32;

const GA_ROOT: u32 = 2;

/// Whether `window` is a top-level window, the only kind that has a frame
/// of the compositor's.
pub fn is_top(window: usize) -> bool {
    // SAFETY: a plain call.
    window != 0 && unsafe { GetAncestor(window, GA_ROOT) } == window
}

/// NtUserShell; None if the kernel refuses.
fn shell(op: u32, window: usize, a: u32) -> Option<u32> {
    let mut out = 0_u64;
    // SAFETY: the kernel checks the arguments; `out` is a local.
    let status = unsafe { NtUserShell(op as usize, window, a as usize, 0, &raw mut out as usize) };
    (status >= 0).then_some(out as u32)
}

/// The desktop's settings (`user::DS_*`).
pub fn desktop() -> u32 {
    shell(abi::SH_DESKTOP, 0, 0).unwrap_or(0)
}

/// Changes how the compositor shows a window of this process's: the bits in
/// `mask` become those of `bits`.
pub fn compose(window: usize, mask: u32, bits: u32) -> i32 {
    let Some(old) = shell(abi::SH_GET_COMPOSE, window, 0) else { return E_HANDLE };
    let new = old & !mask | bits & mask;
    if new == old || shell(abi::SH_SET_COMPOSE, window, new).is_some() { S_OK } else { E_ACCESSDENIED }
}
