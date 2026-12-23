//! A screen (Phase 8, interface S): what `display.rs` presents on. The
//! firmware's framebuffer, virtio-gpu and Xe's planes are behind it.

#![allow(dead_code)] // pieces 14 and 21 implement and use it

use crate::ntstatus::NtStatus;
use alloc::vec::Vec;

pub const FLIP: u32 = 1;
pub const VBLANK: u32 = 2; // calls display::vblank(time) while asked to
pub const CURSOR: u32 = 4;
pub const MODES: u32 = 8;

#[derive(Clone, Copy)]
pub struct ScreenMode { pub width: u32, pub height: u32, pub refresh_mhz: u32 }
/// Memory the processor draws into.
#[derive(Clone, Copy)]
pub struct Canvas { pub base: u64, pub stride: u32, pub format: u32, pub masks: [u32; 3] }
/// Memory to show without a copy. Whoever flips keeps the frames alive.
pub struct Picture<'a> { pub frames: &'a [u64], pub offset: u64, pub stride: u32, pub format: u32 }

pub trait Screen: Send + Sync {
    fn caps(&self) -> u32;
    fn mode(&self) -> ScreenMode;
    fn modes(&self) -> Vec<ScreenMode>; // the preferred one first
    fn canvas(&self) -> Canvas;
    /// Shows what was drawn on the canvas; returns once it is on the screen.
    fn flush(&self, rects: &[[i32; 4]]) -> Result<(), NtStatus>;
    /// Shows `picture` from the next vertical blank.
    fn flip(&self, picture: &Picture) -> Result<(), NtStatus>;
    /// Whether the last flip has happened.
    fn flipped(&self) -> bool;
    /// Back to the canvas (the console, a panic). May be called with interrupts off.
    fn unflip(&self);
    fn set_mode(&self, mode: ScreenMode) -> Result<(), NtStatus>;
    fn vblank(&self, on: bool);
    /// 64x64, premultiplied; None hides it.
    fn cursor(&self, image: Option<&[u32; 4096]>, hot: [u32; 2]) -> Result<(), NtStatus>;
    fn move_cursor(&self, x: i32, y: i32);
}
