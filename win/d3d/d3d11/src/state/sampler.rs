//! Sampler states.

use super::{State, compare, state};
use crate::child::{Child, put};
use crate::device::Device;
use opos_com::E_INVALIDARG;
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

fn key(d: &D3D11_SAMPLER_DESC) -> [u32; 13] {
    let border = d.BorderColor.map(f32::to_bits);
    [d.Filter, d.AddressU, d.AddressV, d.AddressW, d.MipLODBias.to_bits(), d.MaxAnisotropy, d.ComparisonFunc, border[0], border[1], border[2], border[3], d.MinLOD.to_bits(), d.MaxLOD.to_bits()]
}

fn wrap(mode: u32) -> Result<Wrap, i32> {
    use Wrap::*;
    [Repeat, Mirror, Clamp, Border, MirrorOnce].get(mode.wrapping_sub(1) as usize).copied().ok_or(E_INVALIDARG)
}

/// The filter's bits: 0 mip, 2 mag, 4 min are linear, 6 all three anisotropic,
/// 7 and 8 what is made of the texels (average, comparison, least, most).
const ANISOTROPIC: u32 = 0x40;
const REDUCTION: u32 = 0x180;
const COMPARISON: u32 = 0x80;

impl SamplerState {
    pub fn get(device: &Device, desc: &D3D11_SAMPLER_DESC) -> Result<Held<SamplerState>, i32> {
        let mut normal = *desc;
        let filter = desc.Filter;
        let anisotropic = filter & ANISOTROPIC != 0;
        let compares = filter & REDUCTION == COMPARISON;
        if filter & !(REDUCTION | 0x55) != 0 || anisotropic && filter & 0x15 != 0x15 {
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
