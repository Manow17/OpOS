//! `opos-xe-user`: Xe-LP as a back end of the graphics layer: it writes the
//! states and batches that the kernel's driver starts. Everything comes from
//! Intel's public manual for Tiger Lake; pages are given as volume:page.
//!
//! * `words.rs`: fields of commands and states; `forms.rs`: where they lie;
//! * `format.rs`: what the hardware does with each format;
//! * `layout.rs`: tiles, mips, layers and samples in memory;
//! * `surface.rs`: what view and sampler heaps hold;
//! * `place.rs`: the address space and the back end's own memory;
//! * `device.rs`: the back end as the layer sees it; `queue.rs`: lists that
//!   are ready, and queues; `sync.rs`: its lock.
//!
//! What a list becomes:
//!
//! * `batch.rs`: commands and their states on the way into memory;
//!   `caches.rs`: what waits for what; `engine.rs`: the render engine from
//!   its start to its end;
//! * `program.rs`: shaders; `graphics.rs`, `compute.rs`: pipelines;
//!   `draw.rs`: what is bound;
//! * `list.rs`: lists for the render engine; `indirect.rs`, `query.rs`: their
//!   harder parts; `numbers.rs`: the engine's own arithmetic;
//! * `kit.rs`: the back end's own shaders; `moves.rs`: copies in pieces;
//!   `blit.rs`: lists for the copy engine.

#![no_std]

extern crate alloc;

mod batch;
mod blit;
mod caches;
mod compute;
mod device;
mod draw;
mod engine;
pub mod format;
pub mod forms;
mod graphics;
mod indirect;
mod kit;
pub mod layout;
mod list;
mod moves;
mod numbers;
mod place;
mod program;
mod query;
mod queue;
pub mod surface;
mod sync;
pub mod words;

pub use device::backend;
