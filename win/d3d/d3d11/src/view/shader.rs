//! Shader resource views.

use super::{Look, Packed, check, view};
use crate::child::{Child, child, put};
use crate::device::Device;
use crate::resource::Resource;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held};
use opos_gputypes::{Error, VIEW_BYTES};

pub struct ShaderView {
    pub child: Child,
    face: Face<ID3D11ShaderResourceView1::Table>,
    pub resource: Resource,
    /// With nothing left open: what GetDesc says.
    pub desc: D3D11_SHADER_RESOURCE_VIEW_DESC1,
    pub look: Look,
    packed: Packed,
}

static TABLE: ID3D11ShaderResourceView1::Table = ID3D11ShaderResourceView1::Of::<ShaderView>::TABLE;

impl ShaderView {
    /// Checks the description; without one, it is all of the resource.
    pub fn create(device: &Device, resource: &Resource, desc: Option<D3D11_SHADER_RESOURCE_VIEW_DESC1>) -> Result<Held<ShaderView>, i32> {
        let (desc, look) = check::view(resource, desc)?;
        Ok(ShaderView::new(device, resource.clone(), &desc, look))
    }

    /// Of a description that was checked.
    pub fn new(device: &Device, resource: Resource, desc: &D3D11_SHADER_RESOURCE_VIEW_DESC1, look: Look) -> Held<ShaderView> {
        Held::new(|at| ShaderView { child: Child::new(device), face: Face::new(&TABLE, at), resource, desc: *desc, look, packed: Packed::default() })
    }

    /// Its bytes for the heap, over what its resource is now.
    pub fn bytes(&self) -> Result<[u8; VIEW_BYTES], Error> {
        self.packed.get(self.resource.serial(), &self.child.device().gpu.device, || self.look.desc(&self.resource, false, None))
    }
}

child! { ShaderView { face: ID3D11ShaderResourceView1 } }
view! { ShaderView }

impl ID3D11ShaderResourceView::Methods for ShaderView {
    unsafe fn GetDesc(&self, desc: *mut D3D11_SHADER_RESOURCE_VIEW_DESC) {
        // SAFETY: the program's pointer.
        unsafe { put(desc, check::older(&self.desc)) };
    }
}

impl ID3D11ShaderResourceView1::Methods for ShaderView {
    unsafe fn GetDesc1(&self, desc: *mut D3D11_SHADER_RESOURCE_VIEW_DESC1) {
        // SAFETY: the program's pointer.
        unsafe { put(desc, self.desc) };
    }
}
