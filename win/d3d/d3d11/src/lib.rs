//! `opos-d3d-d3d11`: Direct3D 11, and 10 and 10.1 over its objects. ARCHITECTURE.md,
//! "Direct3D 11, and 10". Phase 9 pieces 14, 15 and 20.
//!
//! * `functions.rs`: what d3d11.dll exports;
//! * `device/`: [`device::Device`]; everything it makes begins with `child.rs`'s fields;
//! * `memory.rs`: where buffers and textures lie, and until when;
//! * `resource/`, `view/`, `state/`, `shader.rs`, `layout.rs`, `query.rs`, `linkage.rs`:
//!   what a device makes;
//! * `binding.rs`: where a shader finds what is bound;
//! * `guard.rs`: the lock of programs with many threads;
//! * `context/`: contexts (piece 15);
//! * `ten/`: Direct3D 10 and 10.1 (piece 20).

#![no_std]
#![allow(non_snake_case)] // the functions have Microsoft's names

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod binding;
pub mod child;
pub mod context;
pub mod device;
mod functions;
pub mod guard;
pub mod layout;
pub mod linkage;
pub mod memory;
pub mod query;
pub mod resource;
pub mod shader;
pub mod state;
mod ten;
#[cfg(test)]
mod tests;
pub mod view;

pub use functions::*;
pub use ten::*;
