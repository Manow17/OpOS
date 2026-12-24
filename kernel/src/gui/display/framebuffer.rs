//! The firmware's linear framebuffer as a screen: one size, drawn into where
//! it lies (mapped write-combining), so that nothing needs a flush.

use crate::gui::screen::{Canvas, Picture, Screen, ScreenMode};
use crate::mm::vmm;
use crate::ntstatus::*;
use alloc::vec;
use alloc::vec::Vec;
use opos_bootinfo::PixelFormat;
use opos_winabi::gui as abi;

/// What it is taken to refresh at: the firmware does not say.
const REFRESH_MHZ: u32 = 60_000;

pub struct Framebuffer {
    canvas: Canvas,
    mode: ScreenMode,
}

impl Framebuffer {
    /// The framebuffer the loader found, if there is one.
    pub fn new() -> Option<Framebuffer> {
        let fb = crate::boot::data().framebuffer?;
        let format = match fb.format {
            PixelFormat::BGRX => abi::FORMAT_BGRX,
            PixelFormat::RGBX => abi::FORMAT_RGBX,
            _ => abi::FORMAT_MASKS,
        };
        Some(Framebuffer {
            canvas: Canvas { base: vmm::framebuffer_virt()?, stride: fb.stride, format, masks: [fb.red_mask, fb.green_mask, fb.blue_mask] },
            mode: ScreenMode { width: fb.width, height: fb.height, refresh_mhz: REFRESH_MHZ },
        })
    }
}

impl Screen for Framebuffer {
    fn caps(&self) -> u32 {
        0
    }

    fn mode(&self) -> ScreenMode {
        self.mode
    }

    fn modes(&self) -> Vec<ScreenMode> {
        vec![self.mode]
    }

    fn canvas(&self) -> Canvas {
        self.canvas
    }

    fn flush(&self, _: &[[i32; 4]]) -> Result<(), NtStatus> {
        Ok(())
    }

    fn flip(&self, _: &Picture) -> Result<(), NtStatus> {
        Err(NOT_SUPPORTED)
    }

    fn flipped(&self) -> bool {
        true
    }

    fn unflip(&self) {}

    fn set_mode(&self, _: ScreenMode) -> Result<(), NtStatus> {
        Err(NOT_SUPPORTED)
    }

    fn vblank(&self, _: bool) {}

    fn cursor(&self, _: Option<&[u32; 4096]>, _: [u32; 2]) -> Result<(), NtStatus> {
        Err(NOT_SUPPORTED)
    }

    fn move_cursor(&self, _: i32, _: i32) {}
}
