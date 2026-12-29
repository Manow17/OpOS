//! `opos-d3d-common`: what the runtimes of Direct3D 9 to 12 share. ARCHITECTURE.md, "What
//! the runtimes share".
//!
//! * `device.rs`: [`Gpu`], the process's one opening of an adapter;
//! * `formats.rs`: DXGI's numbers, what they stand for ([`shape`], [`stored`], [`casts`]) and
//!   what an adapter can do with them ([`Formats`]);
//! * `shaders.rs`: [`Shaders`], from a program's bytes to code; `nine.rs` the states that
//!   Direct3D 9 has in them;
//! * `link.rs`: [`link`], one stage's outputs to the next one's inputs;
//! * `pipelines.rs`: [`Pipelines`], by everything that chooses one;
//! * `private.rs`: [`Private`], what programs keep with an object (its counts are
//!   `opos_d3d_abi`'s: `Counts`, `Object`, `Held`);
//! * `workers.rs`: [`Workers`], threads that translate and compile;
//! * `ring.rs`: [`Ring`], memory written once and read soon after;
//! * `blit.rs`: [`Blit`], mips, stretched copies, resolves and clears, and depth with
//!   stencil in one texel ([`join`], [`split`]);
//! * `tracker.rs`: [`Tracker`], the barriers of contexts that have none;
//! * `sync.rs`: [`Lock`], [`Condition`] and [`Thread`], from kernel32 alone;
//! * `table.rs`: a map that forgets.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

mod blit;
mod device;
mod formats;
mod link;
mod nine;
mod pipelines;
mod private;
mod ring;
mod shaders;
mod sync;
mod table;
#[cfg(test)]
mod tests;
mod tracker;
mod workers;

pub use blit::{Blit, Drawn, Seen, Table, join, split};
pub use device::{Gpu, gpu};
pub use formats::{Formats, Shape, casts, format, sees, shape, stored};
pub use link::{Joined, link, link_out};
pub use pipelines::Pipelines;
pub use private::Private;
pub use ring::{Ring, Slice};
pub use shaders::{Class, Key, Pending, Program, Ready, Shaders, Source};
pub use sync::{Condition, Lock, Locked, Thread};
pub use tracker::Tracker;
pub use workers::Workers;
