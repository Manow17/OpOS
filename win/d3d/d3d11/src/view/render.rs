//! Render target views.

use super::{Look, view};
use crate::child::{Child, child, put};
use crate::device::Device;
use crate::resource::Resource;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held};

pub struct RenderView {
    pub child: Child,
    face: Face<ID3D11RenderTargetView1::Table>,
    pub resource: Resource,
    /// With nothing left open: what GetDesc says.
    pub desc: D3D11_RENDER_TARGET_VIEW_DESC1,
    pub look: Look,
}

static TABLE: ID3D11RenderTargetView1::Table = ID3D11RenderTargetView1::Of::<RenderView>::TABLE;

impl RenderView {
    /// Of a description that was checked.
    pub fn new(device: &Device, resource: Resource, desc: &D3D11_RENDER_TARGET_VIEW_DESC1, look: Look) -> Held<RenderView> {
        Held::new(|at| RenderView { child: Child::new(device), face: Face::new(&TABLE, at), resource, desc: *desc, look })
    }
}

child! { RenderView { face: ID3D11RenderTargetView1 } }
view! { RenderView }

impl ID3D11RenderTargetView::Methods for RenderView {
    unsafe fn GetDesc(&self, desc: *mut D3D11_RENDER_TARGET_VIEW_DESC) {
        // SAFETY: the program's pointer. The newer description only has more at its end.
        unsafe { put(desc, core::ptr::from_ref(&self.desc).cast::<D3D11_RENDER_TARGET_VIEW_DESC>().read()) };
    }
}

impl ID3D11RenderTargetView1::Methods for RenderView {
    unsafe fn GetDesc1(&self, desc: *mut D3D11_RENDER_TARGET_VIEW_DESC1) {
        // SAFETY: the program's pointer.
        unsafe { put(desc, self.desc) };
    }
}
