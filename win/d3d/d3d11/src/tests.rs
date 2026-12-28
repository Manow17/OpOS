//! What the tests share, and those of the crate as a whole.

use crate::child::release;
use crate::device::Device;
use crate::memory::Place;
use crate::resource::{Buffer, Resource};
use crate::state::SamplerState;
use alloc::sync::Arc;
use opos_d3d_abi::common::D3D_FEATURE_LEVEL_11_1;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Held, IID_IUNKNOWN};
use opos_d3d_common::Gpu;
use opos_d3d_dxgi::default_adapter;
use std::vec::Vec;

/// The host's software adapter.
const SOFTWARE: u32 = 1;

pub fn device() -> Held<Device> {
    Device::new(default_adapter(true).unwrap(), Gpu::over(opos_gpu::Device::open(SOFTWARE).unwrap()).unwrap(), D3D_FEATURE_LEVEL_11_1, 0)
}

pub fn buffer(device: &Device, size: u32) -> Held<Buffer> {
    let place: Place = device.memory.buffer(size.into(), true).unwrap();
    Buffer::new(device, &D3D11_BUFFER_DESC { ByteWidth: size, BindFlags: D3D11_BIND_VERTEX_BUFFER, ..Default::default() }, place)
}

fn sampler(bias: f32) -> D3D11_SAMPLER_DESC {
    let clamp = D3D11_TEXTURE_ADDRESS_CLAMP;
    D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: clamp, AddressV: clamp, AddressW: clamp, MipLODBias: bias, MaxLOD: 1.0, ..Default::default() }
}

/// The device holds its context and the context the device: the program's last
/// count ends both, however late a child is given back.
#[test]
fn device_and_context_end_together() {
    let held = device();
    let gpu = Arc::downgrade(&held.gpu);
    let program = held.give(&IID_IUNKNOWN).unwrap();
    let child = buffer(&held, 16);
    let theirs = child.give(&ID3D11Buffer::IIDS[0]).unwrap();
    drop((held, child));
    // SAFETY: counts that `give` gave.
    unsafe {
        release(program);
        assert!(gpu.upgrade().is_some(), "the buffer counts on its device");
        assert!(matches!(Resource::of(theirs), Some(Resource::Buffer(b)) if b.child.device().context().is_some()));
        release(theirs);
    }
    assert!(gpu.upgrade().is_none());
}

/// Equal states are one object for as long as it lives, also while threads
/// make and drop them.
#[test]
fn equal_states_are_one() {
    let device = device();
    let one = SamplerState::get(&device, &sampler(0.0)).unwrap();
    // The comparison is not used by this filter.
    let same = SamplerState::get(&device, &D3D11_SAMPLER_DESC { ComparisonFunc: D3D11_COMPARISON_LESS, ..sampler(0.0) }).unwrap();
    let other = SamplerState::get(&device, &sampler(1.0)).unwrap();
    assert!(core::ptr::eq(&*one, &*same) && !core::ptr::eq(&*one, &*other));
    drop((one, same, other));

    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                for i in 0..2000 {
                    let state = SamplerState::get(&device, &sampler((i % 3) as f32)).unwrap();
                    assert_eq!(state.desc.MipLODBias, (i % 3) as f32);
                }
            });
        }
    });
}

/// 4095 different ones beside the usual one; an equal one still comes, and one
/// that goes makes room.
#[test]
fn states_have_a_limit() {
    let device = device();
    let make = |i: usize| SamplerState::get(&device, &sampler(i as f32 / 512.0));
    let mut all: Vec<_> = (0..4095).map(|i| make(i).unwrap()).collect();
    assert_eq!(make(4095).err(), Some(D3D11_ERROR_TOO_MANY_UNIQUE_STATE_OBJECTS));
    assert!(core::ptr::eq(&*make(7).unwrap(), &*all[7]));
    all.pop();
    assert!(make(4095).is_ok());
}
