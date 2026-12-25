//! Buffered painting: a program draws into a bitmap of ours, which goes to
//! its DC in one piece at the end.
//!
//! Measured on Windows 11 (win/tests/c/uxbuffer.c): the buffer is cleared,
//! its DC has the target's coordinates (the window origin is the rectangle's
//! corner); a DIB's rows are its width apart, a monochrome one's are rounded
//! up to 32 pixels; only DIBs of 32 bits have bits and an alpha to set; the
//! excluded rectangle is not updated. Each thread counts its
//! BufferedPaintInit calls, and painting works without any.
//!
//! Left out: blending the buffer over the target (gdi32 has no AlphaBlend
//! yet) and animations: both begin with null, for which programs paint
//! directly.

use crate::sys::*;
use alloc::vec::Vec;
use core::ptr::null_mut;

const SRCCOPY: u32 = 0x00CC_0020;
const BLACKNESS: u32 = 0x0000_0042;

/// BP_BUFFERFORMAT.
const BPBF_COMPATIBLEBITMAP: u32 = 0;
const BPBF_DIB: u32 = 1;
const BPBF_TOPDOWNDIB: u32 = 2;
const BPBF_TOPDOWNMONODIB: u32 = 3;

/// BP_PAINTPARAMS.
#[repr(C)]
pub struct Params {
    size: u32,
    flags: u32,
    exclude: *const Rect,
    blend: *const u8,
}

struct Buffer {
    id: usize,
    target: usize,
    rect: Rect,
    exclude: Option<Rect>,
    dc: usize,
    bitmap: usize,
    /// The bitmap the DC came with.
    former: usize,
    /// The pixels of a DIB (0: not one).
    bits: usize,
    /// Pixels from row to row of a DIB.
    row: i32,
    format: u32,
}

struct Buffers {
    last: usize,
    open: Vec<Buffer>,
    /// The threads that called BufferedPaintInit, once for every call.
    threads: Vec<u32>,
}

static BUFFERS: Lock<Buffers> = Lock::new(Buffers { last: 0, open: Vec::new(), threads: Vec::new() });

/// A fact of an open buffer.
fn with<T>(id: usize, f: impl FnOnce(&Buffer) -> T) -> Option<T> {
    BUFFERS.lock().open.iter().find(|b| b.id == id).map(f)
}

/// BITMAPINFO with two colours; `height` is negative for a top-down one.
fn bitmap_info(width: i32, height: i32, mono: bool) -> [u32; 12] {
    let bits = if mono { 1 } else { 32 };
    // A monochrome buffer's 0 is white.
    [40, width as u32, height as u32, 1 | bits << 16, 0, 0, 0, 0, 0, 0, 0x00FF_FFFF, 0]
}

impl Buffer {
    fn width(&self) -> i32 {
        self.rect[2] - self.rect[0]
    }

    fn height(&self) -> i32 {
        self.rect[3] - self.rect[1]
    }

    /// Makes the bitmap and its DC.
    fn make(target: usize, rect: Rect, format: u32, exclude: Option<Rect>) -> Option<Buffer> {
        let mut b = Buffer { id: 0, target, rect, exclude, dc: 0, bitmap: 0, former: 0, bits: 0, row: 0, format };
        let (width, height) = (b.width(), b.height());
        let mut bits = null_mut();
        // SAFETY: plain calls; the DIB's description and `bits` are locals.
        unsafe {
            b.dc = CreateCompatibleDC(target);
            b.bitmap = match format {
                BPBF_COMPATIBLEBITMAP => CreateCompatibleBitmap(target, width, height),
                BPBF_DIB | BPBF_TOPDOWNDIB | BPBF_TOPDOWNMONODIB => {
                    let mono = format == BPBF_TOPDOWNMONODIB;
                    b.row = if mono { (width + 31) & !31 } else { width };
                    let info = bitmap_info(b.row, if format == BPBF_DIB { height } else { -height }, mono);
                    CreateDIBSection(target, info.as_ptr().cast(), 0, &mut bits, 0, 0)
                }
                _ => 0,
            };
            b.bits = bits as usize;
            if b.dc == 0 || b.bitmap == 0 {
                b.free();
                return None;
            }
            b.former = SelectObject(b.dc, b.bitmap);
            SetWindowOrgEx(b.dc, rect[0], rect[1], null_mut());
        }
        b.clear(None);
        Some(b)
    }

