//! Shaders of all six stages. They are translated and compiled by the
//! workers from the moment they are made.

use crate::binding::{self, Registers};
use crate::child::{Child, Class, child, counted, same};
use crate::device::Device;
use alloc::sync::Arc;
use core::ffi::c_void;
use opos_com::Guid;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held, Object};
use opos_d3d_common::{Pending, Program, Source};
use opos_gputypes::StreamOut;
use opos_gputypes::front::Facts;
use opos_gputypes::shader::Stage;

pub struct Shader {
    pub child: Child,
    face: Face<ID3D11DeviceChild::Table>,
    /// The stage it is bound to. A geometry shader that only streams out may
    /// be made of a vertex or domain shader's code: `facts` tells.
    pub stage: Stage,
    pub source: Arc<Source>,
    pub registers: Registers,
    /// Its code, on its way.
    pub code: Arc<Pending>,
    /// Of a geometry shader made with stream output.
    pub stream: Option<StreamOut>,
}

/// The six interfaces have no methods of their own: one table is all of them.
static TABLE: ID3D11DeviceChild::Table = ID3D11DeviceChild::Of::<Shader>::TABLE;

impl Shader {
    /// Of a source that was checked. E_INVALIDARG: it names registers there
    /// are not.
    pub fn new(device: &Device, stage: Stage, source: Arc<Source>, stream: Option<StreamOut>) -> Result<Held<Shader>, i32> {
        let (registers, key) = binding::bind(facts(&source))?;
        let code = device.gpu.shaders.begin(&source, &key);
        Ok(Held::new(|at| Shader { child: Child::new(device), face: Face::new(&TABLE, at), stage, source, registers, code, stream }))
    }

    pub fn facts(&self) -> &Facts {
        facts(&self.source)
    }
}

pub(crate) fn facts(source: &Source) -> &Facts {
    match &source.program {
        Program::Dxbc(p) => p.facts(),
        Program::Dxil(p) => p.facts(),
        Program::Sm3(_) => unreachable!("Direct3D 11 reads no shader of version 3"),
    }
}

impl Object for Shader {
    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        let iids = match self.stage {
            Stage::Vertex => ID3D11VertexShader::IIDS,
            Stage::Hull => ID3D11HullShader::IIDS,
            Stage::Domain => ID3D11DomainShader::IIDS,
            Stage::Geometry => ID3D11GeometryShader::IIDS,
            Stage::Pixel => ID3D11PixelShader::IIDS,
            Stage::Compute => ID3D11ComputeShader::IIDS,
        };
        self.face.answers(iid, iids)
    }
    counted!();
}
child! { Shader }

impl Class for Shader {
    fn is(table: *const c_void) -> bool {
        same(table, &TABLE)
    }
}
