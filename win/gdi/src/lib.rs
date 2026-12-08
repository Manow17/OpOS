//! GDI's algorithms, as measured on Windows 11 with probe programs, shared
//! by gdi32.dll (drawing in the program's own process) and the kernel
//! (windows' update regions):
//!
//! * [`region`]: regions as bands of spans, the form Windows keeps them in
//!   (GetRegionData lists the same rectangles in the same order);
//! * [`raster`]: which pixels lines, polygons and rectangles cover;
//! * [`pixel`]: pixel formats of bitmaps and DIBs, colour conversion;
//! * [`rop`]: the binary and ternary raster operations.
//!
//! Everything is integer arithmetic (the kernel has no floating point).

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod pixel;
pub mod raster;
pub mod region;
pub mod rop;

pub use region::{Rect, Rgn};
