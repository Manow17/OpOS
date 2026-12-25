//! `opos-d3d-d3d11`: Direct3D 11, and 10 and 10.1 over its objects. ARCHITECTURE.md,
//! "Direct3D 11, and 10". Phase 9 pieces 14, 15 and 20.
//!
//! * `functions.rs`: what d3d11.dll exports; it refuses until piece 14;
//! * `context/`: contexts (piece 15);
//! * `ten/`: Direct3D 10 and 10.1 (piece 20).

#![no_std]
#![allow(non_snake_case)] // the functions have Microsoft's names

extern crate alloc;

mod context;
mod functions;
mod ten;

pub use functions::*;
pub use ten::*;
