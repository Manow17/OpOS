//! GDI objects other than DCs and bitmaps: pens, brushes, regions,
//! palettes and fonts; and what applies to every object (GetObjectType,
//! GetObject, DeleteObject, GetStockObject).
//!
//! Measured on Windows 11: DeleteObject of an object that is selected
//! into a DC returns TRUE and leaves it valid while it is selected; once
//! it is deselected (or its DC deleted) Windows frees it some milliseconds
//! later (199 of 200 gone after 500 ms in one program) or keeps it (still
//! there seconds later in another); OpOS frees it at once, so that such
//! objects cannot fill the handle table. DeleteObject of a stock object
//! returns TRUE and does nothing; CreatePen accepts any style.

use crate::state::*;
use crate::sys::{self, ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER};
use alloc::vec::Vec;
use opos_gdi::raster::{self, FillMode};
use opos_gdi::region::Op;
use opos_gdi::{Rect, Rgn};

const ERROR: i32 = 0;

#[unsafe(no_mangle)]
pub extern "system" fn GetStockObject(i: i32) -> usize {
    if !(0..20).contains(&i) {
        return 0;
    }
    stock(i as usize) as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn GetObjectType(h: usize) -> u32 {
    with(|g| g.get(h).map_or(0, |o| o.kind()))
}

/// Copies `data` into the caller's buffer of `size` bytes; GetObject's
/// return value.
unsafe fn give(out: *mut u8, size: i32, data: &[u8]) -> i32 {
    if out.is_null() {
        return data.len() as i32;
    }
    if size < 0 || (size as usize) < data.len() {
        return 0;
    }
    // SAFETY: the caller's buffer holds `size` >= `data.len()` bytes.
    unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), out, data.len()) };
    data.len() as i32
}

fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn put64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

/// What GetObject gives for an object: (bytes, bytes when the buffer is
/// big enough for a DIBSECTION).
fn describe(o: &Obj, ansi: bool, room: i32) -> Vec<u8> {
    match o {
        Obj::Pen(p) if !p.ext => {
            let mut b = alloc::vec![0u8; 16];
            put32(&mut b, 0, p.style);
            put32(&mut b, 4, p.width as u32);
            put32(&mut b, 12, p.color);
            b
        }
        Obj::Pen(p) => {
            let mut b = alloc::vec![0u8; 32];
            put32(&mut b, 0, p.style);
            put32(&mut b, 4, p.width as u32);
            put32(&mut b, 12, p.color);
            b
        }
        Obj::Brush(br) => {
            let mut b = alloc::vec![0u8; 16];
            put32(&mut b, 0, br.style);
            put32(&mut b, 4, br.color);
            put64(&mut b, 8, br.hatch as u64);
            b
        }
        Obj::Bitmap(bm) => {
            let big = bm.dib.is_some() && room >= 104;
            let mut b = alloc::vec![0u8; if big { 104 } else { 32 }];
            let bits = &bm.bits;
            put32(&mut b, 4, bits.width as u32);
            put32(&mut b, 8, bits.height as u32);
            let wb = match bm.dib {
                Some(_) => opos_gdi::pixel::Bits::row_bytes(bits.width, bits.bpp, 4),
                None => opos_gdi::pixel::Bits::row_bytes(bits.width, bits.bpp, 2),
            };
            put32(&mut b, 12, wb as u32);
            b[16] = 1;
            b[18] = bits.bpp as u8;
            if let Some(d) = bm.dib {
                let top = if bits.stride < 0 { bits.base as i64 + bits.stride as i64 * (bits.height as i64 - 1) } else { bits.base as i64 };
                put64(&mut b, 24, top as u64);
                if big {
                    put32(&mut b, 32, 40);
                    put32(&mut b, 36, d.width as u32);
                    put32(&mut b, 40, d.height.unsigned_abs());
                    b[44] = 1;
                    b[46..48].copy_from_slice(&d.bpp.to_le_bytes());
                    put32(&mut b, 48, d.compression);
                    put32(&mut b, 52, d.size_image);
                    put32(&mut b, 64, d.clr_used);
                    put32(&mut b, 72, d.masks[0]);
                    put32(&mut b, 76, d.masks[1]);
                    put32(&mut b, 80, d.masks[2]);
                    put64(&mut b, 88, d.section as u64);
                    put32(&mut b, 96, d.offset);
                }
            }
            b
        }
        Obj::Palette(p) => (p.entries.len() as u16).to_le_bytes().to_vec(),
        Obj::Font(f) => {
            if ansi {
                let mut b = alloc::vec![0u8; 60];
                b[..28].copy_from_slice(&f.log[..28]);
                for i in 0..31 {
                    let c = u16::from_le_bytes([f.log[28 + 2 * i], f.log[29 + 2 * i]]);
                    b[28 + i] = if c < 0x80 { c as u8 } else { b'?' };
                }
                b
            } else {
                f.log.to_vec()
            }
        }
        Obj::Region(_) | Obj::Dc(_) => Vec::new(),
    }
}

