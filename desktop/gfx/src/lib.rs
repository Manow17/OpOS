//! The desktop's pixel algorithms, shared by the compositor (`opcomp.exe`)
//! and the host tests.
//!
//! * [`rect`]: rectangles with half-open edges;
//! * [`region`]: sets of disjoint rectangles (damage, visibility);
//! * [`pixel`]: premultiplied BGRA pixels and "source over", in plain
//!   integers and with SSE2, exact to the bit;
//! * [`corner`]: coverage masks for rounded corners;
//! * [`cursor`]: the pointer's arrow;
//! * [`image`]: pixel buffers and the drawing target;
//! * [`scene`]: layers with z-order, opacity, corner radius, glass,
//!   scaling and damage tracking, and the composition of a frame;
//! * [`blur`]: the backdrop blur behind glass;
//! * [`share`]: cutting work into jobs for a crew;
//! * [`shadow`]: soft shadows of rounded rectangles;
//! * [`anim`]: easing curves and animations counted in frames;
//! * [`paint`]: shapes drawn into images (rounded rectangles, rims,
//!   coverage masks, the caption buttons' glyphs);
//! * [`volume`]: the speaker and the slider volumes are shown with;
//! * [`wallpaper`]: the desktop's wallpapers.
//!
//! Everything is integer arithmetic, so a frame comes out the same on every
//! machine and in every build: screenshots can be compared exactly.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod anim;
pub mod blur;
pub mod corner;
pub mod cursor;
pub mod image;
pub mod paint;
pub mod pixel;
pub mod rect;
pub mod region;
pub mod scene;
pub mod share;
pub mod shadow;
pub mod volume;
pub mod wallpaper;

pub use image::{Image, Target};
pub use rect::Rect;
pub use region::Region;
pub use scene::{Content, Frame, Layer, Scene};
