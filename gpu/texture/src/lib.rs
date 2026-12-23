//! `opos-texture`: formats, block compression, layouts and sampling, for the
//! software GPU. `SoftView`, what it writes into a view heap, is
//! `opos_shader::run`'s.

#![no_std]

extern crate alloc;

mod help;

pub use help::HELP;

use opos_gputypes::{Error, Format, Layout, SAMPLER_BYTES, SamplerDesc, TextureDesc};

/// Linear: mips one after another, rows a multiple of 64 bytes.
pub fn layout(desc: &TextureDesc) -> Result<Layout, Error> {
    let _ = desc;
    Err(Error::Unsupported)
}

/// Four channels: bits of f32, or integers.
pub fn load(format: Format, texel: &[u8]) -> [u32; 4] {
    let _ = (format, texel);
    unimplemented!("Phase 8 piece 7")
}

pub fn store(format: Format, value: [u32; 4], texel: &mut [u8]) {
    let _ = (format, value, texel);
    unimplemented!("Phase 8 piece 7")
}

/// A block of BC1 to BC7.
pub fn block(format: Format, block: &[u8]) -> [[u32; 4]; 16] {
    let _ = (format, block);
    unimplemented!("Phase 8 piece 7")
}

/// `border`: its index in [`borders`].
pub fn pack_sampler(desc: &SamplerDesc, border: u32) -> [u8; SAMPLER_BYTES] {
    let _ = (desc, border);
    unimplemented!("Phase 8 piece 7")
}

pub fn borders() -> &'static Borders {
    unimplemented!("Phase 8 piece 7")
}

/// The border colours of all samplers.
pub struct Borders(());
impl Borders {
    pub fn add(&self, color: [f32; 4]) -> u32 {
        let _ = color;
        unimplemented!("Phase 8 piece 7")
    }
    pub fn get(&self, index: u32) -> [f32; 4] {
        let _ = index;
        unimplemented!("Phase 8 piece 7")
    }
}
