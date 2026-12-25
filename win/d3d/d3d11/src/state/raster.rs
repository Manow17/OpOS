//! Rasterizer states.

use super::{State, state};
use crate::child::{Child, put};
use crate::device::Device;
use opos_com::E_INVALIDARG;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held};
use opos_gputypes::{Cull, Raster};

pub struct RasterState {
    pub child: Child,
    face: Face<ID3D11RasterizerState2::Table>,
    pub desc: D3D11_RASTERIZER_DESC2,
    pub raster: Raster,
    pub scissor: bool,
}

state! { RasterState { face: ID3D11RasterizerState2 }, raster, [u32; 12] }

fn key(d: &D3D11_RASTERIZER_DESC2) -> [u32; 12] {
    let flags = [d.FrontCounterClockwise, d.DepthClipEnable, d.ScissorEnable, d.MultisampleEnable, d.AntialiasedLineEnable].map(|b| b.0 as u32);
    [d.FillMode, d.CullMode, flags[0], d.DepthBias as u32, d.DepthBiasClamp.to_bits(), d.SlopeScaledDepthBias.to_bits(), flags[1], flags[2], flags[3], flags[4], d.ForcedSampleCount, d.ConservativeRaster]
}

impl RasterState {
    pub fn get(device: &Device, desc: &D3D11_RASTERIZER_DESC2) -> Result<Held<RasterState>, i32> {
        let normal = D3D11_RASTERIZER_DESC2 {
            FrontCounterClockwise: desc.FrontCounterClockwise.is().into(),
            DepthClipEnable: desc.DepthClipEnable.is().into(),
            ScissorEnable: desc.ScissorEnable.is().into(),
            MultisampleEnable: desc.MultisampleEnable.is().into(),
            AntialiasedLineEnable: desc.AntialiasedLineEnable.is().into(),
            ..*desc
        };
        let cull = match normal.CullMode {
            D3D11_CULL_NONE => Cull::None,
            D3D11_CULL_FRONT => Cull::Front,
            D3D11_CULL_BACK => Cull::Back,
            _ => return Err(E_INVALIDARG),
        };
        if !matches!(normal.FillMode, D3D11_FILL_WIREFRAME | D3D11_FILL_SOLID) {
            return Err(E_INVALIDARG);
        }
        let raster = Raster {
            wire: normal.FillMode == D3D11_FILL_WIREFRAME,
            cull,
            front_ccw: normal.FrontCounterClockwise.is(),
            bias: normal.DepthBias,
            bias_clamp: normal.DepthBiasClamp,
            bias_slope: normal.SlopeScaledDepthBias,
            clip_depth: normal.DepthClipEnable.is(),
        };
        let make = || Held::new(|at| RasterState { child: Child::new(device), face: Face::new(&TABLE, at), desc: normal, raster, scissor: normal.ScissorEnable.is() });
        RasterState::cache(&device.states).get(&key(&normal), make)
    }
}

impl ID3D11RasterizerState::Methods for RasterState {
    unsafe fn GetDesc(&self, desc: *mut D3D11_RASTERIZER_DESC) {
        // SAFETY: the program's pointer. The newer description only has more at its end.
        unsafe { put(desc, core::ptr::from_ref(&self.desc).cast::<D3D11_RASTERIZER_DESC>().read()) };
    }
}
impl ID3D11RasterizerState1::Methods for RasterState {
    unsafe fn GetDesc1(&self, desc: *mut D3D11_RASTERIZER_DESC1) {
        // SAFETY: as above.
        unsafe { put(desc, core::ptr::from_ref(&self.desc).cast::<D3D11_RASTERIZER_DESC1>().read()) };
    }
}
impl ID3D11RasterizerState2::Methods for RasterState {
    unsafe fn GetDesc2(&self, desc: *mut D3D11_RASTERIZER_DESC2) {
        // SAFETY: the program's pointer.
        unsafe { put(desc, self.desc) };
    }
}
