//! What ties OpenGL to DCs: nothing can be tied, each function says so with
//! the error Windows has for a DC without a pixel format.

use core::ffi::c_void;

const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_PROC_NOT_FOUND: u32 = 127;
const ERROR_INVALID_PIXEL_FORMAT: u32 = 2000;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    safe fn SetLastError(error: u32);
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    safe fn GetObjectType(object: usize) -> u32;
}

/// OBJ_DC and OBJ_MEMDC.
const DC: u32 = 3;
const MEMORY_DC: u32 = 10;

/// 0, whatever that means, and why.
fn refuse(error: u32) -> i32 {
    SetLastError(error);
    0
}

fn is_dc(dc: usize) -> bool {
    matches!(GetObjectType(dc), DC | MEMORY_DC)
}

/// The DC has no format, or is none.
fn no_format(dc: usize) -> i32 {
    refuse(if is_dc(dc) { ERROR_INVALID_PIXEL_FORMAT } else { ERROR_INVALID_HANDLE })
}

// -------------------------------------------------- pixel formats ----

#[unsafe(no_mangle)]
pub extern "system" fn wglChoosePixelFormat(dc: usize, _wanted: *const c_void) -> i32 {
    no_format(dc)
}

#[unsafe(no_mangle)]
pub extern "system" fn wglDescribePixelFormat(dc: usize, _format: i32, _size: u32, _to: *mut c_void) -> i32 {
    no_format(dc)
}

/// The one function here that does not look whether the DC is one.
#[unsafe(no_mangle)]
pub extern "system" fn wglGetPixelFormat(_dc: usize) -> i32 {
    refuse(ERROR_INVALID_PIXEL_FORMAT)
}

/// There is no format to set: each number is a wrong one.
#[unsafe(no_mangle)]
pub extern "system" fn wglSetPixelFormat(dc: usize, _format: i32, _wanted: *const c_void) -> i32 {
    refuse(if is_dc(dc) { ERROR_INVALID_PARAMETER } else { ERROR_INVALID_HANDLE })
}

/// Nothing to swap: a DC in memory takes that, others do not.
#[unsafe(no_mangle)]
pub extern "system" fn wglSwapBuffers(dc: usize) -> i32 {
    if GetObjectType(dc) == MEMORY_DC { 1 } else { refuse(ERROR_INVALID_HANDLE) }
}

/// WGLSWAP.
#[repr(C)]
pub struct Swap {
    dc: usize,
    flags: u32,
}

/// The most DCs in one call.
const SWAPS: u32 = 16;

/// One bit for each DC that was swapped.
///
/// # Safety
/// `swaps` has `count` DCs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn wglSwapMultipleBuffers(count: u32, swaps: *const Swap) -> u32 {
    if count > SWAPS {
        const ERROR_INVALID_FUNCTION: u32 = 1;
        return refuse(ERROR_INVALID_FUNCTION) as u32;
    }
    // SAFETY: the caller's word.
    let swapped = |i: u32| wglSwapBuffers(unsafe { (*swaps.add(i as usize)).dc }) as u32;
    (0..count).map(|i| swapped(i) << i).sum()
}

// ------------------------------------------------------- contexts ----

#[unsafe(no_mangle)]
pub extern "system" fn wglCreateContext(dc: usize) -> usize {
    no_format(dc) as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn wglCreateLayerContext(dc: usize, _layer: i32) -> usize {
    no_format(dc) as usize
}

/// No handle is a context's.
#[unsafe(no_mangle)]
pub extern "system" fn wglDeleteContext(_context: usize) -> i32 {
    refuse(ERROR_INVALID_HANDLE)
}

/// Even to have none, which is so already, fails without a context on
/// Windows.
#[unsafe(no_mangle)]
pub extern "system" fn wglMakeCurrent(_dc: usize, _context: usize) -> i32 {
    refuse(ERROR_INVALID_HANDLE)
}

#[unsafe(no_mangle)]
pub extern "system" fn wglCopyContext(_from: usize, _to: usize, _what: u32) -> i32 {
    refuse(ERROR_INVALID_HANDLE)
}

#[unsafe(no_mangle)]
pub extern "system" fn wglShareLists(_with: usize, _new: usize) -> i32 {
    refuse(ERROR_INVALID_HANDLE)
}

#[unsafe(no_mangle)]
pub extern "system" fn wglGetCurrentContext() -> usize {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn wglGetCurrentDC() -> usize {
    0
}

/// Extensions belong to a context.
#[unsafe(no_mangle)]
pub extern "system" fn wglGetProcAddress(_name: *const u8) -> usize {
    refuse(ERROR_INVALID_HANDLE) as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn wglGetDefaultProcAddress(_name: *const u8) -> usize {
    refuse(ERROR_PROC_NOT_FOUND) as usize
}

// ---------------------------------------------------- layers, fonts ----

#[unsafe(no_mangle)]
pub extern "system" fn wglSwapLayerBuffers(_dc: usize, _planes: u32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn wglDescribeLayerPlane(dc: usize, _format: i32, _layer: i32, _size: u32, _to: *mut c_void) -> i32 {
    refuse(if is_dc(dc) { ERROR_INVALID_PARAMETER } else { ERROR_INVALID_HANDLE })
}

/// No colours were read.
#[unsafe(no_mangle)]
pub extern "system" fn wglGetLayerPaletteEntries(_dc: usize, _layer: i32, _first: i32, _count: i32, _to: *mut u32) -> i32 {
    0
}

/// No colours were set.
#[unsafe(no_mangle)]
pub extern "system" fn wglSetLayerPaletteEntries(_dc: usize, _layer: i32, _first: i32, _count: i32, _from: *const u32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn wglRealizeLayerPalette(_dc: usize, _layer: i32, _realize: i32) -> i32 {
    0
}

/// Glyphs become a context's display lists.
#[unsafe(no_mangle)]
pub extern "system" fn wglUseFontBitmapsA(_dc: usize, _first: u32, _count: u32, _lists: u32) -> i32 {
    refuse(ERROR_INVALID_HANDLE)
}

#[unsafe(no_mangle)]
pub extern "system" fn wglUseFontBitmapsW(dc: usize, first: u32, count: u32, lists: u32) -> i32 {
    wglUseFontBitmapsA(dc, first, count, lists)
}

#[unsafe(no_mangle)]
pub extern "system" fn wglUseFontOutlinesA(
    _dc: usize,
    _first: u32,
    _count: u32,
    _lists: u32,
    _deviation: f32,
    _extrusion: f32,
    _format: i32,
    _metrics: *mut c_void,
) -> i32 {
    refuse(ERROR_INVALID_HANDLE)
}

#[unsafe(no_mangle)]
pub extern "system" fn wglUseFontOutlinesW(
    dc: usize,
    first: u32,
    count: u32,
    lists: u32,
    deviation: f32,
    extrusion: f32,
    format: i32,
    metrics: *mut c_void,
) -> i32 {
    wglUseFontOutlinesA(dc, first, count, lists, deviation, extrusion, format, metrics)
}
