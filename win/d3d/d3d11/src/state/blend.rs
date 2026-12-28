//! Blend states.

use super::{State, state};
use crate::child::{Child, put};
use crate::device::Device;
use opos_com::E_INVALIDARG;
use opos_d3d_abi::common::*;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{BOOL, Face, Held};
use opos_gputypes::{Blend, BlendOp, Factor};

pub struct BlendState {
    pub child: Child,
    face: Face<ID3D11BlendState1::Table>,
    /// Normalized.
    pub desc: D3D11_BLEND_DESC1,
    /// Of each target: all alike without IndependentBlendEnable.
    pub targets: [TargetBlend; 8],
    pub alpha_to_coverage: bool,
}

/// `opos_gputypes::Target` without the format, which the view has.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TargetBlend {
    pub blend: Option<Blend>,
    pub logic: Option<u8>,
    pub mask: u8,
}

/// The write mask of four channels.
const ALL: u8 = D3D11_COLOR_WRITE_ENABLE_ALL as u8;

state! { BlendState { face: ID3D11BlendState1 }, blend, [u32; 82] }

fn usual() -> D3D11_BLEND_DESC1 {
    let target = D3D11_RENDER_TARGET_BLEND_DESC1 { RenderTargetWriteMask: ALL, ..Default::default() };
    D3D11_BLEND_DESC1 { RenderTarget: [normal(&target); 8], ..Default::default() }
}

fn key(d: &D3D11_BLEND_DESC1) -> [u32; 82] {
    let mut key = [0; 82];
    (key[0], key[1]) = (d.AlphaToCoverageEnable.0 as u32, d.IndependentBlendEnable.0 as u32);
    for (to, t) in key[2..].as_chunks_mut().0.iter_mut().zip(&d.RenderTarget) {
        *to = [t.BlendEnable.0 as u32, t.LogicOpEnable.0 as u32, t.SrcBlend, t.DestBlend, t.BlendOp, t.SrcBlendAlpha, t.DestBlendAlpha, t.BlendOpAlpha, t.LogicOp, t.RenderTargetWriteMask.into()];
    }
    key
}

/// D3D11_BLEND; `alpha`: for the fourth channel, which has no colours.
fn factor(number: u32, alpha: bool) -> Result<Factor, i32> {
    use Factor::*;
    Ok(match number {
        D3D11_BLEND_ZERO => Zero,
        D3D11_BLEND_ONE => One,
        D3D11_BLEND_SRC_ALPHA => SrcAlpha,
        D3D11_BLEND_INV_SRC_ALPHA => InvSrcAlpha,
        D3D11_BLEND_DEST_ALPHA => DstAlpha,
        D3D11_BLEND_INV_DEST_ALPHA => InvDstAlpha,
        D3D11_BLEND_SRC_ALPHA_SAT => SrcAlphaSat,
        D3D11_BLEND_BLEND_FACTOR => Constant,
        D3D11_BLEND_INV_BLEND_FACTOR => InvConstant,
        D3D11_BLEND_SRC1_ALPHA => Src1Alpha,
        D3D11_BLEND_INV_SRC1_ALPHA => InvSrc1Alpha,
        _ if alpha => return Err(E_INVALIDARG),
        D3D11_BLEND_SRC_COLOR => Src,
        D3D11_BLEND_INV_SRC_COLOR => InvSrc,
        D3D11_BLEND_DEST_COLOR => Dst,
        D3D11_BLEND_INV_DEST_COLOR => InvDst,
        D3D11_BLEND_SRC1_COLOR => Src1,
        D3D11_BLEND_INV_SRC1_COLOR => InvSrc1,
        _ => return Err(E_INVALIDARG),
    })
}

fn operation(number: u32) -> Result<BlendOp, i32> {
    use BlendOp::*;
    [Add, Sub, RevSub, Min, Max].get(number.wrapping_sub(1) as usize).copied().ok_or(E_INVALIDARG)
}

impl TargetBlend {
    /// Whether it takes a second colour from the shader.
    fn dual(&self) -> bool {
        use Factor::*;
        self.blend.is_some_and(|b| [b.src, b.dst, b.src_alpha, b.dst_alpha].iter().any(|f| matches!(f, Src1 | InvSrc1 | Src1Alpha | InvSrc1Alpha)))
    }
}

fn target(t: &D3D11_RENDER_TARGET_BLEND_DESC1) -> Result<TargetBlend, i32> {
    if t.RenderTargetWriteMask & !ALL != 0 || t.LogicOpEnable.is() && t.LogicOp > D3D11_LOGIC_OP_OR_INVERTED {
        return Err(E_INVALIDARG);
    }
    let blend = t.BlendEnable.is().then(|| {
        Ok::<_, i32>(Blend {
            src: factor(t.SrcBlend, false)?,
            dst: factor(t.DestBlend, false)?,
            op: operation(t.BlendOp)?,
            src_alpha: factor(t.SrcBlendAlpha, true)?,
            dst_alpha: factor(t.DestBlendAlpha, true)?,
            op_alpha: operation(t.BlendOpAlpha)?,
        })
    });
    let logic = t.LogicOpEnable.is().then_some(t.LogicOp as u8);
    Ok(TargetBlend { blend: blend.transpose()?, logic, mask: t.RenderTargetWriteMask })
}

