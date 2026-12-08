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
//! * [`scene`]: layers with z-order, opacity, corner radius and damage
//!   tracking, and the composition of a frame.
//!
//! Everything is integer arithmetic, so a frame comes out the same on every
//! machine and in every build: screenshots can be compared exactly.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod corner;
pub mod cursor;
pub mod image;
pub mod pixel;
pub mod rect;
pub mod region;
pub mod scene;

pub use image::{Image, Target};
pub use rect::Rect;
pub use region::Region;
pub use scene::{Content, Layer, Scene};
