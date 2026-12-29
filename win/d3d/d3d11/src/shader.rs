//! Shaders of all six stages. They are translated and compiled by the
//! workers from the moment they are made. What is refused was measured with
//! WARP: `win/tests/d3d/d3d11/objects/shaders.cpp`.

#[cfg(test)]
mod tests;

use crate::binding::{self, Registers};
use crate::child::{Child, Class, child, counted, same};
use crate::device::Device;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::{CStr, c_void};
use opos_com::{E_INVALIDARG, Guid};
use opos_d3d_abi::common::*;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held, Object};
use opos_d3d_common::{Class as bytecode, Pending, Program, Source};
use opos_dxcontainer::Container;
use opos_gputypes::front::{Facts, Semantic};
use opos_gputypes::{OutEntry, StreamOut};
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

/// The container that a program gives: whole, and with the sum that belongs to it.
pub(crate) fn container(code: &[u8]) -> Result<Container<'_>, i32> {
    Container::read(code).ok().filter(|c| c.bytes().len() == code.len() && c.sum_holds()).ok_or(E_INVALIDARG)
}

/// A program's shader, if this device runs it.
fn read(device: &Device, code: &[u8]) -> Result<Arc<Source>, i32> {
    let container = container(code)?;
    // Below 10_0: only what the compiler also wrote in the older form.
    if device.level < D3D_FEATURE_LEVEL_10_0 && container.part(*b"Aon9").is_none() {
        return Err(E_INVALIDARG);
    }
    // Direct3D 11 has no shaders of the later compiler.
    let source = device.gpu.shaders.source(bytecode::Dxbc, code).map_err(|_| E_INVALIDARG)?;
    if facts(&source).model <= device.model() { Ok(source) } else { Err(E_INVALIDARG) }
}

/// What stream output shall write, and how far apart.
pub struct Streams<'a> {
    pub entries: &'a [D3D11_SO_DECLARATION_ENTRY],
    pub strides: &'a [u32],
    pub drawn: u32,
}

impl Streams<'_> {
    /// Against a shader's outputs.
    ///
    /// # Safety
    /// The entries' names are null or strings that end.
    unsafe fn read(&self, outputs: &[Semantic]) -> Option<StreamOut> {
        const BUFFERS: usize = D3D11_SO_BUFFER_SLOT_COUNT as usize;
        let mut ends = [0u32; BUFFERS];
        let mut streams = [None; BUFFERS];
        // What was taken already, and which of its components.
        let mut seen: Vec<(u32, u32)> = Vec::new();
        let mut entries = Vec::new();
        for e in self.entries {
            let slot = usize::from(e.OutputSlot);
            let stream = streams.get_mut(slot)?.get_or_insert(e.Stream);
            if *stream != e.Stream || e.ComponentCount == 0 {
                return None;
            }
            ends[slot] += 4 * u32::from(e.ComponentCount);
            let (from, first) = if e.SemanticName.is_null() {
                // A gap has a length and nothing else.
                (e.SemanticIndex == 0 && e.StartComponent == 0).then_some((None, 0))?
            } else {
                // SAFETY: the caller's word.
                let name = unsafe { CStr::from_ptr(e.SemanticName.cast()) }.to_str().ok()?;
                let found = outputs.iter().find(|s| u32::from(s.stream) == e.Stream && s.index == e.SemanticIndex && s.name.eq_ignore_ascii_case(name) && s.slot != u32::MAX)?;
                let end = u32::from(e.StartComponent) + u32::from(e.ComponentCount);
                if end > found.mask.count_ones() {
                    return None;
                }
                let taken = (1 << end) - (1 << e.StartComponent);
                if seen.iter().any(|&(slot, components)| slot == found.slot && components & taken != 0) {
                    return None;
                }
                seen.push((found.slot, taken));
                (Some(found.slot), found.at + e.StartComponent)
            };
            entries.push(OutEntry { stream: e.Stream as u8, from, first, count: e.ComponentCount, buffer: e.OutputSlot });
        }
        let mut strides = [0; BUFFERS];
        strides.get_mut(..self.strides.len())?.copy_from_slice(self.strides);
        let far = strides.iter().zip(ends).all(|(&stride, end)| stride.is_multiple_of(4) && stride <= D3D11_SO_BUFFER_MAX_STRIDE_IN_BYTES && stride >= end);
        (far && !seen.is_empty()).then_some(StreamOut { entries, strides, drawn: u8::try_from(self.drawn).ok() })
    }
}

impl Shader {
    /// Checks a shader of one stage. The linkage would say what stands behind
    /// its interfaces; those that have some are refused.
    pub fn create(device: &Device, stage: Stage, code: &[u8]) -> Result<Held<Shader>, i32> {
        let source = read(device, code)?;
        if facts(&source).stage != stage {
            return Err(E_INVALIDARG);
        }
        Shader::new(device, stage, source, None)
    }

    /// A geometry shader with stream output, or what a vertex or domain shader
    /// makes, streamed out.
    ///
    /// # Safety
    /// The entries' names are null or strings that end.
    pub unsafe fn create_streaming(device: &Device, code: &[u8], streams: &Streams) -> Result<Held<Shader>, i32> {
        let source = read(device, code)?;
        let from = facts(&source).stage;
        // Below 11_0 there is one stream, which is drawn, and one buffer for it.
        let eleven = device.level >= D3D_FEATURE_LEVEL_11_0;
        let drawn = streams.drawn == 0 && streams.entries.iter().all(|e| e.OutputSlot == 0) || eleven && (streams.drawn < D3D11_SO_STREAM_COUNT || streams.drawn == D3D11_SO_NO_RASTERIZED_STREAM);
        if !drawn || !matches!(from, Stage::Geometry | Stage::Vertex | Stage::Domain) {
            return Err(E_INVALIDARG);
        }
        if streams.entries.is_empty() && streams.strides.is_empty() && from == Stage::Geometry {
            return Shader::new(device, Stage::Geometry, source, None);
        }
        // SAFETY: the caller's word.
        let out = unsafe { streams.read(&facts(&source).outputs) }.ok_or(E_INVALIDARG)?;
        Shader::new(device, Stage::Geometry, source, Some(out))
    }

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
