//! What OpOS's File Manager, Image Viewer and Calculator compute apart
//! from the system, so that it can be tested on the host:
//!
//! * [`decimal`]: decimal numbers with 32 significant digits, exact where
//!   the result fits and rounded (halves away from zero) where it does
//!   not; the Calculator's arithmetic;
//! * [`calc`]: the Calculator's standard mode, what each key does to the
//!   display and the expression line above it;
//! * [`listing`]: the File Manager's rows: their order (folders first,
//!   names in natural order), sizes, dates and types;
//! * [`assoc`]: which program opens a file, by its extension;
//! * [`paths`]: joining and splitting paths, names a file can have, the
//!   names of copies and new folders;
//! * [`scale`]: fitting an image into a window and shrinking it by
//!   averaging areas, and drawing it over a background;
//! * [`volume`]: volumes as the desktop shows them (the shell and
//!   Settings use it).
//!
//! `no_std` with `alloc`, like the programs that use it; integer
//! arithmetic only, but for the volumes, which are `f32`.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod assoc;
pub mod calc;
pub mod decimal;
pub mod listing;
pub mod paths;
pub mod scale;
pub mod volume;

#[cfg(test)]
mod tests;
