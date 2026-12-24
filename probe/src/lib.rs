//! What the probe stick (`opos.probe`) shows and how it is read again: the
//! kernel draws it, `cargo xtask probe` reads it.
//!
//! * [`registers`]: what is read of the graphics chip.
//! * [`text`]: the text, cut into pages and put together again.
//! * [`qr`]: the code a phone photographs, one a page.
//! * [`screen`]: a page as rectangles and characters on any screen.

#![no_std]

extern crate alloc;

pub mod qr;
pub mod registers;
pub mod screen;
pub mod text;
