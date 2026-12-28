//! Rasterizer states.

use super::{State, state};
use crate::child::{Child, put};
use crate::device::Device;
use opos_com::{E_INVALIDARG, E_OUTOFMEMORY};
use opos_d3d_abi::common::*;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{BOOL, Face, Held};
use opos_gputypes::{Cull, Raster};

pub struct RasterState {
    pub child: Child,
    face: Face<ID3D11RasterizerState2::Table>,
    pub desc: D3D11_RASTERIZER_DESC2,
    pub raster: Raster,
    pub scissor: bool,
}

state! { RasterState { face: ID3D11RasterizerState2 }, raster, [u32; 12] }

fn usual() -> D3D11_RASTERIZER_DESC2 {
    D3D11_RASTERIZER_DESC2 { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_BACK, DepthClipEnable: BOOL::TRUE, ..Default::default() }
}

fn key(d: &D3D11_RASTERIZER_DESC2) -> [u32; 12] {
    let flags = [d.FrontCounterClockwise, d.DepthClipEnable, d.ScissorEnable, d.MultisampleEnable, d.AntialiasedLineEnable].map(|b| b.0 as u32);
    [d.FillMode, d.CullMode, flags[0], d.DepthBias as u32, d.DepthBiasClamp.to_bits(), d.SlopeScaledDepthBias.to_bits(), flags[1], flags[2], flags[3], flags[4], d.ForcedSampleCount, d.ConservativeRaster]
}

/// The older descriptions in the newest one's words.
pub(crate) fn newest(d: &D3D11_RASTERIZER_DESC1) -> D3D11_RASTERIZER_DESC2 {
    D3D11_RASTERIZER_DESC2 {
        FillMode: d.FillMode,
        CullMode: d.CullMode,
        FrontCounterClockwise: d.FrontCounterClockwise,
        DepthBias: d.DepthBias,
        DepthBiasClamp: d.DepthBiasClamp,
        SlopeScaledDepthBias: d.SlopeScaledDepthBias,
        DepthClipEnable: d.DepthClipEnable,
        ScissorEnable: d.ScissorEnable,
        MultisampleEnable: d.MultisampleEnable,
        AntialiasedLineEnable: d.AntialiasedLineEnable,
        ForcedSampleCount: d.ForcedSampleCount,
        ..Default::default()
    }
}

pub(crate) fn newer(d: &D3D11_RASTERIZER_DESC) -> D3D11_RASTERIZER_DESC2 {
    newest(&D3D11_RASTERIZER_DESC1 {
        FillMode: d.FillMode,
        CullMode: d.CullMode,
        FrontCounterClockwise: d.FrontCounterClockwise,
        DepthBias: d.DepthBias,
        DepthBiasClamp: d.DepthBiasClamp,
        SlopeScaledDepthBias: d.SlopeScaledDepthBias,
        DepthClipEnable: d.DepthClipEnable,
        ScissorEnable: d.ScissorEnable,
        MultisampleEnable: d.MultisampleEnable,
        AntialiasedLineEnable: d.AntialiasedLineEnable,
        ..Default::default()
    })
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
        // Conservative rasterization is not to be had: CheckFeatureSupport says so.
        let ten = device.level >= D3D_FEATURE_LEVEL_10_0;
        if !ten && (!normal.DepthClipEnable.is() || normal.DepthBiasClamp != 0.0) {
            return Err(E_OUTOFMEMORY); // that is what it says
        }
        let forced = matches!(normal.ForcedSampleCount, 0 | 1) || matches!(normal.ForcedSampleCount, 4 | 8) && device.level >= D3D_FEATURE_LEVEL_11_0;
        let odd = !forced || normal.DepthBiasClamp.is_nan() || normal.SlopeScaledDepthBias.is_nan() || normal.ConservativeRaster != D3D11_CONSERVATIVE_RASTERIZATION_MODE_OFF;
        if odd || !matches!(normal.FillMode, D3D11_FILL_WIREFRAME | D3D11_FILL_SOLID) {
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