    /// The part of `rect` (target coordinates; None: all) inside the buffer,
    /// from its corner.
    fn inside(&self, rect: Option<Rect>) -> Rect {
        let r = rect.unwrap_or(self.rect);
        let [x, y, ..] = self.rect;
        [(r[0] - x).max(0), (r[1] - y).max(0), (r[2] - x).min(self.width()), (r[3] - y).min(self.height())]
    }

    /// Changes the pixels of a 32-bit DIB in `rect`; false for others.
    fn change(&self, rect: Option<Rect>, f: impl Fn(u32) -> u32) -> bool {
        if self.bits == 0 || self.format == BPBF_TOPDOWNMONODIB {
            return false;
        }
        let [left, top, right, bottom] = self.inside(rect);
        // SAFETY: a plain call: what was drawn before is in the bits then.
        unsafe { GdiFlush() };
        for y in top..bottom {
            let y = if self.format == BPBF_DIB { self.height() - 1 - y } else { y };
            for x in left..right {
                // SAFETY: a pixel inside the DIB, which lives as long as
                // the buffer.
                unsafe {
                    let p = (self.bits as *mut u32).add(y as usize * self.row as usize + x as usize);
                    p.write(f(p.read()));
                }
            }
        }
        true
    }

    fn clear(&self, rect: Option<Rect>) {
        if !self.change(rect, |_| 0) {
            let [left, top, right, bottom] = self.inside(rect);
            // BLACKNESS is zeros, whatever colour the bitmap has for them.
            // SAFETY: a plain call.
            unsafe { PatBlt(self.dc, left + self.rect[0], top + self.rect[1], right - left, bottom - top, BLACKNESS) };
        }
    }

    /// Copies the buffer to its target.
    fn update(&self) {
        let [left, top, ..] = self.rect;
        // SAFETY: plain calls; the target gets its clip region back.
        unsafe {
            let saved = SaveDC(self.target);
            if let Some([l, t, r, b]) = self.exclude {
                ExcludeClipRect(self.target, l, t, r, b);
            }
            BitBlt(self.target, left, top, self.width(), self.height(), self.dc, left, top, SRCCOPY);
            RestoreDC(self.target, saved);
        }
    }

    fn free(self) {
        // SAFETY: the DC and the bitmap are this buffer's (or 0).
        unsafe {
            if self.former != 0 {
                SelectObject(self.dc, self.former);
            }
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

/// BufferedPaintInit.
#[unsafe(no_mangle)]
pub extern "system" fn BufferedPaintInit() -> i32 {
    // SAFETY: a plain call.
    let thread = unsafe { GetCurrentThreadId() };
    BUFFERS.lock().threads.push(thread);
    S_OK
}

/// BufferedPaintUnInit.
#[unsafe(no_mangle)]
pub extern "system" fn BufferedPaintUnInit() -> i32 {
    // SAFETY: a plain call.
    let thread = unsafe { GetCurrentThreadId() };
    let mut buffers = BUFFERS.lock();
    let Some(at) = buffers.threads.iter().position(|&t| t == thread) else { return E_FAIL };
    buffers.threads.swap_remove(at);
    S_OK
}

/// Forgets the calls of BufferedPaintInit of a thread that ends.
pub fn forget_thread() {
    // SAFETY: a plain call.
    let thread = unsafe { GetCurrentThreadId() };
    BUFFERS.lock().threads.retain(|&t| t != thread);
}

/// BeginBufferedPaint: null if there is nothing to paint or the buffer
/// would have to be blended.
///
/// # Safety
/// The pointers are null or valid: a RECT, a BP_PAINTPARAMS, an HDC.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BeginBufferedPaint(target: usize, rect: *const Rect, format: u32, params: *const Params, dc: *mut usize) -> usize {
    if dc.is_null() {
        return 0;
    }
    // SAFETY: the caller's pointers.
    let (rect, exclude) = unsafe {
        dc.write(0);
        let mut exclude = None;
        if !params.is_null() {
            let p = params.read_unaligned();
            if p.size as usize != size_of::<Params>() || !p.blend.is_null() {
                return 0;
            }
            exclude = (!p.exclude.is_null()).then(|| p.exclude.read_unaligned());
        }
        if target == 0 || rect.is_null() {
            return 0;
        }
        (rect.read_unaligned(), exclude)
    };
    if rect[0] >= rect[2] || rect[1] >= rect[3] {
        return 0;
    }
    let Some(mut buffer) = Buffer::make(target, rect, format, exclude) else { return 0 };
    // SAFETY: the caller's pointer.
    unsafe { dc.write(buffer.dc) };
    let mut buffers = BUFFERS.lock();
    // Handles are never small numbers or odd ones.
    buffers.last += 1;
    let id = 0x1_0000 + buffers.last * 8;
    buffer.id = id;
    buffers.open.push(buffer);
    id
}

/// EndBufferedPaint: copies the buffer to its target, if asked, and frees it.
#[unsafe(no_mangle)]
pub extern "system" fn EndBufferedPaint(id: usize, update: i32) -> i32 {
    let mut buffers = BUFFERS.lock();
    let Some(at) = buffers.open.iter().position(|b| b.id == id) else { return E_FAIL };
    let buffer = buffers.open.swap_remove(at);
    drop(buffers);
    if update != 0 {
        buffer.update();
    }
    buffer.free();
    S_OK
}

/// A rectangle of the caller's.
///
/// # Safety
/// `rect` is null or a RECT.
unsafe fn part(rect: *const Rect) -> Option<Rect> {
    // SAFETY: the caller's word.
    if rect.is_null() { None } else { Some(unsafe { rect.read_unaligned() }) }
}

/// BufferedPaintClear.
///
/// # Safety
/// `rect` is null (everything) or a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BufferedPaintClear(id: usize, rect: *const Rect) -> i32 {
    // SAFETY: the caller's rectangle.
    let rect = unsafe { part(rect) };
    if with(id, |b| b.clear(rect)).is_some() { S_OK } else { E_FAIL }
}

/// BufferedPaintSetAlpha.
///
/// # Safety
/// `rect` is null (everything) or a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BufferedPaintSetAlpha(id: usize, rect: *const Rect, alpha: u8) -> i32 {
    // SAFETY: the caller's rectangle.
    let rect = unsafe { part(rect) };
    let set = with(id, |b| b.change(rect, |p| p & 0x00FF_FFFF | u32::from(alpha) << 24));
    if set == Some(true) { S_OK } else { E_FAIL }
}

