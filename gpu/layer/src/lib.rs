//! `opos-gpu`: OpOS's graphics layer. Programs, the compositor's GPU
//! renderer and Phase 9's Direct3D draw through it; a back end (the software
//! GPU, Intel Xe-LP) does the work. ARCHITECTURE.md, "The graphics layer",
//! has the design.
//!
//! * `device.rs`: [`Device`], memory, buffers, textures;
//! * `heap.rs`: heaps of views and samplers;
//! * `list.rs`: [`List`], recording; `check.rs` the rules for each command,
//!   `access.rs` those for barriers;
//! * `queue.rs`, `fence.rs`: running lists, waiting, and how long what they
//!   use lives;
//! * `chain.rs`: a window's pictures;
//! * `pool.rs`: many buffers and textures out of few memories;
//! * `desc.rs`, `pipeline.rs`, `format.rs`: the rules for descriptions;
//! * `system/`: `\Device\Gpu`, and with the feature `host` Windows' sections;
//! * [`null`]: a back end that checks everything and draws nothing;
//! * `suite/` (feature `suite`): the layer's tests, which run on the host and
//!   in OpOS.
//!
//! # What a back end may rely on
//!
//! * Commands were checked: every part, area, address and view lies inside
//!   memory of the device; formats, samples and sizes fit.
//! * `Command::Pipeline` carries the back end's own pipeline.
//! * What an indirect command set (root words, vertices, indices) is unset
//!   by commands the layer adds after it.
//! * A `Ready`, the memory, heaps and pipelines it uses and the fences of a
//!   submission live until the queue's last signal of it.
//! * One `submit` has at most `MAX_POINTS` waits and signals.
//! * A `Command::Topology` follows its pipeline and is of its kind.
//! * `code` is asked once for a shader, `graphics` and `compute` with the
//!   codes of their description's shaders.
//!
//! Of a list with [`Checks::Safe`] only what concerns memory: commands that
//! broke that are gone, but viewports hold any numbers, scissors may be fewer
//! or turned inside out, indices may be missing, a depth test may have no
//! depth, and accesses may lack their barriers. A heap of
//! [`Device::plain_heap`] holds what the program wrote there; its entries
//! are the program's to answer for, as in Direct3D 12.
//!
//! What may surprise:
//!
//! * The targets of colour are all of one size; depth may be larger, as in
//!   Direct3D 9. The colour's size counts.
//! * `layer` and `layers` of an attachment or a view of a volume are its
//!   slices in that mip. A view that is only read has all of them.
//! * Offsets, rows and slices in buffers are multiples of a texel (or block),
//!   but of 4 for texels of 12 bytes: Direct3D 12's rows are multiples of 256.
//! * A copy between mips of blocks may end inside the smaller one's last
//!   block; blocks are copied whole.
//!
//! # What it must do
//!
//! * `format` answers with `SAMPLED` for a depth format whose texture can be
//!   sampled through its colour twin (D32Float as R32Float).
//! * A `submit` that fails has done nothing.
//! * Dropping a `BackQueue` stops it: when that returns, nothing of it runs
//!   and every point it was given to signal is signalled.
//! * A `Ready` keeps no memory alive (`Hold::Nothing`).
//!
//! # What Direct3D allows and the layer does not
//!
//! * Copies between blocks and texels of the same size (Bc7Unorm and
//!   Rgba32Uint): through a buffer, by `Download` and `Upload`.
//!
//! The library brings no allocator and no panic handler.

#![no_std]

extern crate alloc;
#[cfg(any(test, feature = "host"))]
extern crate std;

mod access;
mod base;
mod chain;
mod check;
mod desc;
mod device;
mod fence;
mod format;
mod heap;
mod list;
pub mod null;
mod pipeline;
mod pool;
mod queue;
#[cfg(any(test, feature = "suite"))]
pub mod suite;
mod sync;
mod system;

pub use chain::{Chain, Shown};
pub use device::{Device, Hold};
pub use fence::Fence;
pub use heap::{SamplerHeap, ViewHeap};
pub use list::{Checks, Finished, List};
pub use opos_gputypes::*;
pub use pool::Pool;
pub use queue::Queue;
#[cfg(any(test, feature = "host"))]
pub use system::host;
pub use system::kernel;

/// The adapters there are, real ones first; the software one is always
/// there and last.
pub fn adapters() -> alloc::vec::Vec<opos_winabi::gpu::Adapter> {
    system::adapters()
}
