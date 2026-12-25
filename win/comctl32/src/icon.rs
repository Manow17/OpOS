//! Icons in the size that is wanted, from a module, the system or a file.
//!
//! Measured: without a module a number is one of the system's icons and a
//! text a file; every failure gives no icon.

use crate::E_INVALIDARG;

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadImageW(module: usize, name: *const u16, kind: u32, cx: i32, cy: i32, flags: u32) -> usize;
    fn GetSystemMetrics(which: i32) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn SetLastError(e: u32);
}

/// The last error as a HRESULT.
fn failure() -> i32 {
    const E_FAIL: u32 = 0x8000_4005;
    // SAFETY: a plain call.
    let e = unsafe { GetLastError() };
    (if e == 0 { E_FAIL } else { 0x8007_0000 | (e & 0xFFFF) }) as i32
}

/// # Safety
/// `name` is null, a number or a string with a NUL, `out` is null or takes a
/// handle.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadIconWithScaleDown(module: usize, name: *const u16, cx: i32, cy: i32, out: *mut usize) -> i32 {
    const IMAGE_ICON: u32 = 1;
    const LR_LOADFROMFILE: u32 = 0x10;
    if out.is_null() {
        return E_INVALIDARG;
    }
    let from_file = module == 0 && name.addr() >> 16 != 0;
    // SAFETY: the caller's word.
    unsafe {
        out.write(0);
        if name.is_null() || cx < 0 || cy < 0 {
            return E_INVALIDARG;
        }
        SetLastError(0);
        let icon = LoadImageW(module, name, IMAGE_ICON, cx, cy, if from_file { LR_LOADFROMFILE } else { 0 });
        out.write(icon);
        if icon == 0 { failure() } else { 0 }
    }
}

/// LoadIconMetric: the size of small icons, or of large ones.
///
/// # Safety
/// As of [`LoadIconWithScaleDown`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadIconMetric(module: usize, name: *const u16, metric: i32, out: *mut usize) -> i32 {
    /// SM_CXSMICON and SM_CXICON; the height's follows each.
    const METRICS: [i32; 2] = [49, 11];
    let Some(&width) = usize::try_from(metric).ok().and_then(|m| METRICS.get(m)) else {
        if !out.is_null() {
            // SAFETY: the caller's place.
            unsafe { out.write(0) };
        }
        return E_INVALIDARG;
    };
    // SAFETY: plain calls; the caller's word.
    unsafe { LoadIconWithScaleDown(module, name, GetSystemMetrics(width), GetSystemMetrics(width + 1), out) }
}
