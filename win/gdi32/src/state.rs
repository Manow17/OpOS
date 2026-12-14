//! gdi32's objects and the handle table, under one lock.
//!
//! A handle is `uniqueness << 24 | type code << 16 | slot`, with the
//! type codes Windows uses in its handles (DC 0x01, region 0x04, bitmap
//! 0x05, palette 0x08, font 0x0A, brush 0x10, pen 0x30, extended pen
//! 0x50) and 0x80 added for stock objects. A handle whose slot was reused
//! no longer matches (the uniqueness byte changes).

use crate::sys;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use opos_gdi::pixel::{Bits, Kind};
use opos_gdi::{Rect, Rgn};

pub const OBJ_PEN: u32 = 1;
pub const OBJ_BRUSH: u32 = 2;
pub const OBJ_DC: u32 = 3;
pub const OBJ_PAL: u32 = 5;
pub const OBJ_FONT: u32 = 6;
pub const OBJ_BITMAP: u32 = 7;
pub const OBJ_REGION: u32 = 8;
pub const OBJ_MEMDC: u32 = 10;
pub const OBJ_EXTPEN: u32 = 11;

pub const PS_SOLID: u32 = 0;
pub const PS_NULL: u32 = 5;
pub const PS_INSIDEFRAME: u32 = 6;
pub const PS_STYLE_MASK: u32 = 0xF;
pub const PS_ENDCAP_MASK: u32 = 0xF00;
pub const PS_ENDCAP_FLAT: u32 = 0x200;
pub const PS_ENDCAP_SQUARE: u32 = 0x100;
pub const PS_JOIN_MASK: u32 = 0xF000;
pub const PS_JOIN_MITER: u32 = 0x2000;
pub const PS_JOIN_BEVEL: u32 = 0x1000;
pub const PS_GEOMETRIC: u32 = 0x10000;

pub const BS_SOLID: u32 = 0;
pub const BS_NULL: u32 = 1;
pub const BS_HATCHED: u32 = 2;
pub const BS_PATTERN: u32 = 3;
pub const BS_DIBPATTERN: u32 = 5;
pub const BS_DIBPATTERNPT: u32 = 6;

/// The 20 colours of the default palette (COLORREFs), which
/// PALETTEINDEX(n) picks from.
pub const DEFAULT_PALETTE: [u32; 20] = [
    0x000000, 0x000080, 0x008000, 0x008080, 0x800000, 0x800080, 0x808000, 0xC0C0C0, 0xC0DCC0, 0xF0CAA6, 0xF0FBFF, 0xA4A0A0, 0x808080, 0x0000FF,
    0x00FF00, 0x00FFFF, 0xFF0000, 0xFF00FF, 0xFFFF00, 0xFFFFFF,
];

/// The 16 colours of a 4 bpp DIB GetDIBits makes (the VGA colours).
pub const VGA_PALETTE: [u32; 16] = [
    0x000000, 0x000080, 0x008000, 0x008080, 0x800000, 0x800080, 0x808000, 0x808080, 0xC0C0C0, 0x0000FF, 0x00FF00, 0x00FFFF, 0xFF0000, 0xFF00FF,
    0xFFFF00, 0xFFFFFF,
];

/// The RGB a COLORREF stands for: PALETTEINDEX(n) (top byte 1) is entry
/// n of the default palette; PALETTERGB (2) and plain colours are their
/// low 24 bits.
pub fn rgb_of(cr: u32) -> u32 {
    if cr >> 24 == 1 { DEFAULT_PALETTE[(cr & 0xFFFF) as usize % 20] } else { cr & 0xFF_FFFF }
}

#[derive(Clone, Copy)]
pub struct Pen {
    pub style: u32,
    pub width: i32,
    pub color: u32,
    pub ext: bool,
}

pub struct Pattern {
    pub width: i32,
    pub height: i32,
    pub kind: Kind,
    /// Raw pixel values of the pattern bitmap, rows top-down.
    pub pixels: Vec<u32>,
    pub palette: Vec<u32>,
}

pub struct Brush {
    pub style: u32,
    pub color: u32,
    pub hatch: usize,
    pub pattern: Option<Pattern>,
}

