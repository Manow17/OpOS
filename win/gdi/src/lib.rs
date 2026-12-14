//! GDI's algorithms, as measured on Windows 11 with probe programs, shared
//! by gdi32.dll (drawing in the program's own process) and the kernel
//! (windows' update regions):
//!
//! * [`region`]: regions as bands of spans, the form Windows keeps them in
//!   (GetRegionData lists the same rectangles in the same order);
//! * [`raster`]: which pixels lines, polygons and rectangles cover;
//! * [`curve`]: Bézier curves made into lines, ellipses and rounded
//!   rectangles as Windows builds them;
//! * [`pixel`]: pixel formats of bitmaps and DIBs, colour conversion;
//! * [`rop`]: the binary and ternary raster operations;
//! * `rows`: SSE2 row copies and fills for gdi32's fast blits (not in
//!   the kernel, which has no SSE).
//!
//! Everything is integer arithmetic (the kernel has no floating point).

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod curve;
pub mod pixel;
pub mod raster;
pub mod region;
pub mod rop;
#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
pub mod rows;

pub use region::{Rect, Rgn};
