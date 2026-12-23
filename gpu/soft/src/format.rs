//! What can be done with each format.

use opos_gputypes::{Format, usage};

/// `usage` bits the format can have.
pub fn uses(format: Format) -> u32 {
    use Format::*;
    match format {
        Unknown => 0,
        // Sampled through the formats of their colour.
        D32FloatS8 | D32Float | D24UnormS8 | D16Unorm => usage::DEPTH | usage::SAMPLED,
        R32FloatX8 | X32G8Uint | R24UnormX8 | X24G8Uint | Rgb32Float | Rgb32Uint | Rgb32Sint | Rgb9e5 => usage::SAMPLED,
        _ if opos_texture::blocks(format) != 1 => usage::SAMPLED,
        Rgba8Srgb | Bgra8Srgb | Bgrx8Srgb => usage::SAMPLED | usage::TARGET,
        // What windows and the screen show.
        Bgra8Unorm | Bgrx8Unorm | Rgba8Unorm | Rgb10a2Unorm | Rgba16Float => usage::SAMPLED | usage::STORAGE | usage::TARGET | usage::SCREEN,
        _ => usage::SAMPLED | usage::STORAGE | usage::TARGET,
    }
}
