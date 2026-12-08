//! The display as the compositor sees it: owned, with a back buffer the
//! frame is composed into, presented rectangle by rectangle.

use crate::sys;
use alloc::vec;
use alloc::vec::Vec;
use opos_gfx::{Rect, Region, Target};
use opos_winabi::gui::{self as abi, DisplayInfo, FrameInfo};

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

impl Display {
    /// Becomes the display's owner, with a back buffer of its size.
    pub fn acquire() -> Result<Display, i32> {
        let (handle, info) = open(true)?;
        let bgrx = info.format == abi::FORMAT_BGRX
            || (info.format == abi::FORMAT_MASKS && info.red_mask == 0xFF_0000 && info.green_mask == 0xFF00 && info.blue_mask == 0xFF);
        if !bgrx && info.format != abi::FORMAT_RGBX {
            sys::close(handle);
            return Err(0xC000_00BBu32 as i32); // STATUS_NOT_SUPPORTED
        }
        let n = info.width as usize * info.height as usize;
        let staging = (!bgrx).then(|| vec![0u32; n]);
        Ok(Display { handle, info, back: vec![0u32; n], staging, frame: info.frame })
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
        }
        f
    }

    /// Presents rectangles `(left, top, right, bottom)` of the back buffer.
    pub fn present_rects(&mut self, rects: &[[i32; 4]]) -> i32 {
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
            status = unsafe { sys::OpPresentDisplay(self.handle, source.cast(), 4 * w, chunk.as_ptr().cast(), chunk.len() as u32, self.frame) };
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
}

impl Drop for Display {
    fn drop(&mut self) {
        sys::close(self.handle);
    }
}
