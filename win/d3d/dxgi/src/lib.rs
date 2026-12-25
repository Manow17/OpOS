//! `opos-d3d-dxgi`: DXGI. ARCHITECTURE.md, "DXGI". Phase 9 piece 13.
//!
//! * `draws.rs`: what a swap chain asks of the device it was made with, and
//!   what it gives Direct3D 9;
//! * `functions.rs`: what dxgi.dll exports. It refuses until piece 13.

#![no_std]
#![allow(non_snake_case)] // the functions have Microsoft's names

extern crate alloc;

mod draws;
mod functions;

pub use draws::{BackBuffer, ChainDesc, Draws, Model, Presents, chain};
pub use functions::*;
