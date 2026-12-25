//! `opos-d3d-d3d9`: Direct3D 9 and 9Ex. ARCHITECTURE.md, "Direct3D 9". Phase 9
//! pieces 16 and 17.
//!
//! * `functions.rs`: what d3d9.dll exports; it refuses until piece 16;
//! * `draw/`: states into pipelines and shaders, streams, Present (piece 17).

#![no_std]
#![allow(non_snake_case)] // the functions have Microsoft's names

extern crate alloc;

mod draw;
mod functions;

pub use functions::*;
