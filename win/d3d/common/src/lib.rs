//! `opos-d3d-common`: what the runtimes of Direct3D 9 to 12 share. ARCHITECTURE.md, "What
//! the runtimes share". Phase 9 piece 12; until then all of it refuses.
//!
//! * `device.rs`: [`Gpu`], the process's one opening of an adapter;
//! * `shaders.rs`: [`Shaders`], from a program's bytes to code; [`link`];
//! * `pipelines.rs`: [`Pipelines`], by everything that chooses one;
//! * `workers.rs`: [`Workers`], threads that translate and compile;
//! * `ring.rs`: [`Ring`], memory written once and read soon after;
//! * `tracker.rs`: [`Tracker`], the barriers of contexts that have none.

#![no_std]

extern crate alloc;

mod device;
mod pipelines;
mod ring;
mod shaders;
mod tracker;
mod workers;

pub use device::{Gpu, gpu};
pub use pipelines::Pipelines;
pub use ring::{Ring, Slice};
pub use shaders::{Class, Key, Pending, Program, Ready, Shaders, Source, link};
pub use tracker::Tracker;
pub use workers::Workers;
