//! `opos-sm3`: Direct3D 9's shaders, the bytecode of vertex shaders 1.1 to
//! 3.0 and pixel shaders 1.1 to 3.0 as well as the fixed functions, read into
//! the shared shader form.
//!
//! * `decode.rs`: words to a [`Listing`] (`op.rs`: which instructions there
//!   are; `constants.rs`: the names a compiler left); `list.rs`: as text.
//! * `check.rs`: whether it may do what it says; `refused.rs`: why not.
//! * `translate.rs`, `alu.rs`, `texture.rs`: [`Program::translate`].
//! * `state.rs`: what else a shader depends on: [`VertexKey`], [`PixelKey`],
//!   and the constants the caller fills in.
//! * [`device`]: the state as Direct3D 9's functions set it, made into those.
//! * `ends.rs`: what Direct3D 10 and later have no state for (fog, the alpha
//!   test, clip planes, point sprites, pixel centres), for both kinds.
//! * [`fixed`]: what is calculated where a program sets no shader.
//! * `join.rs`: [`join`] brings the two stages together, which are translated
//!   apart.
//! * `facts.rs`: what a shader says of itself; `bind.rs`: where it finds its
//!   constants; `code.rs`: small words to write vectors with.

#![no_std]

extern crate alloc;

mod alu;
mod bind;
mod check;
mod code;
pub mod constants;
mod decode;
pub mod device;
mod ends;
mod facts;
pub mod fixed;
mod join;
mod list;
mod op;
mod refused;
mod state;
mod texture;
mod translate;

pub use decode::{Comparison, Dst, Extra, File, Inst, Listing, Modifier, Relative, Semantic, Shape, Src, Usage, WORDS};
pub use ends::{COLORS, COORDINATES, FOG, SPRITE};
pub use facts::SPRITE_NAME;
pub use fixed::{FixedPixel, FixedState, FixedVertex, fixed_pixel, fixed_vertex};
pub use join::join;
pub use op::{Model, Op};
pub use refused::Reason;
pub use state::*;

use alloc::vec::Vec;
use ends::Handed;
use opos_gputypes::Error;
use opos_gputypes::front::{Facts, Front, Refused, Semantic as Link};
use opos_shader::Builder;

/// Goes up whenever a translation comes out otherwise: part of the key of a
/// cache that outlives the program.
pub const VERSION: u32 = 1;

/// A shader that may do all it says.
#[derive(Clone, PartialEq, Debug)]
pub struct Program {
    pub listing: Listing,
    checked: check::Facts,
}

/// Reads the words, without asking whether the shader may do what they say.
pub fn decode(words: &[u32]) -> Result<Listing, Refused> {
    Ok(decode::decode(words)?)
}

pub fn parse(words: &[u32]) -> Result<Program, Refused> {
    let listing = decode::decode(words)?;
    let checked = check::check(&listing)?;
    Ok(Program { listing, checked })
}

impl Program {
    pub fn facts(&self) -> Facts {
        facts::facts(self)
    }

    /// Writes the shader's own definitions over the device's constants. The
    /// caller does it for a shader that addresses its constants, since it may
    /// come upon them; gives whether it does.
    pub fn define(&self, floats: &mut [[f32; 4]]) -> bool {
        if self.checked.addressed {
            for (n, v) in &self.checked.floats {
                if let Some(c) = floats.get_mut(usize::from(*n)) {
                    *c = v.map(f32::from_bits);
                }
            }
        }
        self.checked.addressed
    }

    /// Which input register of a vertex shader takes which element.
    pub fn inputs(&self) -> Vec<(u16, Semantic)> {
        let mut list: Vec<(u16, Semantic)> = Vec::new();
        for d in &self.checked.inputs {
            if !list.iter().any(|l| l.0 == d.register) {
                list.push((d.register, d.semantic));
            }
        }
        list
    }
}

/// A shader, and what it hands to the pixel shader or takes from the vertex
/// shader. That depends on the state too: fog and point sprites.
#[derive(Clone, PartialEq, Debug)]
pub struct Linked {
    pub front: Front,
    pub links: Vec<Link>,
}

impl Linked {
    fn new(b: Builder, handed: &[Handed]) -> Result<Linked, Refused> {
        // The one way it can fail: calls and matrices made it too large.
        let shader = b.finish().map_err(|e| {
            debug_assert!(matches!(e, Error::Shader("too many values" | "no block, or too many")), "a shader was written wrongly: {e:?}");
            Reason::Large
        })?;
        Ok(Linked { front: Front { shader, patch: None, data: Vec::new() }, links: handed.iter().map(Handed::element).collect() })
    }
}
