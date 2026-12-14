//! OpOS's fonts and text, shared by gdi32.dll and the host tests:
//!
//! * [`ttf`]: a TrueType reader, written from the OpenType specification;
//! * [`raster`]: the rasterizer, which computes the exact area of each
//!   pixel an outline covers (non-zero fill, so overlapping contours are
//!   their union);
//! * [`hint`]: grid fitting worked out from the outlines (zones, stems);
//!   no bytecode is run;
//! * [`glyph`]: a face at a size, putting the three together.
//!
//! The fonts themselves, Op Sans and Op Mono, are made by the generator in
//! `desktop/fontgen` and live in `desktop/fonts`.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod glyph;
pub mod hint;
pub mod math;
pub mod raster;
pub mod ttf;

pub use glyph::{Face, Style};
pub use raster::{Bitmap, Lines};
pub use ttf::{Data, Font, Outline, Point};

#[cfg(test)]
mod hostile;
#[cfg(test)]
mod tests;