/// Whether a level below 10_0 can say it: every target blends alike, and the
/// shader gives one colour. (Of the fourth channel nobody looks.)
fn lower(level: u32, targets: &[TargetBlend; 8], coverage: bool) -> bool {
    use Factor::*;
    let alike = |t: &TargetBlend| t.blend == targets[0].blend && (level >= D3D_FEATURE_LEVEL_9_3 || t.mask == targets[0].mask);
    let second = |f: Factor| matches!(f, Src1 | InvSrc1 | Src1Alpha | InvSrc1Alpha);
    !coverage && targets.iter().all(alike) && targets[0].blend.is_none_or(|b| !second(b.src) && !second(b.dst) && b.dst != SrcAlphaSat)
}

/// The defaults of what is switched off.
fn normal(t: &D3D11_RENDER_TARGET_BLEND_DESC1) -> D3D11_RENDER_TARGET_BLEND_DESC1 {
    let mut out = D3D11_RENDER_TARGET_BLEND_DESC1 {
        SrcBlend: D3D11_BLEND_ONE,
        DestBlend: D3D11_BLEND_ZERO,
        BlendOp: D3D11_BLEND_OP_ADD,
        SrcBlendAlpha: D3D11_BLEND_ONE,
        DestBlendAlpha: D3D11_BLEND_ZERO,
        BlendOpAlpha: D3D11_BLEND_OP_ADD,
        LogicOp: D3D11_LOGIC_OP_NOOP,
        RenderTargetWriteMask: t.RenderTargetWriteMask,
        ..Default::default()
    };
    if t.BlendEnable.is() {
        out = D3D11_RENDER_TARGET_BLEND_DESC1 { BlendEnable: BOOL::TRUE, LogicOpEnable: BOOL::FALSE, LogicOp: D3D11_LOGIC_OP_NOOP, ..*t };
    } else if t.LogicOpEnable.is() {
        (out.LogicOpEnable, out.LogicOp) = (BOOL::TRUE, t.LogicOp);
    }
    out
}

/// The older description in the newer one's words.
pub(crate) fn newer(desc: &D3D11_BLEND_DESC) -> D3D11_BLEND_DESC1 {
    let target = |t: &D3D11_RENDER_TARGET_BLEND_DESC| D3D11_RENDER_TARGET_BLEND_DESC1 {
        BlendEnable: t.BlendEnable,
        SrcBlend: t.SrcBlend,
        DestBlend: t.DestBlend,
        BlendOp: t.BlendOp,
        SrcBlendAlpha: t.SrcBlendAlpha,
        DestBlendAlpha: t.DestBlendAlpha,
        BlendOpAlpha: t.BlendOpAlpha,
        RenderTargetWriteMask: t.RenderTargetWriteMask,
        ..Default::default()
    };
    D3D11_BLEND_DESC1 { AlphaToCoverageEnable: desc.AlphaToCoverageEnable, IndependentBlendEnable: desc.IndependentBlendEnable, RenderTarget: desc.RenderTarget.each_ref().map(target) }
}

impl BlendState {
    pub fn get(device: &Device, desc: &D3D11_BLEND_DESC1) -> Result<Held<BlendState>, i32> {
        let independent = desc.IndependentBlendEnable.is();
        let seen = |i: usize| &desc.RenderTarget[if independent { i } else { 0 }];
        // Logic is for all targets alike, and in place of blending.
        if (0..8).map(seen).any(|t| t.LogicOpEnable.is() && (independent || t.BlendEnable.is())) {
            return Err(E_INVALIDARG);
        }
        let normal = D3D11_BLEND_DESC1 {
            AlphaToCoverageEnable: desc.AlphaToCoverageEnable.is().into(),
            IndependentBlendEnable: independent.into(),
            RenderTarget: core::array::from_fn(|i| normal(seen(i))),
        };
        let mut targets = [TargetBlend { blend: None, logic: None, mask: 0 }; 8];
        for (to, from) in targets.iter_mut().zip(&normal.RenderTarget) {
            *to = target(from)?;
        }
        // The second colour is there for the first target alone.
        if independent && targets[1..].iter().any(TargetBlend::dual) {
            return Err(E_INVALIDARG);
        }
        if device.level < D3D_FEATURE_LEVEL_10_0 && !lower(device.level, &targets, normal.AlphaToCoverageEnable.is()) {
            return Err(E_INVALIDARG);
        }
        let make = || {
            Held::new(|at| BlendState { child: Child::new(device), face: Face::new(&TABLE, at), desc: normal, targets, alpha_to_coverage: normal.AlphaToCoverageEnable.is() })
        };
        BlendState::cache(&device.states).get(&key(&normal), make)
    }
}

impl ID3D11BlendState::Methods for BlendState {
    unsafe fn GetDesc(&self, desc: *mut D3D11_BLEND_DESC) {
        let old = |t: &D3D11_RENDER_TARGET_BLEND_DESC1| D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: t.BlendEnable,
            SrcBlend: t.SrcBlend,
            DestBlend: t.DestBlend,
            BlendOp: t.BlendOp,
            SrcBlendAlpha: t.SrcBlendAlpha,
            DestBlendAlpha: t.DestBlendAlpha,
            BlendOpAlpha: t.BlendOpAlpha,
            RenderTargetWriteMask: t.RenderTargetWriteMask,
        };
        let d = &self.desc;
        // SAFETY: the program's pointer.
        unsafe { put(desc, D3D11_BLEND_DESC { AlphaToCoverageEnable: d.AlphaToCoverageEnable, IndependentBlendEnable: d.IndependentBlendEnable, RenderTarget: d.RenderTarget.each_ref().map(old) }) };
    }
}

impl ID3D11BlendState1::Methods for BlendState {
    unsafe fn GetDesc1(&self, desc: *mut D3D11_BLEND_DESC1) {
        // SAFETY: the program's pointer.
        unsafe { put(desc, self.desc) };
    }
}
