//! Class linkage: which classes stand behind a shader's interfaces.

use crate::child::{Child, Class, child, same};
use crate::device::Device;
use core::ffi::c_void;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held};

pub struct Linkage {
    pub child: Child,
    face: Face<ID3D11ClassLinkage::Table>,
}

static TABLE: ID3D11ClassLinkage::Table = ID3D11ClassLinkage::Of::<Linkage>::TABLE;

impl Linkage {
    pub fn new(device: &Device) -> Held<Linkage> {
        Held::new(|at| Linkage { child: Child::new(device), face: Face::new(&TABLE, at) })
    }
}

child! { Linkage { face: ID3D11ClassLinkage } }
impl ID3D11ClassLinkage::Methods for Linkage {}
impl Class for Linkage {
    fn is(table: *const c_void) -> bool {
        same(table, &TABLE)
    }
}
