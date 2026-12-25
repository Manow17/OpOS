//! Input layouts.

use crate::child::{Child, Class, child, same};
use crate::device::Device;
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held};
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

impl InputLayout {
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
