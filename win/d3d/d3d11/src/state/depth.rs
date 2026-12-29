//! Depth-stencil states.

use super::{State, compare, state};
use crate::child::{Child, put};
use crate::device::Device;
use opos_com::E_INVALIDARG;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{BOOL, Face, Held};
use opos_gputypes::{Depth, StencilFace, StencilOp};

pub struct DepthState {
    pub child: Child,
    face: Face<ID3D11DepthStencilState::Table>,
    /// Normalized.
    pub desc: D3D11_DEPTH_STENCIL_DESC,
    pub depth: Depth,
}

state! { DepthState { face: ID3D11DepthStencilState }, depth, [u32; 14] }

const KEEP: D3D11_DEPTH_STENCILOP_DESC = D3D11_DEPTH_STENCILOP_DESC { StencilFailOp: D3D11_STENCIL_OP_KEEP, StencilDepthFailOp: D3D11_STENCIL_OP_KEEP, StencilPassOp: D3D11_STENCIL_OP_KEEP, StencilFunc: D3D11_COMPARISON_ALWAYS };

fn usual() -> D3D11_DEPTH_STENCIL_DESC {
    D3D11_DEPTH_STENCIL_DESC { DepthEnable: BOOL::TRUE, DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ALL, DepthFunc: D3D11_COMPARISON_LESS, StencilReadMask: D3D11_DEFAULT_STENCIL_READ_MASK as u8, StencilWriteMask: D3D11_DEFAULT_STENCIL_WRITE_MASK as u8, FrontFace: KEEP, BackFace: KEEP, ..Default::default() }
}

fn key(d: &D3D11_DEPTH_STENCIL_DESC) -> [u32; 14] {
    let (f, b) = (&d.FrontFace, &d.BackFace);
    let depth = [d.DepthEnable.0 as u32, d.DepthWriteMask, d.DepthFunc];
    [
        depth[0], depth[1], depth[2], d.StencilEnable.0 as u32, d.StencilReadMask.into(), d.StencilWriteMask.into(),
        f.StencilFailOp, f.StencilDepthFailOp, f.StencilPassOp, f.StencilFunc,
        b.StencilFailOp, b.StencilDepthFailOp, b.StencilPassOp, b.StencilFunc,
    ]
}

fn operation(number: u32) -> Result<StencilOp, i32> {
    use StencilOp::*;
    [Keep, Zero, Replace, IncClamp, DecClamp, Invert, IncWrap, DecWrap].get(number.wrapping_sub(1) as usize).copied().ok_or(E_INVALIDARG)
}

fn side(d: &D3D11_DEPTH_STENCILOP_DESC) -> Result<StencilFace, i32> {
    Ok(StencilFace { fail: operation(d.StencilFailOp)?, depth_fail: operation(d.StencilDepthFailOp)?, pass: operation(d.StencilPassOp)?, test: compare(d.StencilFunc)? })
}

impl DepthState {
    pub fn get(device: &Device, desc: &D3D11_DEPTH_STENCIL_DESC) -> Result<Held<DepthState>, i32> {
        let (tests, stencil) = (desc.DepthEnable.is(), desc.StencilEnable.is());
        // Even where it is not used.
        if desc.DepthWriteMask > D3D11_DEPTH_WRITE_MASK_ALL {
            return Err(E_INVALIDARG);
        }
        let mut normal = D3D11_DEPTH_STENCIL_DESC { DepthEnable: tests.into(), StencilEnable: stencil.into(), ..*desc };
        if !tests {
            (normal.DepthWriteMask, normal.DepthFunc) = (D3D11_DEPTH_WRITE_MASK_ALL, D3D11_COMPARISON_LESS);
        }
        if !stencil {
            let usual = usual();
            (normal.StencilReadMask, normal.StencilWriteMask) = (usual.StencilReadMask, usual.StencilWriteMask);
            (normal.FrontFace, normal.BackFace) = (KEEP, KEEP);
        }
        let function = compare(normal.DepthFunc)?;
        let depth = Depth {
            test: tests.then_some(function),
            write: tests && normal.DepthWriteMask == D3D11_DEPTH_WRITE_MASK_ALL,
            stencil,
            read_mask: normal.StencilReadMask,
            write_mask: normal.StencilWriteMask,
            front: side(&normal.FrontFace)?,
            back: side(&normal.BackFace)?,
        };
        let make = || Held::new(|at| DepthState { child: Child::new(device), face: Face::new(&TABLE, at), desc: normal, depth });
        DepthState::cache(&device.states).get(&key(&normal), make)
    }
}

impl ID3D11DepthStencilState::Methods for DepthState {
    unsafe fn GetDesc(&self, desc: *mut D3D11_DEPTH_STENCIL_DESC) {
        // SAFETY: the program's pointer.
        unsafe { put(desc, self.desc) };
    }
}