fn get_object(h: usize, size: i32, out: *mut u8, ansi: bool) -> i32 {
    with(|g| {
        let Some(o) = g.get(h) else { return 0 };
        let room = if out.is_null() { 0 } else { size };
        let d = describe(o, ansi, room);
        if d.is_empty() {
            return 0;
        }
        // SAFETY: the caller's buffer of `size` bytes.
        unsafe { give(out, size, &d) }
    })
}

/// # Safety
/// `out` holds `size` bytes (or is null).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetObjectW(h: usize, size: i32, out: *mut u8) -> i32 {
    get_object(h, size, out, false)
}

/// # Safety
/// `out` holds `size` bytes (or is null).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetObjectA(h: usize, size: i32, out: *mut u8) -> i32 {
    get_object(h, size, out, true)
}

/// # Safety
/// As GetObjectW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetObject(h: usize, size: i32, out: *mut u8) -> i32 {
    get_object(h, size, out, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteObject(h: usize) -> i32 {
    if h == 0 {
        return 0;
    }
    with(|g| {
        let Some(s) = g.slot(h) else { return 0 };
        if s.stock {
            return 1;
        }
        let in_use = match s.obj.as_ref() {
            Some(Obj::Dc(_)) => return 0,
            Some(Obj::Bitmap(b)) => b.dc != 0,
            _ => false,
        };
        if in_use || s.selected > 0 {
            if let Some(s) = g.slot_mut(h) {
                s.doomed = true;
            }
            return 1;
        }
        g.remove(h);
        1
    })
}

/// OpOS's own: makes an object permanent as the stock objects are
/// (DeleteObject returns TRUE and leaves it); user32's system-colour
/// brushes, which Windows keeps the same way (measured: DeleteObject of
/// GetSysColorBrush(COLOR_WINDOW) returns 1 and the brush stays usable).
#[unsafe(no_mangle)]
pub extern "system" fn OpGdiMakePermanent(h: usize) -> i32 {
    with(|g| match g.slot_mut(h) {
        Some(s) if s.obj.is_some() => {
            s.stock = true;
            1
        }
        _ => 0,
    })
}

// --------------------------------------------------------------- pens ----

fn new_pen(style: u32, width: i32, color: u32, ext: bool) -> usize {
    let width = if style & PS_STYLE_MASK == PS_NULL && !ext { 1 } else { width.max(0) };
    with(|g| g.add(Obj::Pen(Pen { style, width, color, ext }))) as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn CreatePen(style: i32, width: i32, color: u32) -> usize {
    new_pen(style as u32, width, color, false)
}

/// # Safety
/// `lp` points at a LOGPEN.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePenIndirect(lp: *const u8) -> usize {
    if lp.is_null() {
        return 0;
    }
    // SAFETY: the caller's LOGPEN.
    let (style, width, color) = unsafe { ((lp as *const u32).read_unaligned(), (lp.add(4) as *const i32).read_unaligned(), (lp.add(12) as *const u32).read_unaligned()) };
    new_pen(style, width, color, false)
}

/// # Safety
/// `brush` points at a LOGBRUSH.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtCreatePen(style: u32, width: u32, brush: *const u8, _count: u32, _styles: *const u32) -> usize {
    if brush.is_null() {
        sys::set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's LOGBRUSH.
    let color = unsafe { (brush.add(4) as *const u32).read_unaligned() };
    let width = if style & PS_GEOMETRIC != 0 { width as i32 } else { 1 };
    new_pen(style, width, color, true)
}

// ------------------------------------------------------------ brushes ----

fn new_brush(b: Brush) -> usize {
    with(|g| g.add(Obj::Brush(b))) as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateSolidBrush(color: u32) -> usize {
    new_brush(Brush { style: BS_SOLID, color, hatch: 0, pattern: None })
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateHatchBrush(hatch: i32, color: u32) -> usize {
    if !(0..=5).contains(&hatch) {
        return CreateSolidBrush(color);
    }
    new_brush(Brush { style: BS_HATCHED, color, hatch: hatch as usize, pattern: None })
}

#[unsafe(no_mangle)]
pub extern "system" fn CreatePatternBrush(bitmap: usize) -> usize {
    let p = with(|g| g.bitmap(bitmap).map(crate::blit::pattern_of));
    match p {
        Some(p) => new_brush(Brush { style: BS_PATTERN, color: 0, hatch: bitmap, pattern: Some(p) }),
        None => 0,
    }
}

/// # Safety
/// `dib` points at a packed DIB (BITMAPINFO and bits).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDIBPatternBrushPt(dib: *const u8, usage: u32) -> usize {
    // SAFETY: the caller's packed DIB.
    match unsafe { crate::blit::pattern_of_packed(dib, usage) } {
        Some(p) => new_brush(Brush { style: BS_DIBPATTERNPT, color: usage, hatch: dib as usize, pattern: Some(p) }),
        None => 0,
    }
}

/// # Safety
/// `lb` points at a LOGBRUSH.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateBrushIndirect(lb: *const u8) -> usize {
    if lb.is_null() {
        return 0;
    }
    // SAFETY: the caller's LOGBRUSH.
    let (style, color, hatch) = unsafe { ((lb as *const u32).read_unaligned(), (lb.add(4) as *const u32).read_unaligned(), (lb.add(8) as *const usize).read_unaligned()) };
    match style {
        BS_SOLID => CreateSolidBrush(color),
        BS_NULL => stock(5) as usize,
        BS_HATCHED => CreateHatchBrush(hatch as i32, color),
        BS_PATTERN | 4 => CreatePatternBrush(hatch),
        // SAFETY: a packed DIB, per the LOGBRUSH.
        BS_DIBPATTERNPT => unsafe { CreateDIBPatternBrushPt(hatch as *const u8, color) },
        _ => 0,
    }
}

// ------------------------------------------------------------ regions ----

fn new_region(r: Rgn) -> usize {
    with(|g| g.add(Obj::Region(r))) as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateRectRgn(l: i32, t: i32, r: i32, b: i32) -> usize {
    new_region(Rgn::rect(Rect::new(l, t, r, b).ordered()))
}

/// # Safety
/// `r` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateRectRgnIndirect(r: *const Rect) -> usize {
    if r.is_null() {
        return 0;
    }
    // SAFETY: the caller's RECT.
    let r = unsafe { r.read_unaligned() };
    CreateRectRgn(r.left, r.top, r.right, r.bottom)
}

pub fn mode_of(m: i32) -> FillMode {
    if m == 2 { FillMode::Winding } else { FillMode::Alternate }
}

/// # Safety
/// `pts` holds `n` POINTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePolygonRgn(pts: *const (i32, i32), n: i32, mode: i32) -> usize {
    // SAFETY: as documented.
    unsafe { CreatePolyPolygonRgn(pts, &n, 1, mode) }
}

