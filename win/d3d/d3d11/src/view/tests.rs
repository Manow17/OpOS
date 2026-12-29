//! What the checks take can be made: each format's textures for each use, and
//! each view of them.

use super::{AccessView, DepthView, Look, RenderView, ShaderView};
use crate::device::Device;
use crate::resource::{Resource, Texture};
use crate::tests::device;
use core::ptr::null;
use opos_d3d_abi::common::*;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::*;
use opos_d3d_common::Gpu;
use opos_gputypes::usage;

/// More than Direct3D 11's formats.
const FORMATS: core::ops::Range<u32> = 0..120;

fn views(device: &Device, texture: &Resource, format: u32, samples: u32) -> u32 {
    let mut made = 0;
    let look = |look: Look, attachment: bool| {
        assert!(matches!(look, Look::Texture { mips: 1, layers: 1, .. }), "{look:?}");
        assert_eq!(look.attachment(texture).is_some(), attachment);
    };
    let many = u32::from(samples > 1);
    let shader = D3D11_SHADER_RESOURCE_VIEW_DESC1 { Format: format, ViewDimension: [D3D_SRV_DIMENSION_TEXTURE2D, D3D_SRV_DIMENSION_TEXTURE2DMS][many as usize], ..one_mip() };
    if let Ok(view) = ShaderView::create(device, texture, Some(shader)) {
        view.bytes().unwrap_or_else(|e| panic!("format {format} for shaders: {e:?}"));
        look(view.look, true);
        made += 1;
    }
    let target = D3D11_RENDER_TARGET_VIEW_DESC1 { Format: format, ViewDimension: [D3D11_RTV_DIMENSION_TEXTURE2D, D3D11_RTV_DIMENSION_TEXTURE2DMS][many as usize], ..Default::default() };
    if let Ok(view) = RenderView::create(device, texture, Some(target)) {
        look(view.look, true);
        made += 1;
    }
    let access = D3D11_UNORDERED_ACCESS_VIEW_DESC1 { Format: format, ViewDimension: D3D11_UAV_DIMENSION_TEXTURE2D, ..Default::default() };
    if let Ok(view) = AccessView::create(device, texture, Some(access)) {
        view.bytes().unwrap_or_else(|e| panic!("format {format} for storage: {e:?}"));
        made += 1;
    }
    let depth = D3D11_DEPTH_STENCIL_VIEW_DESC { Format: format, ViewDimension: [D3D11_DSV_DIMENSION_TEXTURE2D, D3D11_DSV_DIMENSION_TEXTURE2DMS][many as usize], ..Default::default() };
    if let Ok(view) = DepthView::create(device, texture, Some(depth)) {
        look(view.look, true);
        made += 1;
    }
    made
}

/// A shader's view of the first mip.
fn one_mip() -> D3D11_SHADER_RESOURCE_VIEW_DESC1 {
    let mut desc = D3D11_SHADER_RESOURCE_VIEW_DESC1::default();
    desc.u.Texture2D.MipLevels = 1;
    desc
}

#[test]
fn all_that_is_taken_can_be_made() {
    let device = device();
    let (mut textures, mut made) = (0, 0);
    for format in FORMATS {
        for samples in [1, 2, 4, 8] {
            for bind in (0..16).map(|b| (b & 1) << 3 | (b & 2) << 4 | (b & 4) << 4 | (b & 8) << 4) {
                let desc = D3D11_TEXTURE2D_DESC { Width: 16, Height: 16, MipLevels: 1, ArraySize: 1, Format: format, SampleDesc: DXGI_SAMPLE_DESC { Count: samples, Quality: 0 }, BindFlags: bind, ..Default::default() };
                // SAFETY: no contents.
                let texture = match unsafe { Texture::create(&device, desc.into(), null(), false) } {
                    Ok(texture) => Resource::Texture(texture),
                    Err(opos_com::E_INVALIDARG) => continue,
                    Err(code) => panic!("format {format}, {samples} samples, bind {bind:x}: {code:x}"),
                };
                textures += 1;
                let seen: u32 = FORMATS.map(|view| views(&device, &texture, view, samples)).sum();
                // (Storage in sRGB is taken, as Microsoft does, and has no view.)
                let srgb = matches!(format, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB) && bind == D3D11_BIND_UNORDERED_ACCESS;
                assert!(seen != 0 || bind == 0 || srgb, "format {format}, {samples} samples, bind {bind:x}: nobody can use it");
                made += seen;
            }
        }
    }
    assert!(textures > 500 && made > 1000, "{textures} textures, {made} views");
}

/// `CheckFormatSupport` and the checks say the same of a target.
#[test]
fn what_is_said_is_so() {
    let device = device();
    let gpu: &Gpu = &device.gpu;
    for format in FORMATS {
        let says = device.format(format)[0];
        for (bit, one) in [(D3D11_FORMAT_SUPPORT_RENDER_TARGET, usage::TARGET), (D3D11_FORMAT_SUPPORT_DEPTH_STENCIL, usage::DEPTH), (D3D11_FORMAT_SUPPORT_TYPED_UNORDERED_ACCESS_VIEW, usage::STORAGE)] {
            assert_eq!(says & bit != 0, gpu.formats().uses(format) & one != 0, "format {format}, {bit:x}");
        }
    }
}
