//! First contents: where each byte of a program's goes. (Which descriptions
//! are taken, the programs below `win/tests/d3d/d3d11/objects` say.)

use super::{Desc, Texture, contents};
use crate::memory::Place;
use crate::tests::device;
use alloc::vec::Vec;
use opos_d3d_abi::Held;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::*;

/// Byte `n` of a program's data.
fn byte(n: usize) -> u8 {
    (n % 251) as u8
}

fn bytes(place: &Place) -> &[u8] {
    // SAFETY: memory of the test's own, which nobody writes to now.
    unsafe { core::slice::from_raw_parts(contents::pointer(place), place.buffer.size as usize) }
}

fn made(desc: impl Into<Desc>, data: &[D3D11_SUBRESOURCE_DATA]) -> Held<Texture> {
    // SAFETY: the tests' data are large enough.
    unsafe { Texture::create(&device(), desc.into(), data.as_ptr(), false) }.unwrap()
}

/// Rows further apart than they are long, of every mip and layer.
#[test]
fn a_staging_texture_has_its_contents() {
    const PITCH: usize = 32;
    let source: Vec<u8> = (0..PITCH * 3 * 4).map(byte).collect();
    let data: Vec<_> = (0..4).map(|i| D3D11_SUBRESOURCE_DATA { pSysMem: source[i * PITCH * 3..].as_ptr().cast(), SysMemPitch: PITCH as u32, SysMemSlicePitch: 0 }).collect();
    let desc = D3D11_TEXTURE2D_DESC { Width: 5, Height: 3, MipLevels: 2, ArraySize: 2, Format: DXGI_FORMAT_R8G8B8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ, ..Default::default() };
    let texture = made(desc, &data);
    let (linear, place) = (texture.linear.as_ref().unwrap(), texture.now().place.unwrap());
    for (i, rows) in linear.parts.iter().enumerate() {
        let (row, height) = if i % 2 == 0 { (20, 3) } else { (8, 1) };
        assert_eq!((rows.row, rows.slice), (row, row * height));
        for y in 0..height as usize {
            let at = rows.offset as usize + y * row as usize;
            let from = i * PITCH * 3 + y * PITCH;
            assert_eq!(bytes(&place)[at..at + row as usize], source[from..from + row as usize], "subresource {i}, row {y}");
        }
    }
}

/// Blocks have rows of their own, and slices their distance.
#[test]
fn a_volume_of_blocks_is_uploaded() {
    const ROW: usize = 24;
    const SLICE: usize = 100;
    let source: Vec<u8> = (0..SLICE * 3).map(byte).collect();
    let data = [D3D11_SUBRESOURCE_DATA { pSysMem: source.as_ptr().cast(), SysMemPitch: ROW as u32, SysMemSlicePitch: SLICE as u32 }];
    let desc = D3D11_TEXTURE3D_DESC { Width: 8, Height: 8, Depth: 3, MipLevels: 1, Format: DXGI_FORMAT_BC1_UNORM, Usage: D3D11_USAGE_IMMUTABLE, BindFlags: D3D11_BIND_SHADER_RESOURCE, ..Default::default() };
    let texture = made(desc, &data);
    let uploads = texture.child.device().uploads.lock();
    let (plane, subresource, rows) = uploads[0].parts[0];
    assert_eq!((uploads.len(), plane, subresource, rows.row, rows.slice), (1, 0, 0, 16, 32));
    for z in 0..3 {
        for y in 0..2 {
            let (at, from) = (rows.offset as usize + z * 32 + y * 16, z * SLICE + y * ROW);
            assert_eq!(bytes(&uploads[0].from)[at..at + 16], source[from..from + 16], "slice {z}, row {y}");
        }
    }
}

/// Depth and stencil lie in one texel, and go to two planes.
#[test]
fn depth_and_stencil_are_split() {
    for (format, texel, depth, stencil) in [(DXGI_FORMAT_D24_UNORM_S8_UINT, 4, 0x33_2211, 0x44), (DXGI_FORMAT_D32_FLOAT_S8X24_UINT, 8, 0x4433_2211, 0x55)] {
        let one = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88_u8];
        let source: Vec<u8> = one[..texel].iter().copied().cycle().take(texel * 6).collect();
        let data = [D3D11_SUBRESOURCE_DATA { pSysMem: source.as_ptr().cast(), SysMemPitch: texel as u32 * 3, SysMemSlicePitch: 0 }];
        let desc = D3D11_TEXTURE2D_DESC { Width: 3, Height: 2, MipLevels: 1, ArraySize: 1, Format: format, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: D3D11_BIND_DEPTH_STENCIL, ..Default::default() };
        let texture = made(desc, &data);
        let uploads = texture.child.device().uploads.lock();
        let [(0, 0, deep), (1, 0, low)] = uploads[0].parts[..] else { panic!("{:?}", uploads[0].parts) };
        assert_eq!((deep.row, low.row), (12, 3));
        let all = bytes(&uploads[0].from);
        for i in 0..6 {
            let at = deep.offset as usize + 4 * i;
            assert_eq!(u32::from_le_bytes(all[at..at + 4].try_into().unwrap()), depth, "{format}");
            assert_eq!(all[low.offset as usize + i], stencil, "{format}");
        }
    }
}
