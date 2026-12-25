//! Bitmaps and blits: device-dependent bitmaps (CreateBitmap,
//! CreateCompatibleBitmap), DIB sections, BitBlt, StretchBlt and PatBlt
//! with ternary raster operations, GetDIBits/SetDIBits,
//! SetDIBitsToDevice and StretchDIBits.
//!
//! Measured on Windows 11 (win/tests/c/gdiblt.c):
//!
//! * Pixel conversion as in `opos_gdi::pixel` (16 bits truncate on the way
//!   in and widen on the way out; palettes take the nearest colour);
//!   monochrome device bitmaps go through the DC colours (from colour: the
//!   source DC's background colour is 1, the rest 0; into colour: 0 is the
//!   destination DC's text colour, 1 its background colour).
//! * Raster operations work on whole pixel values (the top byte of 32-bit
//!   pixels too).
//! * StretchBlt samples the source at the centres of the destination
//!   pixels (column `floor((2i + 1) * sw / (2 * dw))`); shrinking in
//!   BLACKONWHITE or WHITEONBLACK ANDs or ORs the source pixels dropped
//!   before each kept one into it. A negative width or height mirrors and
//!   covers `x + w + 1 ..= x` (StretchBlt), `x + w .. x` (PatBlt, and a
//!   source and destination of the same negative size). All this after both
//!   rectangles went through their DC's transform, which can mirror too. The part
//!   of a blit whose source lies outside the source bitmap is not drawn
//!   (the source is clipped and the destination cut by as much, on the
//!   same side even when mirrored).
//! * BitBlt with a raster operation that needs a source fails without one.
//! * GetDIBits gives the bitmap's lines bottom-up or top-down, 1 and 4 bpp
//!   with black/white and the 16 VGA colours (a DIB section's own colour
//!   table when it has that depth), sets biSizeImage and biClrUsed 0; with
//!   no bits it describes the bitmap (32 bpp as BI_BITFIELDS).

use crate::dc::touched;
use crate::paint::{Ink, Paint, Target, brush_ink, target};
use crate::place::{Place, sample};
use crate::state::*;
use crate::sys::{self, ERROR_INVALID_PARAMETER};
use crate::xform::Xform;
use alloc::vec::Vec;
use opos_gdi::pixel::{self, Bits, Kind};
use opos_gdi::rop;
use opos_gdi::{Rect, Rgn};

// ----------------------------------------------------- conversion ----

/// Converts source pixel values to destination pixel values.
pub struct Conv<'a> {
    sk: Kind,
    spal: &'a [u32],
    dk: Kind,
    dpal: &'a [u32],
    text: u32,
    bk: u32,
    src_bk: u32,
    same: bool,
    last: (u32, u32),
}

impl<'a> Conv<'a> {
    /// `text`, `bk`: the destination DC's colours (COLORREFs); `src_bk`:
    /// the source DC's background colour.
    pub fn new(sk: Kind, spal: &'a [u32], dk: Kind, dpal: &'a [u32], text: u32, bk: u32, src_bk: u32) -> Conv<'a> {
        let same = sk == dk && (sk != Kind::Index || spal == dpal);
        let src_bk_px = if sk == Kind::Mono { 1 } else { pixel::to_pixel(sk, spal, rgb_of(src_bk)) };
        let first = pixel::to_pixel(dk, dpal, pixel::to_color(sk, spal, 0));
        Conv {
            sk,
            spal,
            dk,
            dpal,
            text: pixel::to_pixel(dk, dpal, rgb_of(text)),
            bk: pixel::to_pixel(dk, dpal, rgb_of(bk)),
            src_bk: src_bk_px,
            same,
            last: (0, first),
        }
    }

    #[inline]
    pub fn px(&mut self, v: u32) -> u32 {
        if self.same {
            return v;
        }
        if self.sk == Kind::Mono {
            return if v & 1 == 0 { self.text } else { self.bk };
        }
        if self.dk == Kind::Mono {
            return u32::from(v == self.src_bk);
        }
        if self.last.0 == v {
            return self.last.1;
        }
        let r = pixel::to_pixel(self.dk, self.dpal, pixel::to_color(self.sk, self.spal, v));
        self.last = (v, r);
        r
    }
}

// --------------------------------------------------------- bitmaps ----

/// The 256 colours of an 8 bpp device bitmap and of GetDIBits at 8 bpp:
/// the 20 static colours at both ends, a colour cube between (not
/// Windows's halftone palette).
pub fn palette_256() -> Vec<u32> {
    let mut p = Vec::with_capacity(256);
    p.extend_from_slice(&DEFAULT_PALETTE[..10]);
    for i in 0..236u32 {
        let (r, g, b) = (i % 6, (i / 6) % 6, (i / 36) % 6);
        p.push(pixel::colorref(r * 51, g * 51, b * 51));
    }
    p.extend_from_slice(&DEFAULT_PALETTE[10..]);
    p
}

/// A device-dependent bitmap (zeroed), rows 4-byte aligned inside.
pub fn new_ddb(w: i32, h: i32, bpp: u32) -> Option<Bitmap> {
    let (kind, bpp, palette) = match bpp {
        1 => (Kind::Mono, 1, Vec::new()),
        2..=4 => (Kind::Index, 4, VGA_PALETTE.to_vec()),
        5..=8 => (Kind::Index, 8, palette_256()),
        9..=16 => (Kind::Rgb555, 16, Vec::new()),
        17..=24 => (Kind::Rgb24, 24, Vec::new()),
        _ => (Kind::Rgb32, 32, Vec::new()),
    };
    if w <= 0 || h <= 0 || w > 0x10000 || h > 0x10000 {
        return None;
    }
    let stride = Bits::row_bytes(w, bpp, 4);
    let size = stride.checked_mul(h as usize)?;
    let mut data = alloc::vec![0u8; size];
    let bits = Bits { base: data.as_mut_ptr(), stride: stride as isize, width: w, height: h, bpp, kind };
    Some(Bitmap { bits, storage: Storage::Heap(data), palette, dib: None, dc: 0, dim: (0, 0) })
}

fn add_bitmap(b: Bitmap) -> usize {
    with(|g| g.add(Obj::Bitmap(b))) as usize
}

fn default_bitmap() -> usize {
    with(|g| g.default_bitmap) as usize
}