/// Where a bitmap's pixels live.
pub enum Storage {
    Heap(Vec<u8>),
    /// VirtualAlloc'ed (base).
    Virtual(usize),
    /// A view of a file mapping (MapViewOfFile base).
    View(usize),
}

/// What a DIB section was made with (for GetObject).
#[derive(Clone, Copy)]
pub struct Dib {
    pub width: i32,
    pub height: i32,
    pub bpp: u16,
    pub compression: u32,
    pub size_image: u32,
    pub clr_used: u32,
    pub masks: [u32; 3],
    pub section: usize,
    pub offset: u32,
}

pub struct Bitmap {
    pub bits: Bits,
    pub storage: Storage,
    /// Index bitmaps: the colours (COLORREFs).
    pub palette: Vec<u32>,
    pub dib: Option<Dib>,
    /// The DC it is selected into (a handle), or 0.
    pub dc: u32,
    pub dim: (i32, i32),
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        match self.storage {
            Storage::Heap(_) => {}
            Storage::Virtual(base) => sys::free_pages(base),
            Storage::View(base) => sys::unmap_view(base),
        }
    }
}

pub struct Palette {
    pub entries: Vec<u32>,
}

pub struct Font {
    /// The LOGFONTW it was made from.
    pub log: [u8; 92],
}

/// A window surface a DC draws into (the top-level window's section).
#[derive(Clone, Copy)]
pub struct Surface {
    /// The window whose surface it is (for damage reports).
    pub hwnd: usize,
    pub bits: Bits,
    /// Where the DC's device (0, 0) is in the surface, and on the screen.
    pub org: (i32, i32),
    pub screen: (i32, i32),
}

/// The attributes SaveDC keeps.
#[derive(Clone)]
pub struct Attrs {
    pub text: u32,
    pub bk: u32,
    pub bk_mode: i32,
    pub rop2: i32,
    pub fill: i32,
    pub stretch: i32,
    pub map_mode: i32,
    pub vp_org: (i32, i32),
    pub win_org: (i32, i32),
    pub vp_ext: (i32, i32),
    pub win_ext: (i32, i32),
    pub pos: (i32, i32),
    pub pen_color: u32,
    pub brush_color: u32,
    pub brush_org: (i32, i32),
    pub text_align: u32,
    pub char_extra: i32,
    /// SetTextJustification: extra pixels and the break characters they
    /// go to.
    pub just: (i32, i32),
    pub arc_direction: i32,
    pub layout: u32,
    pub relabs: i32,
    pub icm: i32,
    pub graphics_mode: i32,
    /// The clip region (device coordinates); None: no clipping beyond the
    /// visible region.
    pub clip: Option<Rgn>,
}

impl Attrs {
    pub fn new() -> Attrs {
        Attrs {
            text: 0,
            bk: 0xFF_FFFF,
            bk_mode: 2,
            rop2: 13,
            fill: 1,
            stretch: 1,
            map_mode: 1,
            vp_org: (0, 0),
            win_org: (0, 0),
            vp_ext: (1, 1),
            win_ext: (1, 1),
            pos: (0, 0),
            pen_color: 0,
            brush_color: 0xFF_FFFF,
            brush_org: (0, 0),
            text_align: 0,
            char_extra: 0,
            just: (0, 0),
            arc_direction: 1,
            layout: 0,
            relabs: 1,
            icm: 1,
            graphics_mode: 1,
            clip: None,
        }
    }
}

pub struct Saved {
    pub a: Attrs,
    pub bitmap: u32,
    pub pen: u32,
    pub brush: u32,
    pub font: u32,
    pub palette: u32,
}

pub struct Dc {
    /// OBJ_DC or OBJ_MEMDC.
    pub kind: u32,
    /// A window DC's surface; None for memory DCs (and the screen DC,
    /// which has neither).
    pub surface: Option<Surface>,
    pub screen: bool,
    pub bitmap: u32,
    pub pen: u32,
    pub brush: u32,
    pub font: u32,
    pub palette: u32,
    pub a: Attrs,
    /// What the device shows (device coordinates): the bitmap's
    /// rectangle, or the window's visible part.
    pub vis: Rgn,
    /// `vis` and the clip region together: where drawing lands.
    pub eff: Rgn,
    pub saved: Vec<Saved>,
    /// Pixels changed in the surface since the last report (surface
    /// coordinates).
    pub dirty: Rect,
}

