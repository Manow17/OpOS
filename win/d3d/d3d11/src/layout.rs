//! Input layouts. What is refused was measured with WARP:
//! `win/tests/d3d/d3d11/objects/shaders.cpp`.

use crate::child::{Child, Class, child, same};
#[cfg(test)]
mod tests;

use crate::device::Device;
use crate::shader;
use alloc::vec::Vec;
use core::ffi::{CStr, c_void};
use opos_com::E_INVALIDARG;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held};
use opos_d3d_common::{format, shape};
use opos_dxcontainer::{Signature, SystemName};
use opos_gputypes::Element;

pub struct InputLayout {
    pub child: Child,
    face: Face<ID3D11InputLayout::Table>,
    /// Those the signature reads: `input` is the register of its semantic,
    /// which every vertex shader with this signature reads there.
    pub elements: Vec<Element>,
    /// Which input slots they are in, one bit each.
    pub slots: u32,
}

static TABLE: ID3D11InputLayout::Table = ID3D11InputLayout::Of::<InputLayout>::TABLE;

/// Elements of a layout.
const MOST: u32 = 32;

/// What a program says of an element, with its place counted.
struct Said<'a> {
    name: &'a str,
    index: u32,
    element: Element,
}

/// # Safety
/// The elements' names are null or strings that end.
unsafe fn said<'a>(elements: &[D3D11_INPUT_ELEMENT_DESC], device: &Device) -> Option<Vec<Said<'a>>> {
    // Where the last element of each slot ends, and how the slot advances.
    let mut ends = [0u32; D3D11_IA_VERTEX_INPUT_RESOURCE_SLOT_COUNT as usize];
    let mut classes = [None; D3D11_IA_VERTEX_INPUT_RESOURCE_SLOT_COUNT as usize];
    let mut all: Vec<Said<'a>> = Vec::new();
    for e in elements {
        if e.SemanticName.is_null() {
            return None;
        }
        // SAFETY: the caller's word.
        let name = unsafe { CStr::from_ptr(e.SemanticName.cast()) }.to_str().ok()?;
        let slot = e.InputSlot as usize;
        let (class, end) = (classes.get_mut(slot)?, &mut ends[slot]);
        let vertex = e.InputSlotClass == D3D11_INPUT_PER_VERTEX_DATA;
        let read = device.format(e.Format)[0] & D3D11_FORMAT_SUPPORT_IA_VERTEX_BUFFER != 0;
        if !read || e.InputSlotClass > D3D11_INPUT_PER_INSTANCE_DATA || vertex && e.InstanceDataStepRate != 0 || class.is_some_and(|c| c != e.InputSlotClass) {
            return None;
        }
        *class = Some(e.InputSlotClass);
        let bytes = shape(e.Format)?.bytes;
        let align = bytes.min(4);
        let offset = if e.AlignedByteOffset == D3D11_APPEND_ALIGNED_ELEMENT { end.next_multiple_of(align) } else { e.AlignedByteOffset };
        if !offset.is_multiple_of(align) || all.iter().any(|a| a.index == e.SemanticIndex && a.name.eq_ignore_ascii_case(name)) {
            return None;
        }
        *end = offset.wrapping_add(bytes);
        // One that never steps is there for all instances.
        let instances = if vertex { 0 } else if e.InstanceDataStepRate == 0 { u32::MAX } else { e.InstanceDataStepRate };
        all.push(Said { name, index: e.SemanticIndex, element: Element { slot: e.InputSlot, format: format(e.Format)?, offset, instances, input: 0 } });
    }
    Some(all)
}

/// The elements that the signature reads. None: it reads one that is not there.
fn read(said: &[Said], signature: &Signature) -> Option<Vec<Element>> {
    // Those that the input assembler makes itself.
    let own = |system| matches!(system, SystemName::VertexId | SystemName::InstanceId);
    let find = |name: &str, index| said.iter().find(|s| s.index == index && s.name.eq_ignore_ascii_case(name));
    signature.iter().filter(|input| !own(input.system())).map(|input| Some(Element { input: input.register, ..find(input.name, input.index)?.element })).collect()
}

impl InputLayout {
    /// Checks the elements against the vertex shader's signature.
    ///
    /// # Safety
    /// `elements` is null or `count` of them, whose names are null or end.
    pub unsafe fn create(device: &Device, elements: *const D3D11_INPUT_ELEMENT_DESC, count: u32, code: &[u8]) -> Result<Held<InputLayout>, i32> {
        if elements.is_null() || !(1..=MOST).contains(&count) {
            return Err(E_INVALIDARG);
        }
        // SAFETY: the caller's word; they need not lie on whole words.
        let elements: Vec<_> = (0..count as usize).map(|i| unsafe { elements.add(i).read_unaligned() }).collect();
        // SAFETY: the caller's word.
        let said = unsafe { said(&elements, device) }.ok_or(E_INVALIDARG)?;
        let container = shader::container(code)?;
        // The signature may come alone.
        let vertex = container.tokens().is_none_or(|tokens| tokens.get(2..4) == Some(&[1, 0]));
        let signature = container.inputs().ok().filter(|_| vertex).ok_or(E_INVALIDARG)?;
        Ok(InputLayout::new(device, read(&said, &signature).ok_or(E_INVALIDARG)?))
    }

    /// Of elements that were checked.
    pub fn new(device: &Device, elements: Vec<Element>) -> Held<InputLayout> {
        let slots = elements.iter().fold(0, |all, e| all | 1 << e.slot);
        Held::new(|at| InputLayout { child: Child::new(device), face: Face::new(&TABLE, at), elements, slots })
    }
}

child! { InputLayout { face: ID3D11InputLayout } }
impl ID3D11InputLayout::Methods for InputLayout {}
impl Class for InputLayout {
    fn is(table: *const c_void) -> bool {
        same(table, &TABLE)
    }
}
