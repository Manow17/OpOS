//! The display as the compositor sees it: owned, with a back buffer the
//! CPU renderer (`cpu.rs`) composes frames into, presented rectangle by
//! rectangle. `render.rs` draws on it through either renderer.
//!
//! A display with a hardware cursor plane ([`abi::CURSOR_PLANE`]) shows
//! the pointer there instead of in a layer: the kernel moves it as the
//! cursor moves (`pointer.rs` gives it the image).

use crate::direct::Direct;
use crate::render::{Renderer, When};
use crate::sys;
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::fmt;
use core::sync::atomic::{AtomicUsize, Ordering};
use opos_gfx::{Image, Rect, Region, Target};
use opos_winabi::gui::{self as abi, CursorInfo, DisplayInfo, FrameInfo, PlaneInfo, PresentMemory};

/// The owner's handle while the display has a cursor plane (0: none).
static PLANE: AtomicUsize = AtomicUsize::new(0);

/// Shows `image` on the cursor plane with its hot spot at (hot_x, hot_y);
/// false if there is no plane (the pointer is then a layer).
pub fn plane_show(image: &Image, hot_x: i32, hot_y: i32) -> bool {
    let h = PLANE.load(Ordering::Acquire);
    if h == 0 || image.width as usize * image.height as usize > image.pixels.len() {
        return false;
    }
    // SAFETY: the image holds width x height pixels, rows width apart.
    let s = unsafe { sys::OpSetCursorPlane(h, image.pixels.as_ptr(), image.width, image.height, hot_x as u32, hot_y as u32) };
    s >= 0
}

/// Hides the cursor plane.
pub fn plane_hide() {
    let h = PLANE.load(Ordering::Acquire);
    if h != 0 {
        // SAFETY: no image.
        unsafe { sys::OpSetCursorPlane(h, core::ptr::null(), 0, 0, 0, 0) };
    }
}

/// What a screenshot line says about the cursor plane: ` plane=x,y,hot x,
/// hot y,image hash` while it shows (the test harness draws the image
/// there, as the screenshot does not have it), nothing otherwise.
pub fn plane_note() -> impl fmt::Display {
    struct Note(Option<PlaneInfo>);
    impl fmt::Display for Note {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self.0 {
                Some(p) if p.flags & abi::PLANE_SHOWN != 0 => write!(f, " plane={},{},{},{},{:016x}", p.x, p.y, p.hot_x, p.hot_y, p.image_hash),
                _ => Ok(()),
            }
        }
    }
    let h = PLANE.load(Ordering::Acquire);
    let mut p = PlaneInfo::default();
    let mut n = 0u32;
    // SAFETY: a valid out buffer of its size.
    let ok = h != 0 && unsafe { sys::OpQueryDisplay(h, abi::PLANE, (&raw mut p).cast(), size_of::<PlaneInfo>() as u32, &mut n) } >= 0;
    Note(ok.then_some(p))
}

pub struct Display {
    pub handle: usize,
    pub info: DisplayInfo,
    /// The composed frame: `width x height`, rows `width` pixels apart.
    pub back: Vec<u32>,
    /// For RGBX displays: the presented rectangles with red and blue
    /// swapped.
    staging: Option<Vec<u32>>,
    /// The last frame seen by [`wait_frame`](Self::wait_frame).
    pub frame: u64,
    /// When that frame began (performance counter).
    pub frame_start: u64,
    /// What draws on it, chosen at the first frame (`render.rs`).
    pub renderer: RefCell<Option<Box<dyn Renderer>>>,
    /// What goes to the screen without it (`direct.rs`).
    pub direct: Direct,
}

/// Opens the display, as its owner with `acquire`. The info, or the
/// NTSTATUS of the failure.
pub fn open(acquire: bool) -> Result<(usize, DisplayInfo), i32> {
    let mut h = 0usize;
    let mut info = DisplayInfo::default();
    // SAFETY: valid out pointers of the right sizes.
    let s = unsafe {
        sys::OpOpenDisplay(&mut h, if acquire { abi::ACQUIRE } else { 0 }, (&raw mut info).cast(), size_of::<DisplayInfo>() as u32)
    };
    if s < 0 { Err(s) } else { Ok((h, info)) }
}

/// An all-black back buffer for a display, and a staging one if it needs it;
/// None if its pixels are neither BGRX nor RGBX.
fn buffers(info: &DisplayInfo) -> Option<(Vec<u32>, Option<Vec<u32>>)> {
    let bgrx = info.format == abi::FORMAT_BGRX
        || (info.format == abi::FORMAT_MASKS && info.red_mask == 0xFF_0000 && info.green_mask == 0xFF00 && info.blue_mask == 0xFF);
    if !bgrx && info.format != abi::FORMAT_RGBX {
        return None;
    }
    let n = info.width as usize * info.height as usize;
    Some((vec![0u32; n], (!bgrx).then(|| vec![0u32; n])))
}

impl Display {
    /// Becomes the display's owner, with a back buffer of its size.
    pub fn acquire() -> Result<Display, i32> {
        let (handle, info) = open(true)?;
        let Some((back, staging)) = buffers(&info) else {
            sys::close(handle);
            return Err(0xC000_00BBu32 as i32); // STATUS_NOT_SUPPORTED
        };
        if info.flags & abi::CURSOR_PLANE != 0 {
            PLANE.store(handle, Ordering::Release);
        }
        Ok(Display { handle, info, back, staging, frame: info.frame, frame_start: 0, renderer: RefCell::new(None), direct: Direct::default() })
    }

