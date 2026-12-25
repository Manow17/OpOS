//! `opos-d3d-d3d12`: Direct3D 12. ARCHITECTURE.md, "Direct3D 12". Phase 9 pieces 18
//! and 19.
//!
//! * `functions.rs`: what d3d12.dll exports; it refuses until piece 18;
//! * `list/`: command lists (piece 19).

#![no_std]
#![allow(non_snake_case)] // the functions have Microsoft's names

extern crate alloc;

mod functions;
mod list;

pub use functions::*;
