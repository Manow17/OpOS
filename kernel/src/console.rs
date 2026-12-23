//! Text console on the screen's canvas (at first: the framebuffer).
//!
//! This is the boot/diagnostic console only. While a compositor owns the
//! display (`gui::display`), the console is *suspended*: it draws nothing
//! (the log still reaches the serial port), and when the display is given
//! back it clears the screen and starts again at the top.
//!
//! The display moves it from screen to screen, and to another size
//! ([`attach`]). It records the rows it touched; where drawing alone shows
//! nothing, the display thread takes them ([`take_dirty`]) and flushes them.

use crate::font;
use crate::gui::screen::Canvas;
use crate::sync::SpinLock;
use core::fmt;
use opos_bootinfo::Framebuffer;

pub const BG: u32 = 0x0D1117;
pub const FG: u32 = 0xC9D1D9;
pub const DIM: u32 = 0x6E7681;
pub const ACCENT: u32 = 0x58A6FF;
pub const GREEN: u32 = 0x3FB950;
pub const YELLOW: u32 = 0xD29922;
pub const RED: u32 = 0xF85149;

/// Character cell: 5x8 glyph plus one pixel of spacing right and below.
pub const CELL_W: usize = font::WIDTH + 1;
pub const CELL_H: usize = font::HEIGHT + 1;
const MARGIN: usize = 8;

/// A 32-bit-per-pixel drawing target (the framebuffer or a test buffer).
pub struct Surface {
    base: *mut u32,
    pub width: usize,
    pub height: usize,
    /// Pixels per row.
    pub stride: usize,
    shifts: [u32; 3],
    bits: [u32; 3],
    /// Rows drawn since the last [`take_dirty`]: `[top, bottom)`, empty
    /// when top >= bottom.
    dirty: (usize, usize),
}

// SAFETY: a surface is only used while its owner's lock is held.
unsafe impl Send for Surface {}

impl Surface {
    /// # Safety
    /// `base` must point to `stride * height` writable 32-bit pixels.
    pub unsafe fn new(base: *mut u32, width: usize, height: usize, stride: usize, masks: [u32; 3]) -> Self {
        Self {
            base,
            width,
            height,
            stride,
            shifts: masks.map(|m| if m == 0 { 0 } else { m.trailing_zeros() }),
            bits: masks.map(|m| m.count_ones().min(8)),
            dirty: (usize::MAX, 0),
        }
    }

    /// Records that rows `[top, bottom)` changed.
    #[inline]
    fn mark(&mut self, top: usize, bottom: usize) {
        let bottom = bottom.min(self.height);
        if top < bottom {
            self.dirty = (self.dirty.0.min(top), self.dirty.1.max(bottom));
        }
    }

    fn set_base(&mut self, base: *mut u32) {
        self.base = base;
    }

    /// Converts 0xRRGGBB to this surface's pixel layout.
    #[inline]
    pub fn pack(&self, rgb: u32) -> u32 {
        let ch = [(rgb >> 16) & 0xFF, (rgb >> 8) & 0xFF, rgb & 0xFF];
        let mut px = 0;
        for i in 0..3 {
            if self.bits[i] > 0 {
                px |= (ch[i] >> (8 - self.bits[i])) << self.shifts[i];
            }
        }
        px
    }

    /// Converts a pixel back to 0xRRGGBB (low bits lost for narrow channels).
    pub fn unpack(&self, px: u32) -> u32 {
        let mut rgb = 0;
        for i in 0..3 {
            if self.bits[i] > 0 {
                let v = (px >> self.shifts[i]) & ((1 << self.bits[i]) - 1);
                rgb |= (v << (8 - self.bits[i])) << (16 - 8 * i as u32);
            }
        }
        rgb
    }

    #[inline]
    fn write_px(&mut self, x: usize, y: usize, px: u32) {
        if x < self.width && y < self.height {
            // SAFETY: bounds checked above; see `new`.
            unsafe { self.base.add(y * self.stride + x).write(px) };
        }
    }

    pub fn pixel(&self, x: usize, y: usize) -> Option<u32> {
        if x < self.width && y < self.height {
            // SAFETY: bounds checked above.
            Some(self.unpack(unsafe { self.base.add(y * self.stride + x).read() }))
        } else {
            None
        }
    }

    pub fn put(&mut self, x: usize, y: usize, rgb: u32) {
        let px = self.pack(rgb);
        self.write_px(x, y, px);
        self.mark(y, y + 1);
    }

