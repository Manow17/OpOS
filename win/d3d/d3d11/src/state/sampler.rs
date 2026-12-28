//! Sampler states.

use super::{State, compare, state};
use crate::child::{Child, put};
use crate::device::Device;
use opos_com::E_INVALIDARG;
use opos_d3d_abi::common::*;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held};
use opos_gputypes::{Error, Filter, SAMPLER_BYTES, SamplerDesc, Wrap};

pub struct SamplerState {
    pub child: Child,
    face: Face<ID3D11SamplerState::Table>,
    /// Normalized.
    pub desc: D3D11_SAMPLER_DESC,
    pub sampler: SamplerDesc,
}

state! { SamplerState { face: ID3D11SamplerState }, sampler, [u32; 13] }

fn usual() -> D3D11_SAMPLER_DESC {
    let clamp = D3D11_TEXTURE_ADDRESS_CLAMP;
    D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: clamp, AddressV: clamp, AddressW: clamp, ComparisonFunc: D3D11_COMPARISON_NEVER, MinLOD: f32::MIN, MaxLOD: f32::MAX, ..Default::default() }
}

fn key(d: &D3D11_SAMPLER_DESC) -> [u32; 13] {
    let border = d.BorderColor.map(f32::to_bits);
    [d.Filter, d.AddressU, d.AddressV, d.AddressW, d.MipLODBias.to_bits(), d.MaxAnisotropy, d.ComparisonFunc, border[0], border[1], border[2], border[3], d.MinLOD.to_bits(), d.MaxLOD.to_bits()]
}

fn wrap(mode: u32) -> Result<Wrap, i32> {
    use Wrap::*;
    [Repeat, Mirror, Clamp, Border, MirrorOnce].get(mode.wrapping_sub(1) as usize).copied().ok_or(E_INVALIDARG)
}

/// The filter's bits: 0 mip, 2 mag, 4 min are linear, 6 all three anisotropic,
/// 7 a comparison. (Least and most, bit 8, are not to be had: CheckFeatureSupport
/// says so.)
const ANISOTROPIC: u32 = 0x40;
const COMPARISON: u32 = 0x80;

/// Whether a number has nothing behind its point. Large ones have no room for it.
fn whole(number: f32) -> bool {
    const LARGE: f32 = (1 << 23) as f32;
    number.abs() >= LARGE || number as i32 as f32 == number
}

/// What the levels below 10_0 have no words for.
fn lower(level: u32, d: &D3D11_SAMPLER_DESC) -> bool {
    let modes = [d.AddressU, d.AddressV, d.AddressW];
    let border = modes.contains(&D3D11_TEXTURE_ADDRESS_BORDER);
    level >= D3D_FEATURE_LEVEL_10_0
        || (d.Filter & COMPARISON == 0 || d.ComparisonFunc == D3D11_COMPARISON_LESS_EQUAL)
            && d.MaxLOD == f32::MAX
            && whole(d.MinLOD)
            && (!border || level >= D3D_FEATURE_LEVEL_9_3 && d.BorderColor.iter().all(|c| (0.0..=1.0).contains(c)))
            && (level >= D3D_FEATURE_LEVEL_9_2 || !modes.contains(&D3D11_TEXTURE_ADDRESS_MIRROR_ONCE) && (d.Filter & ANISOTROPIC == 0 || d.MaxAnisotropy <= 2))
}

impl SamplerState {
    pub fn get(device: &Device, desc: &D3D11_SAMPLER_DESC) -> Result<Held<SamplerState>, i32> {
        let mut normal = *desc;
        let filter = desc.Filter;
        let anisotropic = filter & ANISOTROPIC != 0;
        let compares = filter & COMPARISON != 0;
        let bias = -16.0..=15.99;
        if filter & !(COMPARISON | 0x55) != 0 || anisotropic && filter & 0x15 != 0x15 || desc.MaxAnisotropy > D3D11_MAX_MAXANISOTROPY || !bias.contains(&desc.MipLODBias) || desc.MinLOD.is_nan() || desc.MaxLOD.is_nan() {
            return Err(E_INVALIDARG);
        }
        if !lower(device.level, desc) {
            return Err(E_INVALIDARG);
        }
        let modes = [desc.AddressU, desc.AddressV, desc.AddressW];
        let wraps = [wrap(modes[0])?, wrap(modes[1])?, wrap(modes[2])?];
        if !modes.contains(&D3D11_TEXTURE_ADDRESS_BORDER) {
            normal.BorderColor = [0.0; 4];
        }
        if !compares {
            normal.ComparisonFunc = D3D11_COMPARISON_NEVER;
        }
        if !anisotropic {
            normal.MaxAnisotropy = 0;
        }
        let linear = |bit: u32| if filter & bit != 0 { Filter::Linear } else { Filter::Point };
        let sampler = SamplerDesc {
            min: linear(0x10),
            mag: linear(4),
            mip: linear(1),
            anisotropy: if anisotropic { normal.MaxAnisotropy.max(1) } else { 1 },
            wrap: wraps,
            bias: normal.MipLODBias,
            min_lod: normal.MinLOD,
            max_lod: normal.MaxLOD,
            compare: if compares { Some(compare(normal.ComparisonFunc)?) } else { None },
            border: normal.BorderColor,
        };
        let make = || Held::new(|at| SamplerState { child: Child::new(device), face: Face::new(&TABLE, at), desc: normal, sampler });
        SamplerState::cache(&device.states).get(&key(&normal), make)
    }

    /// Its bytes for the heap.
    pub fn bytes(&self) -> Result<[u8; SAMPLER_BYTES], Error> {
        self.child.device().gpu.device.pack_sampler(&self.sampler)
    }
}

impl ID3D11SamplerState::Methods for SamplerState {
    unsafe fn GetDesc(&self, desc: *mut D3D11_SAMPLER_DESC) {
        // SAFETY: the program's pointer.
        unsafe { put(desc, self.desc) };
    }
}