/// Copies rows given 2-byte aligned (CreateBitmap, SetBitmapBits) into a
/// bitmap; returns the bytes used.
///
/// # Safety
/// `src` holds `limit` bytes.
unsafe fn load_rows(b: &Bitmap, src: *const u8, limit: usize) -> usize {
    let rb = Bits::row_bytes(b.bits.width, b.bits.bpp, 2);
    let mut used = 0;
    for y in 0..b.bits.height {
        if used + rb > limit {
            break;
        }
        // SAFETY: the row lies inside the bitmap; the source holds it.
        unsafe { core::ptr::copy_nonoverlapping(src.add(used), b.bits.base.offset(y as isize * b.bits.stride), rb) };
        used += rb;
    }
    used
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateBitmap(w: i32, h: i32, planes: u32, bpp: u32, bits: *const u8) -> usize {
    if w == 0 || h == 0 {
        return default_bitmap();
    }
    if w < 0 || h < 0 || planes > 32 || bpp > 32 {
        sys::set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let Some(b) = new_ddb(w, h, bpp * planes.max(1)) else {
        sys::set_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    if !bits.is_null() {
        // SAFETY: the caller's rows, 2-byte aligned.
        unsafe { load_rows(&b, bits, usize::MAX) };
    }
    add_bitmap(b)
}

/// # Safety
/// `bm` points at a BITMAP.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateBitmapIndirect(bm: *const u8) -> usize {
    if bm.is_null() {
        return 0;
    }
    // SAFETY: the caller's BITMAP.
    unsafe {
        let r = |at: usize| (bm.add(at) as *const i32).read_unaligned();
        CreateBitmap(r(4), r(8), u32::from((bm.add(16) as *const u16).read_unaligned()), u32::from((bm.add(18) as *const u16).read_unaligned()), (bm.add(24) as *const *const u8).read_unaligned())
    }
}

/// The kind of bitmap a DC's compatible bitmaps get: (bpp).
fn compatible_bpp(g: &Gdi, hdc: usize) -> Option<u32> {
    let dc = g.dc(hdc)?;
    if dc.kind == OBJ_MEMDC {
        let b = g.bitmap(dc.bitmap as usize)?;
        return Some(match b.bits.kind {
            Kind::Mono => 1,
            Kind::Index => 32,
            _ => b.bits.bpp,
        });
    }
    Some(32)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateCompatibleBitmap(hdc: usize, w: i32, h: i32) -> usize {
    let Some(bpp) = with(|g| compatible_bpp(g, hdc)) else { return 0 };
    if w == 0 || h == 0 {
        return default_bitmap();
    }
    match new_ddb(w.abs(), h.abs(), bpp) {
        Some(b) => add_bitmap(b),
        None => {
            sys::set_error(ERROR_INVALID_PARAMETER);
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateDiscardableBitmap(hdc: usize, w: i32, h: i32) -> usize {
    CreateCompatibleBitmap(hdc, w, h)
}

/// # Safety
/// `out` holds `count` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBitmapBits(h: usize, count: i32, out: *mut u8) -> i32 {
    with(|g| {
        let Some(b) = g.bitmap(h) else { return 0 };
        let rb = Bits::row_bytes(b.bits.width, b.bits.bpp, 2);
        if out.is_null() {
            return (rb * b.bits.height as usize) as i32;
        }
        let mut done = 0usize;
        for y in 0..b.bits.height {
            if done + rb > count.max(0) as usize {
                break;
            }
            // SAFETY: a row of the bitmap into the caller's buffer.
            unsafe { core::ptr::copy_nonoverlapping(b.bits.base.offset(y as isize * b.bits.stride), out.add(done), rb) };
            done += rb;
        }
        done as i32
    })
}

/// # Safety
/// `bits` holds `count` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetBitmapBits(h: usize, count: u32, bits: *const u8) -> i32 {
    if bits.is_null() {
        return 0;
    }
    // SAFETY: the caller's buffer.
    with(|g| g.bitmap(h).map_or(0, |b| unsafe { load_rows(b, bits, count as usize) } as i32))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetBitmapDimensionEx(h: usize, out: *mut (i32, i32)) -> i32 {
    with(|g| {
        let Some(b) = g.bitmap(h) else { return 0 };
        if !out.is_null() {
            // SAFETY: the caller's SIZE.
            unsafe { out.write_unaligned(b.dim) };
        }
        1
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn SetBitmapDimensionEx(h: usize, w: i32, ht: i32, old: *mut (i32, i32)) -> i32 {
    with(|g| {
        let Some(b) = g.bitmap_mut(h) else { return 0 };
        if !old.is_null() {
            // SAFETY: the caller's SIZE.
            unsafe { old.write_unaligned(b.dim) };
        }
        b.dim = (w, ht);
        1
    })
}

// ------------------------------------------------------------ DIBs ----

/// A DIB as a BITMAPINFO describes it.
pub struct DibDesc {
    pub width: i32,
    /// As given (negative: top-down).
    pub height: i32,
    pub bpp: u32,
    pub kind: Kind,
    pub compression: u32,
    pub masks: [u32; 3],
    pub palette: Vec<u32>,
    pub header: usize,
    /// Bytes of colour table (or masks) after the header.
    pub table: usize,
    pub stride: usize,
}

impl DibDesc {
    pub fn rows(&self) -> i32 {
        self.height.abs()
    }

    pub fn size(&self) -> usize {
        self.stride * self.rows() as usize
    }

    /// The pixels of a buffer holding `n` scanlines of this DIB (a band:
    /// its row k is scanline `start + k`, counted from the bottom for a
    /// bottom-up DIB, from the top for a top-down one; `buf`: the lowest
    /// address).
    pub fn band(&self, buf: *mut u8, n: i32) -> Bits {
        let mut b = DibDesc { palette: Vec::new(), ..*self };
        b.height = if self.height < 0 { -n } else { n };
        b.bits(buf)
    }

    /// The pixels of a buffer laid out as this DIB (`buf`: the lowest
    /// address).
    pub fn bits(&self, buf: *mut u8) -> Bits {
        let rows = self.rows();
        let (base, stride) = if self.height < 0 {
            (buf, self.stride as isize)
        } else {
            (buf.wrapping_add(self.stride * (rows.max(1) as usize - 1)), -(self.stride as isize))
        };
        Bits { base, stride, width: self.width, height: rows, bpp: self.bpp, kind: self.kind }
    }
}

/// Reads a BITMAPINFO (or BITMAPCOREINFO). `usage` DIB_PAL_COLORS (1):
/// the colour table holds indices into `dc_pal`.
///
/// # Safety
/// `bmi` points at a BITMAPINFO with its colour table.
pub unsafe fn parse(bmi: *const u8, usage: u32, dc_pal: &[u32]) -> Option<DibDesc> {
    if bmi.is_null() {
        return None;
    }
    // SAFETY: the caller's header.
    let hs = unsafe { (bmi as *const u32).read_unaligned() } as usize;
    let rd32 = |at: usize| unsafe { (bmi.add(at) as *const u32).read_unaligned() };
    let rd16 = |at: usize| unsafe { (bmi.add(at) as *const u16).read_unaligned() };
    let (width, height, bpp, compression, clr_used) = if hs == 12 {
        (i32::from(rd16(4)), i32::from(rd16(6) as i16), u32::from(rd16(10)), 0, 0)
    } else if hs >= 40 {
        (rd32(4) as i32, rd32(8) as i32, u32::from(rd16(14)), rd32(16), rd32(32))
    } else {
        return None;
    };
    if width <= 0 || height == 0 || width > 0x10000 || height.unsigned_abs() > 0x10000 {
        return None;
    }
    let mut masks = [0u32; 3];
    let mut table = 0usize;
    let mut palette = Vec::new();
    let kind = match bpp {
        1 | 4 | 8 => {
            let n = if clr_used == 0 || clr_used > 1 << bpp { 1usize << bpp } else { clr_used as usize };
            let entry = if hs == 12 { 3 } else { 4 };
            for i in 0..n {
                let c = if usage == 1 {
                    let idx = usize::from(rd16(hs + 2 * i));
                    dc_pal.get(idx).copied().unwrap_or(0) & 0xFF_FFFF
                } else {
                    // SAFETY: the caller's colour table.
                    let p = unsafe { bmi.add(hs + entry * i) };
                    let (b, g, r) = unsafe { (p.read(), p.add(1).read(), p.add(2).read()) };
                    pixel::colorref(u32::from(r), u32::from(g), u32::from(b))
                };
                palette.push(c);
            }
            table = if usage == 1 { 2 * n } else { entry * n };
            Kind::Index
        }
        16 | 32 => {
            if compression == 3 || compression == 6 {
                masks = if hs >= 52 { [rd32(40), rd32(44), rd32(48)] } else { [rd32(hs), rd32(hs + 4), rd32(hs + 8)] };
                if hs < 52 {
                    table = 12;
                }
            } else if compression == 0 {
                masks = if bpp == 16 { [0x7C00, 0x3E0, 0x1F] } else { [0xFF_0000, 0xFF00, 0xFF] };
                table = 4 * clr_used as usize;
            } else {
                return None;
            }
            match (bpp, masks) {
                (16, [0x7C00, 0x3E0, 0x1F]) => Kind::Rgb555,
                (16, [0xF800, 0x7E0, 0x1F]) => Kind::Rgb565,
                (32, [0xFF_0000, 0xFF00, 0xFF]) => Kind::Rgb32,
                _ => return None,
            }
        }
        24 => {
            if compression != 0 {
                return None;
            }
            table = 4 * clr_used as usize;
            Kind::Rgb24
        }
        _ => return None,
    };
    if bpp <= 8 && compression != 0 {
        return None;
    }
    let stride = Bits::row_bytes(width, bpp, 4);
    Some(DibDesc { width, height, bpp, kind, compression, masks, palette, header: hs, table, stride })
}

/// The palette of the DC (for DIB_PAL_COLORS).
fn dc_palette(g: &Gdi, hdc: usize) -> Vec<u32> {
    let p = g.dc(hdc).map_or(0, |d| d.palette);
    match g.get(p as usize) {
        Some(Obj::Palette(p)) => p.entries.iter().map(|e| e & 0xFF_FFFF).collect(),
        _ => DEFAULT_PALETTE.to_vec(),
    }
}

/// # Safety
/// `bmi` is a BITMAPINFO; `out_bits` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDIBSection(hdc: usize, bmi: *const u8, usage: u32, out_bits: *mut *mut u8, section: usize, offset: u32) -> usize {
    let pal = with(|g| dc_palette(g, hdc));
    // SAFETY: the caller's BITMAPINFO.
    let Some(d) = (unsafe { parse(bmi, usage, &pal) }) else {
        sys::set_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    let size = d.size();
    let (mem, storage) = if section != 0 {
        match sys::map_view(section, offset & !0xFFFF, size + (offset & 0xFFFF) as usize) {
            Some(v) => (v + (offset & 0xFFFF) as usize, Storage::View(v)),
            None => return 0,
        }
    } else {
        match sys::alloc_pages(size) {
            Some(p) => (p, Storage::Virtual(p)),
            None => {
                sys::set_error(sys::ERROR_NOT_ENOUGH_MEMORY);
                return 0;
            }
        }
    };
    let bits = d.bits(mem as *mut u8);
    let mut palette = d.palette.clone();
    if d.kind == Kind::Index {
        palette.resize(1 << d.bpp, 0);
    }
    let dib = Dib {
        width: d.width,
        height: d.height,
        bpp: d.bpp as u16,
        compression: if d.compression == 6 { 3 } else { d.compression },
        size_image: size as u32,
        clr_used: if d.bpp <= 8 { d.palette.len() as u32 } else { 0 },
        masks: if d.compression == 3 { d.masks } else { [0; 3] },
        section,
        offset,
    };
    if !out_bits.is_null() {
        // SAFETY: the caller's pointer.
        unsafe { out_bits.write_unaligned(mem as *mut u8) };
    }
    add_bitmap(Bitmap { bits, storage, palette, dib: Some(dib), dc: 0, dim: (0, 0) })
}

/// # Safety
/// `out` holds `n` RGBQUADs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDIBColorTable(hdc: usize, start: u32, n: u32, out: *mut u32) -> u32 {
    with(|g| {
        let Some(dc) = g.dc(hdc) else { return 0 };
        let Some(b) = g.bitmap(dc.bitmap as usize) else { return 0 };
        if b.dib.is_none() || b.bits.kind != Kind::Index {
            return 0;
        }
        let mut k = 0;
        for i in start..start.saturating_add(n) {
            let Some(&c) = b.palette.get(i as usize) else { break };
            let (r, gg, bb) = pixel::rgb(c);
            // SAFETY: the caller's array.
            unsafe { out.add(k).write_unaligned(bb | gg << 8 | r << 16) };
            k += 1;
        }
        k as u32
    })
}

/// # Safety
/// `colors` holds `n` RGBQUADs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDIBColorTable(hdc: usize, start: u32, n: u32, colors: *const u32) -> u32 {
    with(|g| {
        let Some(dc) = g.dc(hdc) else { return 0 };
        let bm = dc.bitmap as usize;
        let Some(b) = g.bitmap_mut(bm) else { return 0 };
        if b.dib.is_none() || b.bits.kind != Kind::Index {
            return 0;
        }
        let mut k = 0;
        for i in start..start.saturating_add(n) {
            let Some(e) = b.palette.get_mut(i as usize) else { break };
            // SAFETY: the caller's array.
            let q = unsafe { colors.add(k).read_unaligned() };
            *e = pixel::colorref((q >> 16) & 0xFF, (q >> 8) & 0xFF, q & 0xFF);
            k += 1;
        }
        k as u32
    })
}

/// A pattern brush's pixels from a bitmap.
pub fn pattern_of(b: &Bitmap) -> Pattern {
    let (w, h) = (b.bits.width, b.bits.height);
    let mut pixels = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            // SAFETY: inside the bitmap.
            pixels.push(unsafe { b.bits.get(x, y) });
        }
    }
    let kind = if b.bits.kind == Kind::Index && b.bits.bpp == 1 && b.dib.is_none() { Kind::Mono } else { b.bits.kind };
    Pattern { width: w, height: h, kind, pixels, palette: b.palette.clone() }
}

/// A pattern brush's pixels from a packed DIB.
///
/// # Safety
/// `dib` is a packed DIB.
pub unsafe fn pattern_of_packed(dib: *const u8, usage: u32) -> Option<Pattern> {
    // SAFETY: the caller's packed DIB.
    let d = unsafe { parse(dib, usage, &DEFAULT_PALETTE) }?;
    // The bits follow the header and the colour table of a palette image
    // or the masks; a 16, 24 or 32-bit image's biClrUsed colours are not
    // skipped (measured: they are read as its first pixels).
    let table = if d.bpp > 8 && d.compression == 0 { 0 } else { d.table };
    // SAFETY: the bits follow the header and that table.
    let bits = d.bits(unsafe { dib.add(d.header + table) } as *mut u8);
    let mut pixels = Vec::new();
    for y in 0..bits.height {
        for x in 0..bits.width {
            // SAFETY: inside the caller's DIB.
            pixels.push(unsafe { bits.get(x, y) });
        }
    }
    Some(Pattern { width: bits.width, height: bits.height, kind: d.kind, pixels, palette: d.palette })
}

// ----------------------------------------------------------- blits ----

/// What a blit reads from.
pub struct Source<'a> {
    pub bits: Bits,
    pub pal: &'a [u32],
    /// Device (0, 0) of the source DC in `bits`.
    pub ox: i32,
    pub oy: i32,
    /// The source DC's background colour.
    pub bk: u32,
}

impl<'a> Source<'a> {
    /// What DC `dc` shows; None for the screen DC.
    pub fn of(g: &'a Gdi, dc: &Dc) -> Option<Source<'a>> {
        let t = target(g, dc)?;
        Some(Source { bits: t.bits, pal: t.pal, ox: t.ox, oy: t.oy, bk: dc.a.bk })
    }

    /// The device rectangle there are pixels for.
    pub fn room(&self) -> Rect {
        Rect::new(-self.ox, -self.oy, self.bits.width - self.ox, self.bits.height - self.oy)
    }

    /// The pixel at device (x, y), if there is one.
    pub fn pixel(&self, x: i32, y: i32) -> Option<u32> {
        // SAFETY: inside the bitmap.
        self.room().contains(x, y).then(|| unsafe { self.bits.get(x + self.ox, y + self.oy) })
    }
}

/// The source indices folded into destination index i when shrinking
/// (the kept one and those dropped before it).
fn group(i: i32, dn: i32, sn: i32) -> (i32, i32) {
    let k = sample(i, dn, sn, false);
    let prev = if i == 0 { -1 } else { sample(i - 1, dn, sn, false) };
    (prev + 1, k)
}

/// A stretched or plain blit, all in device coordinates; rectangles
/// normalised, `flip` per axis. Returns the destination bounds drawn.
#[allow(clippy::too_many_arguments)]
fn blit(
    p: &mut Paint, dst_rect: Rect, src: Option<(&Source, Rect)>, flip: (bool, bool), rop3: u32, ink: &Ink, text: u32, bk: u32,
    stretch_mode: i32,
) {
    let t = &p.t;
    let mask = t.bits.mask();
    let (dw, dh) = (dst_rect.width(), dst_rect.height());
    if dw <= 0 || dh <= 0 {
        return;
    }
    let area = Rgn::combine(&Rgn::rect(dst_rect), p.clip, opos_gdi::region::Op::And);
    if area.is_empty() {
        return;
    }
    let (sw, sh) = src.map_or((dw, dh), |(_, r)| (r.width(), r.height()));
    let conv_src = src.map(|(s, _)| s);
    let mut conv = conv_src.map(|s| Conv::new(s.bits.kind, s.pal, t.bits.kind, t.pal, text, bk, s.bk));
    let plain = rop::table(rop3) == 0xCC && sw == dw && sh == dh && !flip.0 && !flip.1;
    if fast(t, &area, dst_rect, src, plain && conv.as_ref().is_some_and(|c| c.same), rop3, ink) {
        let b = area.bounds();
        p.bounds = if p.bounds.is_empty() { b } else { p.bounds.union(&b) };
        return;
    }
    // A blit within one bitmap reads a copy of the source.
    let snapshot: Option<Vec<u32>> = match src {
        Some((s, r)) if s.bits.base == t.bits.base => {
            let mut v = Vec::with_capacity((r.width() * r.height()) as usize);
            for y in r.top..r.bottom {
                for x in r.left..r.right {
                    // SAFETY: the source rectangle was clipped to its bitmap.
                    v.push(unsafe { s.bits.get(x + s.ox, y + s.oy) });
                }
            }
            Some(v)
        }
        _ => None,
    };
    let read = |sx: i32, sy: i32| -> u32 {
        let (s, r) = src.unwrap();
        match &snapshot {
            Some(v) => v[((sy - r.top) * r.width() + (sx - r.left)) as usize],
            // SAFETY: inside the clipped source rectangle.
            None => unsafe { s.bits.get(sx + s.ox, sy + s.oy) },
        }
    };
    let shrink_op = match stretch_mode {
        1 => Some(true),  // BLACKONWHITE: AND
        2 => Some(false), // WHITEONBLACK: OR
        _ => None,
    };
    for r in area.rects() {
        for y in r.top..r.bottom {
            let i = y - dst_rect.top;
            for x in r.left..r.right {
                let j = x - dst_rect.left;
                let s = match src {
                    None => 0,
                    Some((_, sr)) => {
                        let v = if plain {
                            read(sr.left + j, sr.top + i)
                        } else {
                            let sx = sample(j, dw, sw, flip.0);
                            let sy = sample(i, dh, sh, flip.1);
                            match shrink_op {
                                Some(and) if (sw > dw || sh > dh) => {
                                    let (gx0, gx1) = if sw > dw { group(j, dw, sw) } else { (sx, sx) };
                                    let (gy0, gy1) = if sh > dh { group(i, dh, sh) } else { (sy, sy) };
                                    let mut acc = if and { u32::MAX } else { 0 };
                                    for yy in gy0..=gy1 {
                                        for xx in gx0..=gx1 {
                                            let fx = if flip.0 { sw - 1 - xx } else { xx };
                                            let fy = if flip.1 { sh - 1 - yy } else { yy };
                                            let v = read(sr.left + fx, sr.top + fy);
                                            acc = if and { acc & v } else { acc | v };
                                        }
                                    }
                                    acc
                                }
                                _ => read(sr.left + sx, sr.top + sy),
                            }
                        };
                        conv.as_mut().unwrap().px(v)
                    }
                };
                let (bx, by) = (x + t.ox, y + t.oy);
                // SAFETY: inside the clip, so inside the target.
                unsafe {
                    let d = if rop::uses_dest(rop3) { t.bits.get(bx, by) } else { 0 };
                    let pat = if rop::uses_pattern(rop3) { ink.at(x, y).unwrap_or(0) } else { 0 };
                    t.bits.put(bx, by, rop::rop3(rop3, pat, s, d) & mask);
                }
            }
        }
    }
    let b = area.bounds();
    p.bounds = if p.bounds.is_empty() { b } else { p.bounds.union(&b) };
}

/// A blit whose destination the transform turns, or shears: each pixel in
/// it shows the source pixel under its centre (whatever the stretch mode);
/// nothing is drawn where the source has no pixels.
fn blit_turned(p: &mut Paint, place: &Place, src: Option<(&Source, Rect, (bool, bool))>, rop3: u32, ink: &Ink, a: &Attrs) {
    // A blit within one bitmap reads a copy of it.
    let copy = src.filter(|(s, ..)| s.bits.base == p.t.bits.base).map(|(s, ..)| Copied::new(&s.bits));
    let src = src.map(|(s, r, flip)| {
        let bits = copy.as_ref().map_or(s.bits, |c| c.bits);
        (Source { bits, ..*s }, r, flip)
    });
    let mut conv = src.as_ref().map(|(s, ..)| Conv::new(s.bits.kind, s.pal, p.t.bits.kind, p.t.pal, a.text, a.bk, s.bk));
    let size = src.as_ref().map_or((1, 1), |(_, r, _)| (r.width(), r.height()));
    let mask = p.t.bits.mask();
    place.each(p, size, |t, (x, y), (sx, sy)| {
        let s = match (&src, &mut conv) {
            (Some((s, r, flip)), Some(conv)) => {
                let sx = if flip.0 { size.0 - 1 - sx } else { sx };
                let sy = if flip.1 { size.1 - 1 - sy } else { sy };
                let Some(v) = s.pixel(r.left.saturating_add(sx), r.top.saturating_add(sy)) else { return };
                conv.px(v)
            }
            _ => 0,
        };
        let pat = ink.at(x, y).unwrap_or(0);
        let (x, y) = (x + t.ox, y + t.oy);
        // SAFETY: inside the clip, so inside the target.
        unsafe { t.bits.put(x, y, rop::rop3(rop3, pat, s, t.bits.get(x, y)) & mask) };
    });
}

/// A copy of a bitmap's pixels.
struct Copied {
    bits: Bits,
    _rows: Vec<u8>,
}

impl Copied {
    fn new(of: &Bits) -> Copied {
        let stride = Bits::row_bytes(of.width, of.bpp, 4);
        let mut rows = alloc::vec![0u8; stride * of.height as usize];
        for y in 0..of.height as usize {
            // SAFETY: a row of the bitmap into its place in the copy.
            unsafe { core::ptr::copy_nonoverlapping(of.base.offset(y as isize * of.stride), rows.as_mut_ptr().add(y * stride), stride) };
        }
        Copied { bits: Bits { base: rows.as_mut_ptr(), stride: stride as isize, ..*of }, _rows: rows }
    }
}

/// The fast ways of [`blit`], which does a pixel at a time: a plain copy
/// (SRCCOPY, no stretching, no conversion: `copy`) between bitmaps of one
/// byte-sized format, a row at a time; and a solid fill (PATCOPY with a
/// solid brush, BLACKNESS, WHITENESS) of a 32 bpp bitmap. Rows are copied
/// with SSE2 loops (`opos_gdi::rows`), which an emulator runs much faster
/// than the DLL's byte-wise `memmove`. Returns false to leave the blit to
/// the general loop: a copy within one bitmap through a clip of more than
/// one rectangle (where one rectangle's writes could reach another's
/// source) is one.
fn fast(t: &Target, area: &Rgn, dst_rect: Rect, src: Option<(&Source, Rect)>, copy: bool, rop3: u32, ink: &Ink) -> bool {
    let bits = &t.bits;
    match src {
        Some((s, sr)) if copy && s.bits.bpp == bits.bpp && bits.bpp >= 8 => {
            let same = s.bits.base == bits.base;
            if same && area.count() > 1 {
                return false;
            }
            let px = (bits.bpp / 8) as usize;
            let (dx, dy) = (sr.left - dst_rect.left, sr.top - dst_rect.top);
            for r in area.rects() {
                let n = r.width() as usize * px;
                // Within one bitmap, rows moving down go bottom first: down
                // in the bitmap, where two DCs on one surface (a window's
                // and its child's) have origins of their own.
                let down = same && dy + s.oy < t.oy;
                for k in 0..r.height() {
                    let y = if down { r.bottom - 1 - k } else { r.top + k };
                    let d = bits.base.wrapping_offset((y + t.oy) as isize * bits.stride).wrapping_add((r.left + t.ox) as usize * px);
                    let sp = s.bits.base.wrapping_offset((y + dy + s.oy) as isize * s.bits.stride).wrapping_add((r.left + dx + s.ox) as usize * px);
                    // SAFETY: the rectangle is inside the clip, so inside
                    // the target, and its source inside the clipped source
                    // rectangle; `copy` copes with overlap.
                    unsafe { opos_gdi::rows::copy(d, sp, n) };
                }
            }
            true
        }
        None if bits.bpp == 32 => {
            let v = match (rop::table(rop3), ink) {
                (0xF0, Ink::Solid(v)) => *v,
                (0x00, _) => 0,
                (0xFF, _) => u32::MAX,
                _ => return false,
            };
            for r in area.rects() {
                for y in r.top..r.bottom {
                    let d = bits.base.wrapping_offset((y + t.oy) as isize * bits.stride).wrapping_add((r.left + t.ox) as usize * 4);
                    // SAFETY: inside the clip, so inside the target.
                    unsafe { opos_gdi::rows::fill32(d as *mut u32, r.width() as usize, v) };
                }
            }
            true
        }
        _ => false,
    }
}

/// Normalises a destination extent: (start, size, mirrored). StretchBlt's
/// negative sizes cover `x + w + 1 ..= x`; PatBlt's and BitBlt's `x + w ..
/// x - 1` (`plus_one` false).
fn extent(x: i32, w: i32, plus_one: bool) -> (i32, i32, bool) {
    // (Saturating: coordinates near the ends of the 32-bit range must not
    // wrap round into the bitmap.)
    if w < 0 {
        (x.saturating_add(w).saturating_add(i32::from(plus_one)), w.saturating_neg(), true)
    } else {
        (x, w, false)
    }
}

/// The device pixel a logical rectangle starts at and its signed size in
/// pixels, along x and along y (negative also where the transform mirrors).
fn device_extent(map: &Xform, x: i32, y: i32, w: i32, h: i32) -> [(i32, i32); 2] {
    let (x0, y0) = map.point((x, y));
    if map.offset().is_some() {
        return [(x0, w), (y0, h)];
    }
    let (x1, y1) = map.point((x.saturating_add(w), y.saturating_add(h)));
    [(x0, x1.saturating_sub(x0)), (y0, y1.saturating_sub(y0))]
}

/// The rectangle at `x`, `y` of `w` x `h` (non-negative), its far edges
/// held at the end of the 32-bit range.
fn rect_at(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::new(x, y, x.saturating_add(w), y.saturating_add(h))
}

/// The destination of the source rectangle `s` cut to `c`: cut by the
/// same amounts on the same sides when not stretched, else in proportion
/// (measured on StretchBlt).
fn cut_destination(d: Rect, s: Rect, c: Rect) -> Rect {
    let (wn, hn, swn, shn) = (d.width(), d.height(), s.width(), s.height());
    if swn == wn && shn == hn {
        Rect::new(
            d.left.saturating_add(c.left.saturating_sub(s.left)),
            d.top.saturating_add(c.top.saturating_sub(s.top)),
            d.right.saturating_sub(s.right.saturating_sub(c.right)),
            d.bottom.saturating_sub(s.bottom.saturating_sub(c.bottom)),
        )
    } else {
        let scale = |d0: i32, dn: i32, s0: i32, sn: i32, v: i32| {
            (i64::from(d0) + (i64::from(v) - i64::from(s0)) * i64::from(dn) / i64::from(sn.max(1))).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
        };
        Rect::new(
            scale(d.left, wn, s.left, swn, c.left),
            scale(d.top, hn, s.top, shn, c.top),
            scale(d.left, wn, s.left, swn, c.right),
            scale(d.top, hn, s.top, shn, c.bottom),
        )
    }
}

/// The blit machinery shared by BitBlt, StretchBlt and PatBlt (logical
/// coordinates). A source DC whose transform turns is refused.
#[allow(clippy::too_many_arguments)]
fn stretch(dst: usize, x: i32, y: i32, w: i32, h: i32, src: usize, sx: i32, sy: i32, sw: i32, sh: i32, rop3: u32) -> i32 {
    let needs_src = rop::uses_source(rop3);
    with(|g| {
        let bounds = {
            let gi: &Gdi = g;
            let Some(ddc) = gi.dc(dst) else { return 0 };
            let sdc = if needs_src {
                match gi.dc(src) {
                    Some(s) => Some(s),
                    None => return 0,
                }
            } else {
                None
            };
            let from = match sdc {
                Some(sdc) => {
                    let map = sdc.a.map();
                    if !map.upright() {
                        sys::set_error(ERROR_INVALID_PARAMETER);
                        return 0;
                    }
                    let Some(s) = Source::of(gi, sdc) else { return 0 };
                    Some((s, device_extent(&map, sx, sy, sw, sh)))
                }
                None => None,
            };
            let Some(t) = target(gi, ddc) else { return 1 };
            let ink = brush_ink(gi, ddc, &t, ddc.brush, true);
            let mut p = Paint::new(t, &ddc.eff, ddc.a.rop2 as u32);
            let map = ddc.a.map();
            let to = device_extent(&map, x, y, w, h);
            // One pixel off for mirrored sizes, but not in a plain copy.
            let plus_one = from.as_ref().is_some_and(|(_, e)| !map.upright() || e.map(|e| e.1) != to.map(|e| e.1));
            let from = from.map(|(s, e)| {
                let ((sx, sw, fx), (sy, sh, fy)) = (extent(e[0].0, e[0].1, plus_one), extent(e[1].0, e[1].1, plus_one));
                (s, rect_at(sx, sy, sw, sh), (fx, fy))
            });
            if !map.upright() {
                blit_turned(&mut p, &Place::new(&map, x, y, w, h), from.as_ref().map(|(s, r, flip)| (s, *r, *flip)), rop3, &ink, &ddc.a);
            } else {
                let ((dx, dw, fx), (dy, dh, fy)) = (extent(to[0].0, to[0].1, plus_one), extent(to[1].0, to[1].1, plus_one));
                let mut drect = rect_at(dx, dy, dw, dh);
                let mut flip = (fx, fy);
                let mut part = None;
                if let Some((s, srect, sflip)) = &from {
                    flip = (fx != sflip.0, fy != sflip.1);
                    // The source as far as its bitmap goes; the destination
                    // is cut by the same amounts, on the same sides
                    // (measured).
                    let c = srect.intersect(&s.room());
                    if c.is_empty() {
                        return 1;
                    }
                    drect = cut_destination(drect, *srect, c);
                    part = Some((s, c));
                }
                blit(&mut p, drect, part, flip, rop3, &ink, ddc.a.text, ddc.a.bk, ddc.a.stretch);
            }
            p.bounds
        };
        touched(g, dst, bounds);
        1
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn BitBlt(dst: usize, x: i32, y: i32, w: i32, h: i32, src: usize, sx: i32, sy: i32, rop3: u32) -> i32 {
    stretch(dst, x, y, w, h, src, sx, sy, w, h, rop3)
}

#[unsafe(no_mangle)]
pub extern "system" fn StretchBlt(dst: usize, x: i32, y: i32, w: i32, h: i32, src: usize, sx: i32, sy: i32, sw: i32, sh: i32, rop3: u32) -> i32 {
    stretch(dst, x, y, w, h, src, sx, sy, sw, sh, rop3)
}

#[unsafe(no_mangle)]
pub extern "system" fn PatBlt(dst: usize, x: i32, y: i32, w: i32, h: i32, rop3: u32) -> i32 {
    if rop::uses_source(rop3) {
        return 0;
    }
    stretch(dst, x, y, w, h, 0, 0, 0, 0, 0, rop3)
}

/// OpOS's own, for user32's FillRect, FrameRect and InvertRect: a
/// rectangle (logical, normalised) with brush `brush` (0: none) and
/// raster operation `rop3`, whatever the DC's brush.
///
/// # Safety
/// `r` points at a RECT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpGdiFillRect(dst: usize, r: *const Rect, brush: usize, rop3: u32) -> i32 {
    if r.is_null() {
        return 0;
    }
    // SAFETY: the caller's RECT.
    let rc = unsafe { r.read_unaligned() }.ordered();
    with(|g| {
        let bounds = {
            let gi: &Gdi = g;
            let Some(dc) = gi.dc(dst) else { return 0 };
            if brush != 0 && !matches!(gi.get(brush), Some(Obj::Brush(_))) {
                return 0;
            }
            let Some(t) = target(gi, dc) else { return 1 };
            let map = dc.a.map();
            let ink = if brush != 0 { brush_ink(gi, dc, &t, brush as u32, true) } else { Ink::None };
            let mut p = Paint::new(t, &dc.eff, rop::R2_COPYPEN);
            if map.upright() {
                blit(&mut p, map.rect(&rc), None, (false, false), rop3, &ink, dc.a.text, dc.a.bk, 3);
            } else {
                blit_turned(&mut p, &Place::Turned { rect: rc, map }, None, rop3, &ink, &dc.a);
            }
            p.bounds
        };
        touched(g, dst, bounds);
        1
    })
}

// ------------------------------------------------- DIB conversion ----

/// The colour table GetDIBits gives for `bpp`, from bitmap `b`.
fn table_for(b: &Bitmap, bpp: u32) -> Vec<u32> {
    if b.bits.kind == Kind::Index && b.bits.bpp == bpp && b.dib.is_some() {
        return b.palette.clone();
    }
    match bpp {
        1 => alloc::vec![0, 0xFF_FFFF],
        4 => VGA_PALETTE.to_vec(),
        _ => palette_256(),
    }
}

/// Writes a BITMAPINFOHEADER's fields (and colour table) for GetDIBits.
///
/// # Safety
/// `bmi` is a writable BITMAPINFO with room for the table.
unsafe fn write_info(bmi: *mut u8, d: &DibDesc, table: &[u32]) {
    // SAFETY: the caller's BITMAPINFO.
    unsafe {
        if d.header == 12 {
            // BITMAPCOREHEADER: no more fields; a table of RGBTRIPLEs
            // (measured: nothing written past it, nor past the header for
            // 16 bits and more).
            if d.bpp <= 8 {
                for (i, &c) in table.iter().enumerate() {
                    let (r, g, b) = pixel::rgb(c);
                    let at = bmi.add(12 + 3 * i);
                    at.write(b as u8);
                    at.add(1).write(g as u8);
                    at.add(2).write(r as u8);
                }
            }
            return;
        }
        (bmi.add(20) as *mut u32).write_unaligned(d.size() as u32);
        (bmi.add(32) as *mut u32).write_unaligned(0);
        let hs = d.header;
        if d.bpp <= 8 {
            for (i, &c) in table.iter().enumerate() {
                let (r, g, b) = pixel::rgb(c);
                (bmi.add(hs + 4 * i) as *mut u32).write_unaligned(b | g << 8 | r << 16);
            }
        } else if d.compression == 3 && hs == 40 {
            for (i, m) in d.masks.iter().enumerate() {
                (bmi.add(hs + 4 * i) as *mut u32).write_unaligned(*m);
            }
        }
    }
}

/// # Safety
/// `bits` holds `lines` rows of the DIB `bmi` describes (or is null);
/// `bmi` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDIBits(hdc: usize, hbm: usize, start: u32, lines: u32, bits: *mut u8, bmi: *mut u8, _usage: u32) -> i32 {
    if bmi.is_null() {
        return 0;
    }
    with(|g| {
        if g.dc(hdc).is_none() {
            return 0;
        }
        let Some(b) = g.bitmap(hbm) else { return 0 };
        // SAFETY: the caller's header.
        let core = unsafe { (bmi as *const u32).read_unaligned() } == 12;
        // SAFETY: the caller's header (BITMAPCOREHEADER's bcBitCount is at
        // 10, BITMAPINFOHEADER's biBitCount at 14).
        let bpp_asked = unsafe { (bmi.add(if core { 10 } else { 14 }) as *const u16).read_unaligned() };
        let (w, h) = (b.bits.width, b.bits.height);
        if bpp_asked == 0 && core {
            // Describe the bitmap in the 12 bytes there are (measured: 24
            // bits for a 32-bit bitmap).
            let bpp = if b.bits.bpp <= 8 { b.bits.bpp } else { 24 };
            // SAFETY: the caller's header.
            unsafe {
                let w16 = |at: usize, v: u16| (bmi.add(at) as *mut u16).write_unaligned(v);
                w16(4, w as u16);
                w16(6, h as u16);
                w16(8, 1);
                w16(10, bpp as u16);
            }
            return 1;
        }
        if bpp_asked == 0 {
            // Describe the bitmap.
            let bpp = b.bits.bpp;
            let compression = if bpp == 32 || bpp == 16 && b.bits.kind == Kind::Rgb565 { 3 } else { 0 };
            // SAFETY: the caller's header.
            unsafe {
                let w32 = |at: usize, v: u32| (bmi.add(at) as *mut u32).write_unaligned(v);
                w32(4, w as u32);
                w32(8, h as u32);
                (bmi.add(12) as *mut u16).write_unaligned(1);
                (bmi.add(14) as *mut u16).write_unaligned(bpp as u16);
                w32(16, compression);
                w32(20, (Bits::row_bytes(w, bpp, 4) * h as usize) as u32);
                w32(32, 0);
            }
            return 1;
        }
        let pal = dc_palette(g, hdc);
        let mut table = table_for(b, u32::from(bpp_asked));
        // SAFETY: the caller's BITMAPINFO (its table is ours to fill).
        let Some(mut d) = (unsafe {
            // Parse with a provisional table so the shape is known.
            parse(bmi, 0, &pal)
        }) else {
            return 0;
        };
        if d.bpp <= 8 {
            table.resize(1 << d.bpp, 0);
            d.palette = table.clone();
        }
        // SAFETY: as above.
        unsafe { write_info(bmi, &d, &table) };
        if bits.is_null() {
            return h;
        }
        // The buffer holds the band only: scanlines start..start + n.
        let first = start.min(i32::MAX as u32) as i32;
        let n = (lines.min(i32::MAX as u32) as i32).min(d.rows().saturating_sub(first)).max(0);
        let out = d.band(bits, n);
        let mut conv = Conv::new(b.bits.kind, &b.palette, d.kind, &d.palette, 0, 0xFF_FFFF, 0xFF_FFFF);
        let width = out.width.min(w);
        for k in 0..n {
            // DIB scanline `first + k` (numbered from the bottom for a
            // bottom-up DIB), its row in the band and the bitmap row it
            // shows.
            let line = first + k;
            let (orow, brow) = if d.height > 0 { (n - 1 - k, h - 1 - line) } else { (k, line) };
            if brow < 0 || brow >= h {
                continue;
            }
            // The row's padding comes out as zeros (measured).
            // SAFETY: the row lies in the caller's buffer.
            unsafe { core::ptr::write_bytes(out.base.offset(orow as isize * out.stride), 0, Bits::row_bytes(out.width, out.bpp, 4)) };
            for x in 0..width {
                // SAFETY: inside the bitmap and the caller's buffer.
                unsafe { out.put(x, orow, conv.px(b.bits.get(x, brow))) };
            }
        }
        n
    })
}

/// Copies DIB rows into a bitmap: scanlines `start..start + lines` of the
/// DIB (bottom-up numbering for bottom-up DIBs).
fn dib_to_bitmap(b: &Bitmap, d: &DibDesc, bits: *const u8, start: u32, lines: u32) -> i32 {
    // The buffer holds the band only: scanlines start..start + n.
    let first = start.min(i32::MAX as u32) as i32;
    let n = (lines.min(i32::MAX as u32) as i32).min(d.rows().saturating_sub(first)).max(0);
    let src = d.band(bits as *mut u8, n);
    let mut conv = Conv::new(d.kind, &d.palette, b.bits.kind, &b.palette, 0, 0xFF_FFFF, 0xFF_FFFF);
    let h = b.bits.height;
    let width = src.width.min(b.bits.width);
    for k in 0..n {
        let line = first + k;
        let (srow, brow) = if d.height > 0 { (n - 1 - k, h - 1 - line) } else { (k, line) };
        if brow < 0 || brow >= h {
            continue;
        }
        for x in 0..width {
            // SAFETY: inside the caller's DIB and the bitmap.
            unsafe { b.bits.put(x, brow, conv.px(src.get(x, srow))) };
        }
    }
    n
}

/// # Safety
/// `bits` holds the rows `bmi` describes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDIBits(hdc: usize, hbm: usize, start: u32, lines: u32, bits: *const u8, bmi: *const u8, usage: u32) -> i32 {
    if bits.is_null() {
        return 0;
    }
    with(|g| {
        let pal = dc_palette(g, hdc);
        // SAFETY: the caller's BITMAPINFO.
        let Some(d) = (unsafe { parse(bmi, usage, &pal) }) else { return 0 };
        let Some(b) = g.bitmap(hbm) else { return 0 };
        dib_to_bitmap(b, &d, bits, start, lines)
    })
}

/// # Safety
/// `bih` is a BITMAPINFOHEADER; `bits` and `bmi` as for SetDIBits.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDIBitmap(hdc: usize, bih: *const u8, init: u32, bits: *const u8, bmi: *const u8, usage: u32) -> usize {
    if bih.is_null() {
        return 0;
    }
    // SAFETY: the caller's header.
    let (w, h) = unsafe { ((bih.add(4) as *const i32).read_unaligned(), (bih.add(8) as *const i32).read_unaligned()) };
    let bm = if hdc == 0 {
        match new_ddb(w, h.abs(), 32) {
            Some(b) => add_bitmap(b),
            None => 0,
        }
    } else {
        CreateCompatibleBitmap(hdc, w, h.abs())
    };
    if bm != 0 && init & 4 != 0 && !bits.is_null() {
        // SAFETY: forwarded.
        unsafe { SetDIBits(hdc, bm, 0, u32::MAX >> 1, bits, bmi, usage) };
    }
    bm
}

/// A blit from a DIB in memory (StretchDIBits, SetDIBitsToDevice).
#[allow(clippy::too_many_arguments)]
///
/// `band`: the buffer holds only scanlines `start..start + lines` of the
/// DIB (SetDIBitsToDevice); the source rectangle is in the whole DIB's
/// coordinates, and only its part inside the band is drawn.
fn dib_blit(
    hdc: usize, x: i32, y: i32, w: i32, h: i32, sx: i32, sy: i32, sw: i32, sh: i32, bits: *const u8, bmi: *const u8, usage: u32, rop3: u32,
    band: Option<(u32, u32)>,
) -> i32 {
    with(|g| {
        let pal = dc_palette(g, hdc);
        // SAFETY: the caller's BITMAPINFO.
        let Some(d) = (unsafe { parse(bmi, usage, &pal) }) else { return 0 };
        let bounds = {
            let gi: &Gdi = g;
            let Some(dc) = gi.dc(hdc) else { return 0 };
            let Some(t) = target(gi, dc) else { return d.rows() };
            // The rows the buffer holds, from the whole DIB's top: `skip`
            // rows of the DIB above the buffer's first.
            let (src_bits, skip) = match band {
                None => (d.bits(bits as *mut u8), 0),
                Some((start, lines)) => {
                    let first = start.min(i32::MAX as u32) as i32;
                    let n = (lines.min(i32::MAX as u32) as i32).min(d.rows().saturating_sub(first)).max(0);
                    let skip = if d.height > 0 { d.rows() - first - n } else { first };
                    (d.band(bits as *mut u8, n), skip)
                }
            };
            // Source rows from the top: a bottom-up DIB's y counts from its
            // bottom edge.
            let top = if d.height > 0 { d.rows().saturating_sub(sy).saturating_sub(sh.saturating_abs()) } else { sy };
            let map = dc.a.map();
            let to = if band.is_some() {
                // SetDIBitsToDevice: only the place is logical.
                let (x, y) = map.point((x, y));
                [(x, w), (y, h)]
            } else {
                device_extent(&map, x, y, w, h)
            };
            let ((x0, wn, fx), (y0, hn, fy)) = (extent(to[0].0, to[0].1, true), extent(to[1].0, to[1].1, true));
            let mut drect = rect_at(x0, y0, wn, hn);
            let (sx0, swn, sfx) = extent(sx, sw, true);
            let shn = sh.saturating_abs();
            // In the buffer's rows.
            let srect = rect_at(sx0, top.saturating_sub(skip), swn, shn);
            let c = srect.intersect(&Rect::new(0, 0, src_bits.width, src_bits.height));
            if c.is_empty() {
                // Nothing of the source is in the DIB (or the band): Windows
                // returns 0 from StretchDIBits (measured).
                return if band.is_some() { d.rows() } else { 0 };
            }
            let ink = brush_ink(gi, dc, &t, dc.brush, true);
            let s = Source { bits: src_bits, pal: &d.palette, ox: 0, oy: 0, bk: 0xFF_FFFF };
            let mut p = Paint::new(t, &dc.eff, dc.a.rop2 as u32);
            if band.is_none() && !map.upright() {
                blit_turned(&mut p, &Place::new(&map, x, y, w, h), Some((&s, srect, (sfx, sh < 0))), rop3, &ink, &dc.a);
            } else {
                // Stretched too: the destination is cut in proportion, so
                // that nothing outside the DIB is read.
                drect = cut_destination(drect, srect, c);
                blit(&mut p, drect, Some((&s, c)), (fx != sfx, fy != (sh < 0)), rop3, &ink, dc.a.text, dc.a.bk, dc.a.stretch);
            }
            p.bounds
        };
        touched(g, hdc, bounds);
        d.rows()
    })
}

/// # Safety
/// `bits` holds the DIB `bmi` describes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StretchDIBits(
    hdc: usize, x: i32, y: i32, w: i32, h: i32, sx: i32, sy: i32, sw: i32, sh: i32, bits: *const u8, bmi: *const u8, usage: u32, rop3: u32,
) -> i32 {
    if bits.is_null() {
        return 0;
    }
    dib_blit(hdc, x, y, w, h, sx, sy, sw, sh, bits, bmi, usage, rop3, None)
}

/// # Safety
/// `bits` holds scanlines `start..start + lines` of the DIB `bmi`
/// describes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDIBitsToDevice(
    hdc: usize, x: i32, y: i32, w: u32, h: u32, sx: i32, sy: i32, start: u32, lines: u32, bits: *const u8, bmi: *const u8, usage: u32,
) -> i32 {
    if bits.is_null() {
        return 0;
    }
    let (w, h) = (w.min(i32::MAX as u32) as i32, h.min(i32::MAX as u32) as i32);
    let r = dib_blit(hdc, x, y, w, h, sx, sy, w, h, bits, bmi, usage, rop::SRCCOPY, Some((start, lines)));
    if r == 0 { 0 } else { lines as i32 }
}