/// # Safety
/// `pts` holds the sum of `counts` POINTs; `counts` holds `polys` INTs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePolyPolygonRgn(pts: *const (i32, i32), counts: *const i32, polys: i32, mode: i32) -> usize {
    if pts.is_null() || counts.is_null() || polys <= 0 || !(1..=2).contains(&mode) {
        sys::set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's arrays.
    let counts = unsafe { core::slice::from_raw_parts(counts, polys as usize) };
    let total: i64 = counts.iter().map(|&c| i64::from(c.max(0))).sum();
    // SAFETY: as above.
    let pts = unsafe { core::slice::from_raw_parts(pts, total as usize) };
    new_region(poly_region(pts, counts, mode_of(mode)))
}

/// The pixels of polygons (each closed) filled together, in `mode`.
pub fn poly_region(pts: &[(i32, i32)], counts: &[i32], mode: FillMode) -> Rgn {
    let mut lists: Vec<Vec<(i64, i64)>> = Vec::new();
    let mut at = 0usize;
    for &c in counts {
        let c = c.max(0) as usize;
        lists.push(pts[at..at + c].iter().map(|&(x, y)| (i64::from(x) * 16, i64::from(y) * 16)).collect());
        at += c;
    }
    raster::polygons(&lists, mode)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateEllipticRgn(l: i32, t: i32, r: i32, b: i32) -> usize {
    // Measured: the pixels Ellipse fills with the NULL pen.
    new_region(curve_region(opos_gdi::curve::ellipse_lines(l, t, r, b, false)))
}

/// # Safety
/// `r` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateEllipticRgnIndirect(r: *const Rect) -> usize {
    if r.is_null() {
        return 0;
    }
    // SAFETY: the caller's RECT.
    let r = unsafe { r.read_unaligned() };
    CreateEllipticRgn(r.left, r.top, r.right, r.bottom)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateRoundRectRgn(l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> usize {
    // Measured: the pixels RoundRect fills with the NULL pen.
    new_region(curve_region(opos_gdi::curve::round_rect(l, t, r, b, w, h, false)))
}

/// The pixels inside a curve made into lines (an empty region for none).
fn curve_region(pts: Option<alloc::vec::Vec<(i64, i64)>>) -> Rgn {
    match pts {
        Some(p) => raster::polygons(&[p], raster::FillMode::Winding),
        None => Rgn::empty(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CombineRgn(dst: usize, a: usize, b: usize, mode: i32) -> i32 {
    with(|g| {
        let (Some(_), Some(ra)) = (g.region(dst), g.region(a)) else {
            sys::set_error(ERROR_INVALID_HANDLE);
            return ERROR;
        };
        let out = match mode {
            5 => ra.clone(),
            1..=4 => {
                let Some(rb) = g.region(b) else {
                    sys::set_error(ERROR_INVALID_HANDLE);
                    return ERROR;
                };
                let op = match mode {
                    1 => Op::And,
                    2 => Op::Or,
                    3 => Op::Xor,
                    _ => Op::Diff,
                };
                Rgn::combine(ra, rb, op)
            }
            _ => {
                sys::set_error(ERROR_INVALID_PARAMETER);
                return ERROR;
            }
        };
        let k = out.complexity();
        *g.region_mut(dst).unwrap() = out;
        k
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn EqualRgn(a: usize, b: usize) -> i32 {
    with(|g| match (g.region(a), g.region(b)) {
        (Some(x), Some(y)) => i32::from(x.bands() == y.bands()),
        _ => ERROR,
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn OffsetRgn(h: usize, dx: i32, dy: i32) -> i32 {
    with(|g| match g.region_mut(h) {
        Some(r) => {
            r.offset(dx, dy);
            r.complexity()
        }
        None => ERROR,
    })
}

/// # Safety
/// `out` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRgnBox(h: usize, out: *mut Rect) -> i32 {
    with(|g| match g.region(h) {
        Some(r) => {
            if !out.is_null() {
                // SAFETY: the caller's RECT.
                unsafe { out.write_unaligned(r.bounds()) };
            }
            r.complexity()
        }
        None => ERROR,
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn PtInRegion(h: usize, x: i32, y: i32) -> i32 {
    with(|g| g.region(h).map_or(0, |r| i32::from(r.contains(x, y))))
}

/// # Safety
/// `r` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RectInRegion(h: usize, r: *const Rect) -> i32 {
    if r.is_null() {
        return 0;
    }
    // SAFETY: the caller's RECT.
    let r = unsafe { r.read_unaligned() }.ordered();
    with(|g| g.region(h).map_or(0, |rg| i32::from(rg.overlaps(&r))))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetRectRgn(h: usize, l: i32, t: i32, r: i32, b: i32) -> i32 {
    with(|g| match g.region_mut(h) {
        Some(rg) => {
            *rg = Rgn::rect(Rect::new(l, t, r, b).ordered());
            1
        }
        None => 0,
    })
}

/// # Safety
/// `out` holds `size` bytes (or is null).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRegionData(h: usize, size: u32, out: *mut u8) -> u32 {
    with(|g| {
        let Some(r) = g.region(h) else { return 0 };
        let n = r.count() as u32;
        let need = 32 + 16 * n;
        if out.is_null() {
            return need;
        }
        if size < need {
            return 0;
        }
        let b = r.bounds();
        // SAFETY: the caller's buffer of `size` >= `need` bytes.
        unsafe {
            let w = |at: usize, v: u32| (out.add(at) as *mut u32).write_unaligned(v);
            w(0, 32);
            w(4, 1);
            w(8, n);
            w(12, 16 * n);
            let rb = out.add(16) as *mut Rect;
            rb.write_unaligned(b);
            for (i, rc) in r.rects().enumerate() {
                (out.add(32 + 16 * i) as *mut Rect).write_unaligned(rc);
            }
        }
        need
    })
}

/// # Safety
/// `data` holds `size` bytes of RGNDATA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtCreateRegion(_xform: *const u8, size: u32, data: *const u8) -> usize {
    if data.is_null() || size < 32 {
        sys::set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's RGNDATA header.
    let n = unsafe { (data.add(8) as *const u32).read_unaligned() };
    if 32 + 16 * u64::from(n) > u64::from(size) {
        sys::set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let mut v = Vec::with_capacity(n as usize);
    for i in 0..n as usize {
        // SAFETY: inside the caller's buffer.
        v.push(unsafe { (data.add(32 + 16 * i) as *const Rect).read_unaligned() }.ordered());
    }
    new_region(Rgn::from_rects(&v))
}

// ----------------------------------------------------------- palettes ----

/// # Safety
/// `lp` points at a LOGPALETTE.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePalette(lp: *const u8) -> usize {
    if lp.is_null() {
        return 0;
    }
    // SAFETY: the caller's LOGPALETTE: version, count, entries.
    let n = unsafe { (lp.add(2) as *const u16).read_unaligned() } as usize;
    let mut entries = Vec::with_capacity(n);
    for i in 0..n {
        // SAFETY: as above.
        entries.push(unsafe { (lp.add(4 + 4 * i) as *const u32).read_unaligned() });
    }
    with(|g| g.add(Obj::Palette(Palette { entries }))) as usize
}

/// # Safety
/// `out` holds `n` PALETTEENTRYs (or is null).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPaletteEntries(h: usize, start: u32, n: u32, out: *mut u32) -> u32 {
    with(|g| match g.get(h) {
        Some(Obj::Palette(p)) => {
            if out.is_null() {
                return p.entries.len() as u32;
            }
            let mut k = 0;
            for i in start..start.saturating_add(n) {
                let Some(&e) = p.entries.get(i as usize) else { break };
                // SAFETY: the caller's array of `n` entries.
                unsafe { out.add(k).write_unaligned(e) };
                k += 1;
            }
            k as u32
        }
        _ => 0,
    })
}

/// # Safety
/// `entries` holds `n` PALETTEENTRYs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetPaletteEntries(h: usize, start: u32, n: u32, entries: *const u32) -> u32 {
    with(|g| match g.get_mut(h) {
        Some(Obj::Palette(p)) => {
            let mut k = 0;
            for i in start..start.saturating_add(n) {
                let Some(e) = p.entries.get_mut(i as usize) else { break };
                // SAFETY: the caller's array of `n` entries.
                *e = unsafe { entries.add(k).read_unaligned() };
                k += 1;
            }
            k as u32
        }
        _ => 0,
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetNearestPaletteIndex(h: usize, color: u32) -> u32 {
    with(|g| match g.get(h) {
        Some(Obj::Palette(p)) => {
            let pal: Vec<u32> = p.entries.iter().map(|e| e & 0xFF_FFFF).collect();
            opos_gdi::pixel::nearest(&pal, rgb_of(color))
        }
        _ => u32::MAX,
    })
}

/// # Safety
/// `out` holds `n` PALETTEENTRYs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemPaletteEntries(_dc: usize, start: u32, n: u32, out: *mut u32) -> u32 {
    if out.is_null() {
        return 0;
    }
    let mut k = 0;
    for i in start..start.saturating_add(n).min(256) {
        let e = if i < 10 { DEFAULT_PALETTE[i as usize] } else if i >= 246 { DEFAULT_PALETTE[(i - 236) as usize] } else { 0 };
        // SAFETY: the caller's array.
        unsafe { out.add(k).write_unaligned(e) };
        k += 1;
    }
    k as u32
}

// -------------------------------------------------------------- fonts ----
// Font objects hold their LOGFONT; `font` realizes them when text is
// drawn or measured.

/// # Safety
/// `lf` points at a LOGFONTW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFontIndirectW(lf: *const u8) -> usize {
    if lf.is_null() {
        return 0;
    }
    let mut log = [0u8; 92];
    // SAFETY: the caller's LOGFONTW.
    unsafe { core::ptr::copy_nonoverlapping(lf, log.as_mut_ptr(), 92) };
    with(|g| g.add(Obj::Font(Font { log }))) as usize
}

/// # Safety
/// `lf` points at a LOGFONTA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFontIndirectA(lf: *const u8) -> usize {
    if lf.is_null() {
        return 0;
    }
    let mut log = [0u8; 92];
    // SAFETY: the caller's LOGFONTA: 28 bytes of fields, 32 of face name.
    unsafe {
        core::ptr::copy_nonoverlapping(lf, log.as_mut_ptr(), 28);
        for i in 0..32 {
            let c = lf.add(28 + i).read();
            log[28 + 2 * i] = c;
            if c == 0 {
                break;
            }
        }
    }
    with(|g| g.add(Obj::Font(Font { log }))) as usize
}

fn font_args(h: i32, w: i32, esc: i32, orient: i32, weight: i32, italic: u32, under: u32, strike: u32, charset: u32, out_p: u32, clip: u32, q: u32, pitch: u32) -> [u8; 92] {
    let mut log = [0u8; 92];
    for (i, v) in [h, w, esc, orient, weight].iter().enumerate() {
        log[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
    }
    for (i, v) in [italic, under, strike, charset, out_p, clip, q, pitch].iter().enumerate() {
        log[20 + i] = *v as u8;
    }
    log
}

/// # Safety
/// `face` is a NUL-terminated UTF-16 string or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFontW(
    h: i32, w: i32, esc: i32, orient: i32, weight: i32, italic: u32, under: u32, strike: u32, charset: u32, out_p: u32, clip: u32, q: u32, pitch: u32,
    face: *const u16,
) -> usize {
    let mut log = font_args(h, w, esc, orient, weight, italic, under, strike, charset, out_p, clip, q, pitch);
    if !face.is_null() {
        for i in 0..31 {
            // SAFETY: the caller's string, read up to its terminator.
            let c = unsafe { face.add(i).read() };
            if c == 0 {
                break;
            }
            log[28 + 2 * i..30 + 2 * i].copy_from_slice(&c.to_le_bytes());
        }
    }
    with(|g| g.add(Obj::Font(Font { log }))) as usize
}

/// # Safety
/// `face` is a NUL-terminated string or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFontA(
    h: i32, w: i32, esc: i32, orient: i32, weight: i32, italic: u32, under: u32, strike: u32, charset: u32, out_p: u32, clip: u32, q: u32, pitch: u32,
    face: *const u8,
) -> usize {
    let mut log = font_args(h, w, esc, orient, weight, italic, under, strike, charset, out_p, clip, q, pitch);
    if !face.is_null() {
        for i in 0..31 {
            // SAFETY: the caller's string, read up to its terminator.
            let c = unsafe { face.add(i).read() };
            if c == 0 {
                break;
            }
            log[28 + 2 * i] = c;
        }
    }
    with(|g| g.add(Obj::Font(Font { log }))) as usize
}
