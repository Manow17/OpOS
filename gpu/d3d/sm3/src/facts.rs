//! What a shader says of itself in the words all of Direct3D's translators
//! share: `opos_gputypes::front`.

use crate::bind::{CONSTANTS, STATE};
use crate::check::Declared;
use crate::decode::{Semantic, Shape, Usage};
use crate::ends::{COLORS, COORDINATES, FOG, Handed, semantic};
use crate::state::{PixelConstants, PixelState, VertexConstants, VertexState};
use crate::Program;
use alloc::vec::Vec;
use opos_gputypes::Dimension;
use opos_gputypes::front::{self, Class, Facts, Kind, Number, Resource, slot};
use opos_gputypes::shader::Stage;

impl Usage {
    /// The name that Direct3D 10 and later have for it.
    pub fn semantic(self) -> &'static str {
        match self {
            Usage::Position => "POSITION",
            Usage::BlendWeight => "BLENDWEIGHT",
            Usage::BlendIndices => "BLENDINDICES",
            Usage::Normal => "NORMAL",
            Usage::PointSize => "PSIZE",
            Usage::TexCoord => "TEXCOORD",
            Usage::Tangent => "TANGENT",
            Usage::Binormal => "BINORMAL",
            Usage::TessFactor => "TESSFACTOR",
            Usage::PositionT => "POSITIONT",
            Usage::Color => "COLOR",
            Usage::Fog => "FOG",
            Usage::Depth => "DEPTH",
            Usage::Sample => "SAMPLE",
        }
    }
}

/// The name of [`crate::SPRITE`]'s slot.
pub const SPRITE_NAME: &str = "SPRITE";

fn element(name: &str, index: u8, register: u32, mask: u8, used: u8, slot: u32) -> front::Semantic {
    front::Semantic {
        name: name.into(),
        index: index.into(),
        register,
        mask,
        used,
        number: Number::Float,
        system: u32::from(slot == slot::POSITION),
        stream: 0,
        precision: 0,
        slot,
        at: mask.trailing_zeros().min(3) as u8,
    }
}

fn named(s: Semantic, register: u32, mask: u8, used: u8, slot: u32) -> front::Semantic {
    element(s.usage.semantic(), s.index, register, mask, used, slot)
}

impl Handed {
    pub(crate) fn element(&self) -> front::Semantic {
        let slot = self.slot.into();
        match self.semantic {
            Some(s) => named(s, slot, self.mask, self.mask, slot),
            None => element(SPRITE_NAME, 0, slot, self.mask, self.mask, slot),
        }
    }
}

pub fn facts(p: &Program) -> Facts {
    let (listing, c) = (&p.listing, &p.checked);
    let pixel = listing.stage == Stage::Pixel;
    let three = listing.model >= 0x30;
    let used = |d: &Declared, by: u8| if c.relative[usize::from(!pixel && by == 0)] { d.mask } else { by & d.mask };

    let mut resources: Vec<Resource> = Vec::new();
    let mut resource = |class, first, kind, number| resources.push(Resource { class, space: 0, first, count: 1, kind, number, counter: false });
    let sizes = if pixel { [size_of::<PixelConstants>(), size_of::<PixelState>()] } else { [size_of::<VertexConstants>(), size_of::<VertexState>()] };
    for (register, bytes) in [CONSTANTS, STATE].into_iter().zip(sizes) {
        resource(Class::Constants, register, Kind::Constants { bytes: bytes as u32 }, Number::Unknown);
    }
    for n in (0..16).filter(|n| c.samples >> n & 1 != 0) {
        let dimension = match c.textures[n] {
            Some(Shape::Cube) => Dimension::Cube,
            Some(Shape::Volume) => Dimension::D3,
            _ => Dimension::D2,
        };
        resource(Class::View, n as u32, Kind::Texture { dimension, array: false, samples: false }, Number::Float);
        resource(Class::Sampler, n as u32, Kind::Sampler { compare: false }, Number::Unknown);
    }

    let mut inputs = Vec::new();
    let mut outputs = Vec::new();
    if pixel {
        if three {
            inputs.extend(c.inputs.iter().map(|d| named(d.semantic, d.register.into(), d.mask, used(d, c.reads[0][usize::from(d.register)]), d.register.into())));
        } else {
            for (file, usage, first) in [(0, Usage::Color, COLORS), (1, Usage::TexCoord, COORDINATES)] {
                for (n, &mask) in (0u8..).zip(&c.reads[file]).filter(|r| *r.1 != 0) {
                    inputs.push(named(semantic(usage, n), n.into(), mask, mask, (first + n).into()));
                }
            }
        }
        for (n, &mask) in (0u8..4).zip(&c.writes).filter(|w| *w.1 != 0) {
            outputs.push(named(semantic(Usage::Color, n), n.into(), 15, mask, n.into()));
        }
        if listing.model < 0x20 {
            outputs.push(named(semantic(Usage::Color, 0), 0, 15, 15, 0));
        }
        if c.depth {
            outputs.push(named(semantic(Usage::Depth, 0), u32::MAX, 1, 1, 8));
        }
    } else {
        inputs.extend(c.inputs.iter().map(|d| named(d.semantic, d.register.into(), d.mask, used(d, c.reads[0][usize::from(d.register)]), d.register.into())));
        if three {
            for d in &c.outputs {
                let slot = match d.semantic {
                    Semantic { usage: Usage::Position, index: 0 } => slot::POSITION,
                    Semantic { usage: Usage::PointSize, .. } => slot::POINT_SIZE,
                    _ => d.register.into(),
                };
                outputs.push(named(d.semantic, d.register.into(), d.mask, d.mask, slot));
            }
        } else {
            outputs.push(named(semantic(Usage::Position, 0), 0, 15, 15, slot::POSITION));
            for n in 0..10u8 {
                let (usage, index, from) = if n < COORDINATES { (Usage::Color, n, 8 + n) } else { (Usage::TexCoord, n - COORDINATES, n - COORDINATES) };
                let mask = c.writes[usize::from(from)];
                if mask != 0 {
                    outputs.push(named(semantic(usage, index), index.into(), mask, mask, n.into()));
                }
            }
            if c.fog {
                outputs.push(named(semantic(Usage::Fog, 0), 1, 1, 1, FOG.into()));
            }
            if c.size {
                outputs.push(named(semantic(Usage::PointSize, 0), 2, 1, 1, slot::POINT_SIZE));
            }
        }
    }
    Facts { stage: listing.stage, model: [listing.model >> 4, listing.model & 15], group: [0; 3], resources, inputs, outputs, patch: Vec::new(), needs: 0 }
}