impl Dc {
    /// Works the effective clip out again.
    pub fn update_eff(&mut self) {
        self.eff = match &self.a.clip {
            None => self.vis.clone(),
            Some(c) => Rgn::combine(&self.vis, c, opos_gdi::region::Op::And),
        };
    }

    /// Logical to device coordinates (MM_TEXT: origins only).
    pub fn to_dev(&self, x: i32, y: i32) -> (i32, i32) {
        (x - self.a.win_org.0 + self.a.vp_org.0, y - self.a.win_org.1 + self.a.vp_org.1)
    }

    pub fn to_log(&self, x: i32, y: i32) -> (i32, i32) {
        (x - self.a.vp_org.0 + self.a.win_org.0, y - self.a.vp_org.1 + self.a.win_org.1)
    }

    /// The offset that takes logical to device coordinates.
    pub fn offset(&self) -> (i32, i32) {
        (self.a.vp_org.0 - self.a.win_org.0, self.a.vp_org.1 - self.a.win_org.1)
    }
}

pub enum Obj {
    Pen(Pen),
    Brush(Brush),
    Bitmap(Bitmap),
    Region(Rgn),
    Palette(Palette),
    Font(Font),
    Dc(Box<Dc>),
}

impl Obj {
    /// The type code in handles.
    pub fn code(&self) -> u32 {
        match self {
            Obj::Dc(_) => 0x01,
            Obj::Region(_) => 0x04,
            Obj::Bitmap(_) => 0x05,
            Obj::Palette(_) => 0x08,
            Obj::Font(_) => 0x0A,
            Obj::Brush(_) => 0x10,
            Obj::Pen(p) => {
                if p.ext {
                    0x50
                } else {
                    0x30
                }
            }
        }
    }

    /// GetObjectType's answer.
    pub fn kind(&self) -> u32 {
        match self {
            Obj::Dc(d) => d.kind,
            Obj::Region(_) => OBJ_REGION,
            Obj::Bitmap(_) => OBJ_BITMAP,
            Obj::Palette(_) => OBJ_PAL,
            Obj::Font(_) => OBJ_FONT,
            Obj::Brush(_) => OBJ_BRUSH,
            Obj::Pen(p) => {
                if p.ext {
                    OBJ_EXTPEN
                } else {
                    OBJ_PEN
                }
            }
        }
    }
}

pub struct Slot {
    pub uniq: u8,
    pub stock: bool,
    /// How many DCs have it selected (pens, brushes, fonts, palettes).
    pub selected: u32,
    /// DeleteObject came while it was selected: it goes when deselected.
    pub doomed: bool,
    pub obj: Option<Obj>,
}

pub struct Gdi {
    pub slots: Vec<Slot>,
    pub free: Vec<u32>,
    /// GetStockObject(0..=19), 0 where there is none.
    pub stock: [u32; 20],
    /// The 1x1 monochrome bitmap memory DCs start with.
    pub default_bitmap: u32,
    pub screen: (i32, i32),
    /// Window DCs with unreported damage.
    pub dirty_dcs: Vec<u32>,
    /// The fonts (made at first use).
    pub fonts: Option<crate::font::Fonts>,
}

pub const STOCK_FLAG: u32 = 0x0080_0000;

impl Gdi {
    /// Adds an object; its handle (0 if the table is full).
    pub fn add(&mut self, obj: Obj) -> u32 {
        let code = obj.code();
        let index = match self.free.pop() {
            Some(i) => i,
            None => {
                if self.slots.len() >= 0xFFFF {
                    return 0;
                }
                self.slots.push(Slot { uniq: 0, stock: false, selected: 0, doomed: false, obj: None });
                self.slots.len() as u32 - 1
            }
        };
        let s = &mut self.slots[index as usize];
        s.uniq = (s.uniq % 0x7F) + 1;
        s.stock = false;
        s.selected = 0;
        s.doomed = false;
        s.obj = Some(obj);
        (u32::from(s.uniq) << 24) | (code << 16) | index
    }

