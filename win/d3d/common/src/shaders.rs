//! A program's shaders, from bytes to code.

use alloc::sync::Arc;
use opos_gputypes::Buffer;
use opos_gputypes::front::{Binding, Refused};
use opos_gputypes::shader::Shader;

/// A shader the program gave, and what was made of it.
pub struct Source {
    pub digest: [u8; 16],
    pub program: Program,
}

pub enum Program {
    Dxbc(opos_dxbc::Program),
    Dxil(opos_dxil::Program),
    Sm3(opos_sm3::Program),
}

/// Translated, optimized, its constants in a buffer. Compiled by a worker.
pub struct Ready {
    pub shader: Arc<Shader>,
    pub patch: Option<Arc<Shader>>,
    pub data: Option<Buffer>,
}

#[derive(Default)]
pub struct Shaders {
    _list: (),
}

impl Shaders {
    /// Equal bytes give the same Arc.
    pub fn source(&self, _kind: Class, _bytes: &[u8]) -> Result<Arc<Source>, Refused> {
        Err(Refused::Unsupported("shaders wait for piece 12"))
    }

    /// `key`: `Places` and, for Direct3D 9, the states in the shader. Begins the
    /// work on a worker unless it is there.
    pub fn begin(&self, _source: &Arc<Source>, _key: &Key) -> Arc<Pending> {
        Arc::new(Pending { _state: () })
    }
}

pub enum Class {
    Dxbc,
    Dxil,
    Sm3,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub bindings: Arc<[Binding]>,
    pub zero: Option<u32>,
    pub data: Option<u32>,
    pub state: Arc<[u32]>,
}

pub struct Pending {
    _state: (),
}

impl Pending {
    pub fn wait(&self) -> Result<Arc<Ready>, Refused> {
        Err(Refused::Unsupported("shaders wait for piece 12"))
    }
}

/// For Direct3D 10 to 12. Drops outputs nobody reads, gives 0 for what is missing, packs the
/// rest into the rasterizer's 32 slots. `primitive`: the slot where a
/// geometry shader writes SV_PrimitiveID, which `to` then reads, flat.
/// (Until piece 12 both come back as they are.)
pub fn link(from: &Shader, to: &Shader, _primitive: Option<u32>) -> (Shader, Shader) {
    (from.clone(), to.clone())
}