    pub fn fill_rect(&mut self, x: usize, y: usize, w: usize, h: usize, rgb: u32) {
        let px = self.pack(rgb);
        let x_end = (x + w).min(self.width);
        let y_end = (y + h).min(self.height);
        self.mark(y, y_end);
        for row in y..y_end {
            // SAFETY: row < height and the column range is clamped to width.
            unsafe { core::slice::from_raw_parts_mut(self.base.add(row * self.stride + x), x_end.saturating_sub(x)) }.fill(px);
        }
    }

    fn clear(&mut self) {
        self.fill_rect(0, 0, self.width, self.height, BG);
    }

    /// Copies the picture of `from`, which has the same size.
    fn copy(&mut self, from: &Surface) {
        let same = (from.shifts, from.bits) == (self.shifts, self.bits);
        for y in 0..self.height {
            if same {
                // SAFETY: a row of each; two canvases never overlap.
                unsafe { core::ptr::copy_nonoverlapping(from.base.add(y * from.stride), self.base.add(y * self.stride), self.width) };
                continue;
            }
            for x in 0..self.width {
                if let Some(rgb) = from.pixel(x, y) {
                    let px = self.pack(rgb);
                    self.write_px(x, y, px);
                }
            }
        }
    }

    /// Draws one character cell (glyph plus spacing) with its top-left at (x, y).
    pub fn draw_glyph(&mut self, x: usize, y: usize, c: char, scale: usize, fg: u32, bg: u32) {
        let g = font::glyph(c);
        let (fgp, bgp) = (self.pack(fg), self.pack(bg));
        self.mark(y, y + CELL_H * scale);
        for gy in 0..CELL_H {
            for gx in 0..CELL_W {
                let on = gy < font::HEIGHT && gx < font::WIDTH && (g[gy] >> (font::WIDTH - 1 - gx)) & 1 != 0;
                let px = if on { fgp } else { bgp };
                for sy in 0..scale {
                    for sx in 0..scale {
                        self.write_px(x + gx * scale + sx, y + gy * scale + sy, px);
                    }
                }
            }
        }
    }

    /// Moves rows `[top + by, top + height)` up to `top` and clears the gap.
    fn scroll_up(&mut self, top: usize, height: usize, by: usize, bg: u32) {
        if by >= height {
            self.fill_rect(0, top, self.width, height, bg);
            return;
        }
        self.mark(top, top + height);
        // SAFETY: both ranges lie within the surface.
        unsafe {
            core::ptr::copy(
                self.base.add((top + by) * self.stride),
                self.base.add(top * self.stride),
                (height - by) * self.stride,
            );
        }
        self.fill_rect(0, top + height - by, self.width, by, bg);
    }
}

pub struct Console {
    surface: Surface,
    scale: usize,
    cols: usize,
    rows: usize,
    col: usize,
    row: usize,
    fg: u32,
    suspended: bool,
}

impl Console {
    /// Draws nothing yet: the surface is to be [`BG`].
    fn new(surface: Surface) -> Self {
        let scale = if surface.width >= 2400 {
            3
        } else if surface.width >= 1024 {
            2
        } else {
            1
        };
        let cols = (surface.width.saturating_sub(2 * MARGIN) / (CELL_W * scale)).max(1);
        let rows = (surface.height.saturating_sub(2 * MARGIN) / (CELL_H * scale)).max(1);
        Self { surface, scale, cols, rows, col: 0, row: 0, fg: FG, suspended: false }
    }

    /// Clears the screen, cursor home.
    fn clear(&mut self) {
        self.surface.clear();
        (self.col, self.row) = (0, 0);
    }

    fn newline(&mut self) {
        self.col = 0;
        if self.row + 1 < self.rows {
            self.row += 1;
        } else {
            let line_h = CELL_H * self.scale;
            self.surface.scroll_up(MARGIN, self.rows * line_h, line_h, BG);
        }
    }

    fn put_char(&mut self, c: char) {
        match c {
            '\n' => self.newline(),
            '\r' => self.col = 0,
            '\x08' => self.col = self.col.saturating_sub(1),
            '\t' => {
                let next = (self.col / 4 + 1) * 4;
                while self.col < next.min(self.cols) {
                    self.put_char(' ');
                }
            }
            c => {
                if self.col >= self.cols {
                    self.newline();
                }
                let x = MARGIN + self.col * CELL_W * self.scale;
                let y = MARGIN + self.row * CELL_H * self.scale;
                self.surface.draw_glyph(x, y, c, self.scale, self.fg, BG);
                self.col += 1;
            }
        }
    }
}

impl fmt::Write for Console {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if self.suspended {
            return Ok(());
        }
        for c in s.chars() {
            self.put_char(c);
        }
        Ok(())
    }
}

pub static CONSOLE: SpinLock<Option<Console>> = SpinLock::new(None);