    /// The slot a handle names, if it is current.
    pub fn slot_index(&self, h: usize) -> Option<usize> {
        if h > u32::MAX as usize && h < 0xFFFF_FFFF_0000_0000 {
            return None;
        }
        let h = h as u32;
        let i = (h & 0xFFFF) as usize;
        let s = self.slots.get(i)?;
        let o = s.obj.as_ref()?;
        if u32::from(s.uniq) != (h >> 24) & 0x7F || o.code() != (h >> 16) & 0x7F {
            return None;
        }
        Some(i)
    }

    pub fn get(&self, h: usize) -> Option<&Obj> {
        self.slot_index(h).and_then(|i| self.slots[i].obj.as_ref())
    }

    pub fn get_mut(&mut self, h: usize) -> Option<&mut Obj> {
        self.slot_index(h).and_then(move |i| self.slots[i].obj.as_mut())
    }

    pub fn slot(&self, h: usize) -> Option<&Slot> {
        self.slot_index(h).map(|i| &self.slots[i])
    }

    pub fn slot_mut(&mut self, h: usize) -> Option<&mut Slot> {
        self.slot_index(h).map(move |i| &mut self.slots[i])
    }

    /// The font table.
    pub fn fonts(&mut self) -> &mut crate::font::Fonts {
        self.fonts.get_or_insert_with(crate::font::Fonts::new)
    }

    /// One DC fewer has object `h` (a pen, brush, font or palette)
    /// selected; it goes if DeleteObject came meanwhile and no DC has it.
    pub fn deselect(&mut self, h: usize) {
        let Some(s) = self.slot_mut(h) else { return };
        s.selected = s.selected.saturating_sub(1);
        if s.selected == 0 && s.doomed {
            self.remove(h);
        }
    }

    /// Bitmap `h` is no longer selected into a DC; it goes if DeleteObject
    /// came meanwhile.
    pub fn unbind_bitmap(&mut self, h: usize) {
        let Some(b) = self.bitmap_mut(h) else { return };
        b.dc = 0;
        if self.slot(h).is_some_and(|s| s.doomed && s.selected == 0) {
            self.remove(h);
        }
    }

    /// Takes an object out of the table (its handle becomes invalid).
    pub fn remove(&mut self, h: usize) -> Option<Obj> {
        let i = self.slot_index(h)?;
        let o = self.slots[i].obj.take();
        self.free.push(i as u32);
        o
    }

    pub fn dc(&self, h: usize) -> Option<&Dc> {
        match self.get(h)? {
            Obj::Dc(d) => Some(d),
            _ => None,
        }
    }

    pub fn dc_mut(&mut self, h: usize) -> Option<&mut Dc> {
        match self.get_mut(h)? {
            Obj::Dc(d) => Some(d),
            _ => None,
        }
    }

    pub fn bitmap(&self, h: usize) -> Option<&Bitmap> {
        match self.get(h)? {
            Obj::Bitmap(b) => Some(b),
            _ => None,
        }
    }

    pub fn bitmap_mut(&mut self, h: usize) -> Option<&mut Bitmap> {
        match self.get_mut(h)? {
            Obj::Bitmap(b) => Some(b),
            _ => None,
        }
    }

    pub fn region(&self, h: usize) -> Option<&Rgn> {
        match self.get(h)? {
            Obj::Region(r) => Some(r),
            _ => None,
        }
    }

    pub fn region_mut(&mut self, h: usize) -> Option<&mut Rgn> {
        match self.get_mut(h)? {
            Obj::Region(r) => Some(r),
            _ => None,
        }
    }

    /// Makes an object a stock object (never deleted).
    fn stock_of(&mut self, obj: Obj) -> u32 {
        let h = self.add(obj);
        let i = (h & 0xFFFF) as usize;
        self.slots[i].stock = true;
        h | STOCK_FLAG
    }
}

// A stock handle carries 0x80 in its type byte; lookups mask it off (the
// `& 0x7F` in slot_index).

/// The one lock and the state behind it.
struct Global {
    cs: UnsafeCell<sys::CriticalSection>,
    gdi: UnsafeCell<Option<Gdi>>,
}

// SAFETY: the state is only reached with the critical section held.
unsafe impl Sync for Global {}

static GLOBAL: Global = Global { cs: UnsafeCell::new(sys::CriticalSection([0; 5])), gdi: UnsafeCell::new(None) };

