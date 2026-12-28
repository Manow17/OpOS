//! `opos-texture`: formats, block compression, layouts and sampling, for the
//! software GPU.
//!
//! * `format.rs`: what a texel's bytes mean; `srgb.rs`, `float.rs`: numbers.
//! * `block.rs`, `block/`: BC1 to BC7.
//! * `layout.rs`: where a texture's parts lie.
//! * `view.rs`, `sampler.rs`: what the view and sampler heaps hold.
//! * `sample.rs`, `cube.rs`: filtering.
//! * `help.rs`: what shaders call.
//!
//! What Windows's software Direct3D gives is the reference: `windows/warp.cpp`
//! records it into `warp/`, and the tests compare.

#![no_std]

extern crate alloc;

mod block;
mod cube;
mod float;
mod format;
mod help;
mod layout;
mod sample;
mod sampler;
mod srgb;
mod view;

pub use block::block;
pub use format::{Kind, blocks, bytes, from_number, kind, load, store, store_bits};
pub use help::HELP;
pub use layout::layout;
pub use sampler::{Borders, borders, pack_sampler};
pub use view::pack_view;