/// Starts the console on `fb`, which must be mapped at `virt`.
pub fn init(fb: &Framebuffer, virt: u64) {
    // SAFETY: the loader maps the whole framebuffer at `virt`.
    let mut surface = unsafe {
        Surface::new(
            virt as *mut u32,
            fb.width as usize,
            fb.height as usize,
            fb.stride as usize,
            [fb.red_mask, fb.green_mask, fb.blue_mask],
        )
    };
    surface.clear();
    *CONSOLE.lock() = Some(Console::new(surface));
}

/// Moves the console to `canvas`, or starts it there: what it shows goes
/// along if the size is the same, else it starts a new screen; every row is
/// then dirty. A suspended one draws nothing. Only the display calls this,
/// before it uses the canvas itself.
pub fn attach(canvas: &Canvas, width: usize, height: usize) {
    // SAFETY: a canvas holds `stride * height` pixels.
    let mut surface = unsafe { Surface::new(canvas.base as *mut u32, width, height, canvas.stride as usize, canvas.masks) };
    let same = |c: &Console| (c.surface.width, c.surface.height) == (width, height);
    // Cleared before the lock is taken: it takes a while.
    if !CONSOLE.lock().as_ref().is_some_and(|c| c.suspended || same(c)) {
        surface.clear();
    }
    let mut guard = CONSOLE.lock();
    match guard.as_mut() {
        Some(c) if same(c) => {
            if !c.suspended {
                surface.copy(&c.surface);
            }
            c.surface = surface;
        }
        Some(c) => *c = Console { fg: c.fg, suspended: c.suspended, ..Console::new(surface) },
        None => *guard = Some(Console::new(surface)),
    }
    if let Some(c) = guard.as_mut() {
        c.surface.mark(0, height);
    }
}

/// The rows drawn since the last call, `[top, bottom)` in pixels.
pub fn take_dirty() -> Option<(usize, usize)> {
    let mut g = CONSOLE.lock();
    let s = &mut g.as_mut()?.surface;
    let d = core::mem::replace(&mut s.dirty, (usize::MAX, 0));
    (d.0 < d.1).then_some(d)
}

/// Rows from [`take_dirty`] that could not be shown: they are taken again.
pub fn mark_dirty(top: usize, bottom: usize) {
    if let Some(c) = CONSOLE.lock().as_mut() {
        c.surface.mark(top, bottom);
    }
}

/// Runs `switch` (an address-space change) with the console locked, then
/// points the console at the framebuffer's new virtual address.
pub fn switch_framebuffer(new_virt: Option<u64>, switch: impl FnOnce()) {
    let mut guard = CONSOLE.lock();
    switch();
    match new_virt {
        Some(v) => {
            if let Some(c) = guard.as_mut() {
                c.surface.set_base(v as *mut u32);
            }
        }
        None => *guard = None,
    }
}

/// Stops drawing on the framebuffer (a compositor owns it now).
pub fn suspend() {
    if let Some(c) = CONSOLE.lock().as_mut() {
        c.suspended = true;
    }
}

/// Draws again after [`suspend`]: clears the screen, cursor home.
pub fn resume() {
    if let Some(c) = CONSOLE.lock().as_mut() {
        c.suspended = false;
        c.clear();
    }
}

/// True while a compositor owns the screen.
pub fn is_suspended() -> bool {
    CONSOLE.lock().as_ref().is_some_and(|c| c.suspended)
}

/// Clears the screen and moves the cursor home.
pub fn clear() {
    if let Some(c) = CONSOLE.lock().as_mut() {
        if c.suspended {
            return;
        }
        c.clear();
    }
    crate::gui::display::console_written();
}

/// Sets the text colour. Gives up after a short wait if the console stays
/// busy: colour is cosmetic, and this may run nested inside an interrupted
/// print whose outer frame holds the lock.
pub fn set_color(rgb: u32) {
    for _ in 0..10_000 {
        if let Some(mut g) = CONSOLE.try_lock() {
            if let Some(c) = g.as_mut() {
                c.fg = rgb;
            }
            return;
        }
        core::hint::spin_loop();
    }
}

/// (columns, rows, scale) of the text grid, if a console exists.
pub fn geometry() -> Option<(usize, usize, usize)> {
    CONSOLE.lock().as_ref().map(|c| (c.cols, c.rows, c.scale))
}

/// Runs `f` with the console's surface (used by tests).
pub fn with_surface<R>(f: impl FnOnce(&mut Surface) -> R) -> Option<R> {
    CONSOLE.lock().as_mut().map(|c| f(&mut c.surface))
}

/// # Safety
/// Panic path only. A panic message is drawn even over a compositor's
/// picture.
pub unsafe fn force_unlock() {
    unsafe { CONSOLE.force_unlock() };
    if let Some(c) = CONSOLE.lock().as_mut() {
        c.suspended = false;
    }
}
