//! What the engine's caches hold back, and what they still hold of before
//! (PIPE_CONTROL, 2a:1120; 9:41 to 47).

use crate::batch::Batch;
use crate::forms::pipe_control as pc;
use opos_gputypes::Use;

/// What was written: colours, depth and stencil, by shaders.
pub const TARGET: u32 = 1;
pub const DEPTH: u32 = 2;
pub const DATA: u32 = 4;
/// It has to come to memory, not only to the cache all parts share.
pub const MEMORY: u32 = 8;
/// What was read may be old: by samplers, as vertices or indices, as constants
/// and states.
pub const TEXTURE: u32 = 16;
pub const VERTEX: u32 = 32;
pub const CONSTANT: u32 = 64;
/// Shaders' code.
pub const CODE: u32 = 128;
/// Nothing but that everything before is done.
pub const WAIT: u32 = 256;

pub const WRITTEN: u32 = TARGET | DEPTH | DATA | MEMORY;
const READ: u32 = TEXTURE | VERTEX | CONSTANT | CODE;

/// What a barrier asks for. Copies on this engine are shaders, clears and
/// resolves are draws.
pub fn barrier(before: Use, after: Use) -> u32 {
    let written = match before {
        Use::Common => TARGET | DEPTH | DATA,
        Use::Target => TARGET,
        Use::DepthWrite => DEPTH,
        Use::Storage => DATA,
        Use::CopyTo => TARGET | DEPTH | DATA,
        _ => WAIT,
    };
    written
        | match after {
            Use::Common | Use::Screen => MEMORY | TEXTURE | VERTEX | CONSTANT,
            Use::Sampled | Use::DepthRead | Use::CopyFrom => TEXTURE,
            // Whole texels are fetched by the sampler from there too.
            Use::Storage => TEXTURE,
            // These read past the shared cache.
            Use::Vertex | Use::Index => MEMORY | VERTEX,
            Use::Indirect => MEMORY,
            Use::Constant => TEXTURE | CONSTANT,
            Use::Target | Use::DepthWrite | Use::CopyTo => WAIT,
        }
}

/// Waits until everything before is done and seen, then lets the caches read
/// anew. `scrap`: eight bytes for the engine to write, which is how it says
/// that it is done.
pub fn flush(batch: &mut Batch, scrap: u64, what: u32) {
    if what == 0 {
        return;
    }
    let drawn = what & (TARGET | DEPTH) != 0;
    if drawn {
        // The cache behind those of colours and depth is flushed with both
        // (2a:1123, 2a:1131), but depth never without its stall (14:4), with
        // which colours do not go (9:44): so they go before.
        batch.put(&pc::FORM, |f| {
            f.on(&[pc::COMMAND_STREAMER_STALL_ENABLE, pc::RENDER_TARGET_CACHE_FLUSH_ENABLE]);
        });
    }
    batch.put(&pc::FORM, |f| {
        f.on(&[pc::COMMAND_STREAMER_STALL_ENABLE]).set(pc::POST_SYNC_OPERATION, 1u32).set(pc::ADDRESS, scrap);
        if drawn {
            f.on(&[pc::RENDER_TARGET_CACHE_FLUSH_ENABLE, pc::TILE_CACHE_FLUSH_ENABLE, pc::DEPTH_CACHE_FLUSH_ENABLE, pc::DEPTH_STALL_ENABLE]);
        }
        if what & (DATA | CONSTANT) != 0 {
            f.on(&[pc::HDC_PIPELINE_FLUSH]);
        }
        if what & DATA != 0 && what & MEMORY != 0 {
            f.on(&[pc::DC_FLUSH_ENABLE]);
        }
    });
    if what & READ != 0 {
        // These act as soon as they are read, so not together with the
        // flushes (9:41).
        batch.put(&pc::FORM, |f| {
            f.on(&[pc::COMMAND_STREAMER_STALL_ENABLE]);
            for (bit, field) in [
                (TEXTURE, pc::TEXTURE_CACHE_INVALIDATION_ENABLE),
                (VERTEX, pc::VF_CACHE_INVALIDATION_ENABLE),
                // Not the bit named after them (14:19).
                (CONSTANT, pc::STATE_CACHE_INVALIDATION_ENABLE),
                (CONSTANT, pc::COMMAND_CACHE_INVALIDATE_ENABLE),
                (CODE, pc::INSTRUCTION_CACHE_INVALIDATE_ENABLE),
            ] {
                f.set(field, u32::from(what & bit != 0));
            }
        });
    }
}