    /// After the scene changed: asks for the display's data again if its mode
    /// is another. True if so: the back buffer is new then, and everything is
    /// to be drawn.
    #[allow(dead_code)] // Phase 8's piece 23
    pub fn refresh(&mut self) -> bool {
        let mut info = DisplayInfo::default();
        let mut n = 0u32;
        // SAFETY: a valid out buffer of its size.
        let s = unsafe { sys::OpQueryDisplay(self.handle, abi::INFO, (&raw mut info).cast(), size_of::<DisplayInfo>() as u32, &mut n) };
        if s < 0 || info.mode_serial == self.info.mode_serial {
            return false;
        }
        let Some((back, staging)) = buffers(&info) else { return false };
        (self.info, self.back, self.staging) = (info, back, staging);
        self.direct.forget();
        true
    }

    pub fn width(&self) -> u32 {
        self.info.width
    }

    pub fn height(&self) -> u32 {
        self.info.height
    }

    pub fn target(&mut self) -> Target<'_> {
        let (w, h) = (self.info.width, self.info.height);
        Target::new(w, h, w as usize, &mut self.back)
    }

    /// Waits for the next frame after the last one seen.
    pub fn wait_frame(&mut self) -> FrameInfo {
        let mut f = FrameInfo::default();
        // SAFETY: a valid out pointer; no timeout.
        let s = unsafe { sys::OpWaitForFrame(self.handle, self.frame, (&raw mut f).cast(), core::ptr::null()) };
        if s == 0 {
            self.frame = f.frame;
            self.frame_start = f.start;
        }
        f
    }

    /// When the frame after the last one seen begins (0 before the first
    /// wait).
    pub fn next_frame_start(&self) -> u64 {
        if self.frame_start == 0 { 0 } else { self.frame_start + self.info.frame_period }
    }

    /// The frame under way now (for presents between frame waits).
    pub fn current_frame(&self) -> u64 {
        if self.frame_start == 0 {
            return self.frame;
        }
        self.frame + sys::now().saturating_sub(self.frame_start) / self.info.frame_period.max(1)
    }

    /// The frame a picture drawn `when` is made for.
    pub fn frame_of(&self, when: &When) -> u64 {
        match when {
            When::Tick => self.frame,
            When::Now => self.current_frame(),
        }
    }

    /// The cursor once its serial passes `after`, waiting up to `timeout`
    /// (an NT interval: negative is relative, in 100 ns units; None waits
    /// for ever). Returns the NTSTATUS (STATUS_TIMEOUT: the cursor as it
    /// is) and the cursor.
    pub fn read_cursor(&self, after: u64, timeout: Option<i64>) -> (i32, CursorInfo) {
        let mut c = CursorInfo::default();
        let t = timeout.unwrap_or(0);
        // SAFETY: a valid cursor structure and timeout pointer.
        let s = unsafe { sys::OpReadCursor(self.handle, after, (&raw mut c).cast(), if timeout.is_some() { &t } else { core::ptr::null() }) };
        (s, c)
    }

    /// Presents rectangles `(left, top, right, bottom)` of the back buffer,
    /// made for the last frame waited for.
    pub fn present_rects(&mut self, rects: &[[i32; 4]]) -> i32 {
        self.present_rects_for(rects, self.frame)
    }

    /// Presents rectangles made for `frame`.
    pub fn present_rects_for(&mut self, rects: &[[i32; 4]], frame: u64) -> i32 {
        let w = self.info.width as usize;
        let mut status = 0;
        for chunk in rects.chunks(abi::MAX_PRESENT_RECTS) {
            let source = match &mut self.staging {
                None => self.back.as_ptr(),
                Some(st) => {
                    for r in chunk {
                        let c = Rect::from_edges(r[0], r[1], r[2], r[3]).intersect(&Rect::new(0, 0, w as i32, self.info.height as i32));
                        for y in c.y0..c.y1 {
                            let at = y as usize * w;
                            for x in c.x0 as usize..c.x1 as usize {
                                let p = self.back[at + x];
                                st[at + x] = (p & 0xFF00_FF00) | ((p >> 16) & 0xFF) | ((p & 0xFF) << 16);
                            }
                        }
                    }
                    st.as_ptr()
                }
            };
            // SAFETY: the buffer covers the screen; the list holds `len`
            // rectangles of four i32s.
            status = unsafe { sys::OpPresentDisplay(self.handle, source.cast(), 4 * w, chunk.as_ptr().cast(), chunk.len() as u32, frame) };
            if status < 0 {
                break;
            }
        }
        status
    }

    /// Presents the rectangles of `region`.
    pub fn present(&mut self, region: &Region) -> i32 {
        let rects: Vec<[i32; 4]> = region.rects().iter().map(|r| [r.x0, r.y0, r.x1, r.y1]).collect();
        self.present_rects(&rects)
    }

    /// Presents the rectangles of `region` at once, between frame ticks
    /// (input: the pointer moves when the mouse does).
    pub fn present_now(&mut self, region: &Region) -> i32 {
        let rects: Vec<[i32; 4]> = region.rects().iter().map(|r| [r.x0, r.y0, r.x1, r.y1]).collect();
        let frame = self.current_frame();
        self.present_rects_for(&rects, frame)
    }

    /// Shows a picture that lies in GPU memory, once it is drawn, without
    /// copying it here (OpPresentMemory). Returns the NTSTATUS.
    pub fn present_memory(&mut self, p: &PresentMemory) -> i32 {
        // SAFETY: a valid structure; the kernel checks what it names.
        unsafe { sys::OpPresentMemory(self.handle, p) }
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        let _ = PLANE.compare_exchange(self.handle, 0, Ordering::AcqRel, Ordering::Acquire);
        sys::close(self.handle);
    }
}
