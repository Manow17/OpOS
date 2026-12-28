//! Depth-stencil views.

use super::{Look, Parts, check, view};
use crate::child::{Child, child, put};
use crate::device::Device;
use crate::resource::Resource;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held};

pub struct DepthView {
    pub child: Child,
    face: Face<ID3D11DepthStencilView::Table>,
    pub resource: Resource,
    /// With nothing left open: what GetDesc says.
    pub desc: D3D11_DEPTH_STENCIL_VIEW_DESC,
    pub look: Look,
}

static TABLE: ID3D11DepthStencilView::Table = ID3D11DepthStencilView::Of::<DepthView>::TABLE;

impl DepthView {
    /// Checks the description; without one, it is all of the resource.
    pub fn create(device: &Device, resource: &Resource, desc: Option<D3D11_DEPTH_STENCIL_VIEW_DESC>) -> Result<Held<DepthView>, i32> {
        let (desc, look) = check::view(resource, desc)?;
        Ok(DepthView::new(device, resource.clone(), &desc, look))
    }

    /// Of a description that was checked.
    pub fn new(device: &Device, resource: Resource, desc: &D3D11_DEPTH_STENCIL_VIEW_DESC, look: Look) -> Held<DepthView> {
        Held::new(|at| DepthView { child: Child::new(device), face: Face::new(&TABLE, at), resource, desc: *desc, look })
    }

    /// Which planes it only reads: bit 0 depth, bit 1 stencil.
    pub fn reads_only(&self) -> u8 {
        self.desc.Flags as u8 & 3
    }

    /// What it covers: depth, and stencil where the texture has it.
    pub fn parts(&self) -> Parts {
        let planes = if let Resource::Texture(t) = &self.resource { (1 << t.shape.planes) - 1 } else { 1 };
        Parts { planes, ..self.look.parts() }
    }
}

child! { DepthView { face: ID3D11DepthStencilView } }
view! { DepthView }

impl ID3D11DepthStencilView::Methods for DepthView {
    unsafe fn GetDesc(&self, desc: *mut D3D11_DEPTH_STENCIL_VIEW_DESC) {
        // SAFETY: the program's pointer.
        unsafe { put(desc, self.desc) };
    }
}