/// Runs `f` with the state, under the lock.
pub fn with<R>(f: impl FnOnce(&mut Gdi) -> R) -> R {
    // SAFETY: the critical section was initialised at process attach; the
    // state is only touched while it is held, and `f` never calls back
    // into `with` (gdi32 calls no other DLL that calls gdi32).
    unsafe {
        sys::RtlEnterCriticalSection(GLOBAL.cs.get());
        let g = (*GLOBAL.gdi.get()).as_mut().expect("gdi32 not initialised");
        let r = f(g);
        sys::RtlLeaveCriticalSection(GLOBAL.cs.get());
        r
    }
}

fn solid(color: u32) -> Obj {
    Obj::Brush(Brush { style: BS_SOLID, color, hatch: 0, pattern: None })
}

fn pen(style: u32, width: i32, color: u32) -> Obj {
    Obj::Pen(Pen { style, width, color, ext: false })
}

fn font(height: i32, pitch: u8, face: &str) -> Obj {
    let mut log = [0u8; 92];
    log[0..4].copy_from_slice(&height.to_le_bytes());
    log[16..20].copy_from_slice(&400i32.to_le_bytes());
    log[27] = pitch;
    for (i, c) in face.encode_utf16().enumerate() {
        log[28 + 2 * i..30 + 2 * i].copy_from_slice(&c.to_le_bytes());
    }
    Obj::Font(Font { log })
}

/// Sets the state up (process attach).
pub fn init() {
    // SAFETY: process attach runs once, before any other thread can call
    // gdi32.
    unsafe {
        sys::RtlInitializeCriticalSection(GLOBAL.cs.get());
        let mut g =
            Gdi { slots: Vec::new(), free: Vec::new(), stock: [0; 20], default_bitmap: 0, screen: sys::screen_size(), dirty_dcs: Vec::new(), fonts: None };
        // Slot 0 is never used, so no handle is 0.
        g.slots.push(Slot { uniq: 0, stock: true, selected: 0, doomed: false, obj: None });
        let mut st = [0u32; 20];
        st[0] = g.stock_of(solid(0xFF_FFFF));
        st[1] = g.stock_of(solid(0xC0_C0C0));
        st[2] = g.stock_of(solid(0x80_8080));
        st[3] = g.stock_of(solid(0x40_4040));
        st[4] = g.stock_of(solid(0));
        st[5] = g.stock_of(Obj::Brush(Brush { style: BS_NULL, color: 0, hatch: 0, pattern: None }));
        st[6] = g.stock_of(pen(PS_SOLID, 0, 0xFF_FFFF));
        st[7] = g.stock_of(pen(PS_SOLID, 0, 0));
        st[8] = g.stock_of(pen(PS_NULL, 1, 0));
        st[10] = g.stock_of(font(12, 0x31, "Terminal"));
        st[11] = g.stock_of(font(12, 0x31, "Courier"));
        st[12] = g.stock_of(font(12, 0x22, "MS Sans Serif"));
        st[13] = g.stock_of(font(16, 0x22, "System"));
        st[14] = g.stock_of(font(16, 0x22, "System"));
        st[15] = g.stock_of(Obj::Palette(Palette { entries: DEFAULT_PALETTE.to_vec() }));
        st[16] = g.stock_of(font(16, 0x31, "Fixedsys"));
        st[17] = g.stock_of(font(-11, 0, "MS Shell Dlg"));
        st[18] = g.stock_of(solid(0xFF_FFFF)); // DC_BRUSH
        st[19] = g.stock_of(pen(PS_SOLID, 0, 0)); // DC_PEN
        g.stock = st;
        let bm = crate::blit::new_ddb(1, 1, 1).expect("default bitmap");
        g.default_bitmap = g.stock_of(Obj::Bitmap(bm));
        *GLOBAL.gdi.get() = Some(g);
    }
}

/// The parts of the state that never change after init, readable without
/// the lock.
pub fn stock(i: usize) -> u32 {
    // SAFETY: `stock` is written once at process attach.
    unsafe { (*GLOBAL.gdi.get()).as_ref().map_or(0, |g| g.stock.get(i).copied().unwrap_or(0)) }
}
