//! Pipelines: descriptions with their shaders made ready to run.

use alloc::sync::Arc;
use core::any::Any;
use opos_gputypes::{Code, Codes, Error, GraphicsDesc, Pipeline, ROOT_WORDS, Topology};
use opos_shader::Shader;
use opos_shader::run::{Program, interpret};

/// What shaders reach: the root words, and the heaps they find views in.
#[derive(Clone)]
pub struct Root {
    pub words: [u32; ROOT_WORDS],
    pub views: *const u8,
    pub samplers: *const u8,
}

// SAFETY: plain addresses, which shaders only read.
unsafe impl Send for Root {}
// SAFETY: as above.
unsafe impl Sync for Root {}

/// A shader ready to run: made shorter, then compiled, or interpreted where the
/// processor lacks AVX2 and FMA.
pub fn program(shader: &Arc<Shader>) -> Result<Arc<dyn Program>, Error> {
    opos_shader::plain(shader)?;
    let mut short = Shader::clone(shader);
    opos_shader_passes::optimize(&mut short);
    match opos_jit::compile(&short) {
        Err(Error::Unsupported) => Ok(interpret(&Arc::new(short))),
        made => made,
    }
}

/// A shader's [`program`], as the layer passes it on.
pub struct Coded(pub Arc<dyn Program>);

impl Code for Coded {
    fn any(&self) -> &dyn Any {
        self
    }
}

/// The program in a code of this back end.
pub fn coded(code: &Arc<dyn Code>) -> Result<Arc<dyn Program>, Error> {
    code.any().downcast_ref::<Coded>().map(|c| c.0.clone()).ok_or(Error::Invalid("a shader another back end compiled"))
}

pub struct Graphics {
    pub desc: GraphicsDesc,
    pub vertex: Arc<dyn Program>,
    pub pixel: Option<Arc<dyn Program>>,
}

impl Graphics {
    pub fn new(desc: &GraphicsDesc, codes: &Codes) -> Result<Graphics, Error> {
        use Topology::*;
        // Pieces 10 and 11.
        if desc.middle.is_some() || matches!(desc.topology, LinesAdjacent | LineStripAdjacent | TrianglesAdjacent | TriangleStripAdjacent | Patches(_)) {
            return Err(Error::Unsupported);
        }
        Ok(Graphics { desc: desc.clone(), vertex: coded(codes.vertex)?, pixel: codes.pixel.map(coded).transpose()? })
    }
}

impl Pipeline for Graphics {
    fn any(&self) -> &dyn Any {
        self
    }
}
