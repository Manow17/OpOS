use super::InputLayout;
use crate::tests::device;
use alloc::vec::Vec;
use opos_com::E_INVALIDARG;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::*;
use opos_dxcontainer::{Component, Element, Form, MinPrecision, Part, names, write, write_signature};
use opos_gputypes::Format;

/// SV_VertexID's number.
const VERTEX_ID: u32 = 6;

/// A container with nothing but a vertex shader's inputs.
fn signature() -> Vec<u8> {
    let input = |name, index, register, system| Element { name, index, system, component: Component::F32, register, mask: 15, used: 15, stream: 0, precision: MinPrecision::Full };
    let data = write_signature(Form::Plain, &[input("POSITION", 0, 0, 0), input("SV_VertexID", 0, 1, VERTEX_ID), input("UV", 2, 2, 0)]);
    write(&[Part { name: names::ISGN, data: &data }])
}

fn element(name: &core::ffi::CStr, index: u32, format: u32, slot: u32) -> D3D11_INPUT_ELEMENT_DESC {
    D3D11_INPUT_ELEMENT_DESC { SemanticName: name.as_ptr().cast(), SemanticIndex: index, Format: format, InputSlot: slot, AlignedByteOffset: D3D11_APPEND_ALIGNED_ELEMENT, ..Default::default() }
}

/// Offsets that the program leaves to us, and only what the shader reads.
#[test]
fn elements_find_their_registers() {
    let mut step = element(c"uv", 2, DXGI_FORMAT_R32_FLOAT, 1);
    (step.InputSlotClass, step.InstanceDataStepRate) = (D3D11_INPUT_PER_INSTANCE_DATA, 3);
    let elements = [element(c"UNUSED", 0, DXGI_FORMAT_R8_UNORM, 0), element(c"Position", 0, DXGI_FORMAT_R16G16_FLOAT, 0), step];
    let make = |elements: &[D3D11_INPUT_ELEMENT_DESC], code: &[u8]| {
        // SAFETY: names that end.
        unsafe { InputLayout::create(&device(), elements.as_ptr(), elements.len() as u32, code) }
    };
    let code = signature();
    let layout = make(&elements, &code).unwrap();
    let read: Vec<_> = layout.elements.iter().map(|e| (e.input, e.slot, e.format, e.offset, e.instances)).collect();
    assert_eq!(read, [(0, 0, Format::Rg16Float, 4, 0), (2, 1, Format::R32Float, 0, 3)]);

    assert_eq!(make(&elements[..2], &code).err(), Some(E_INVALIDARG), "UV2 is not there");
    let mut other = code.clone();
    other[40] ^= 1;
    assert_eq!(make(&elements, &other).err(), Some(E_INVALIDARG), "the sum does not hold");
}