/// GetBufferedPaintBits: a DIB's first pixel and its rows' distance.
///
/// # Safety
/// The pointers are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBufferedPaintBits(id: usize, bits: *mut usize, row: *mut i32) -> i32 {
    if bits.is_null() || row.is_null() {
        return E_POINTER as i32;
    }
    let (address, pixels) = with(id, |b| (b.bits, b.row)).unwrap_or((0, 0));
    // SAFETY: the caller's pointers.
    unsafe {
        bits.write(address);
        row.write(pixels);
    }
    if address != 0 { S_OK } else { E_FAIL }
}

/// GetBufferedPaintTargetRect.
///
/// # Safety
/// `rect` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBufferedPaintTargetRect(id: usize, rect: *mut Rect) -> i32 {
    match with(id, |b| b.rect) {
        Some(found) if !rect.is_null() => {
            // SAFETY: the caller's pointer.
            unsafe { rect.write(found) };
            S_OK
        }
        Some(_) => E_POINTER as i32,
        None => E_FAIL,
    }
}

/// GetBufferedPaintDC.
#[unsafe(no_mangle)]
pub extern "system" fn GetBufferedPaintDC(id: usize) -> usize {
    with(id, |b| b.dc).unwrap_or(0)
}

/// GetBufferedPaintTargetDC.
#[unsafe(no_mangle)]
pub extern "system" fn GetBufferedPaintTargetDC(id: usize) -> usize {
    with(id, |b| b.target).unwrap_or(0)
}

/// BeginBufferedAnimation: there are no animations.
///
/// # Safety
/// The DC pointers are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BeginBufferedAnimation(_window: usize, _target: usize, _rect: *const Rect, _format: u32, _params: *const Params, _animation: usize, from: *mut usize, to: *mut usize) -> usize {
    for dc in [from, to] {
        if !dc.is_null() {
            // SAFETY: the caller's pointers.
            unsafe { dc.write(0) };
        }
    }
    0
}

/// EndBufferedAnimation: there are no animations.
#[unsafe(no_mangle)]
pub extern "system" fn EndBufferedAnimation(_animation: usize, _update: i32) -> i32 {
    E_INVALIDARG
}

/// BufferedPaintRenderAnimation: there are none, so the program paints.
#[unsafe(no_mangle)]
pub extern "system" fn BufferedPaintRenderAnimation(_window: usize, _target: usize) -> i32 {
    0
}

/// BufferedPaintStopAllAnimations: there are none.
#[unsafe(no_mangle)]
pub extern "system" fn BufferedPaintStopAllAnimations(_window: usize) -> i32 {
    S_OK
}
