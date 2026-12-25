//! Unordered access views, and their hidden counters.

use super::{Look, Packed, view};
use crate::child::{Child, child, put};
use crate::device::Device;
use crate::memory::Place;
use crate::resource::Resource;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held};
use opos_gputypes::{Error, VIEW_BYTES};

pub struct AccessView {
    pub child: Child,
    face: Face<ID3D11UnorderedAccessView1::Table>,
    pub resource: Resource,
    /// With nothing left open: what GetDesc says.
    pub desc: D3D11_UNORDERED_ACCESS_VIEW_DESC1,
    pub look: Look,
    /// The word that an appending or counting view counts in. It is the view's
    /// own: another view of the same buffer has another one.
    pub counter: Option<Place>,
    packed: Packed,
}

static TABLE: ID3D11UnorderedAccessView1::Table = ID3D11UnorderedAccessView1::Of::<AccessView>::TABLE;

impl AccessView {
    /// Of a description that was checked.
    pub fn new(device: &Device, resource: Resource, desc: &D3D11_UNORDERED_ACCESS_VIEW_DESC1, look: Look, counter: Option<Place>) -> Held<AccessView> {
        Held::new(|at| AccessView { child: Child::new(device), face: Face::new(&TABLE, at), resource, desc: *desc, look, counter, packed: Packed::default() })
    }

    /// Its bytes for the heap, over what its resource is now.
    pub fn bytes(&self) -> Result<[u8; VIEW_BYTES], Error> {
        let counter = self.counter.as_ref().map(|c| &c.buffer);
        self.packed.get(self.resource.serial(), &self.child.device().gpu.device, || self.look.desc(&self.resource, true, counter))
    }
}

child! { AccessView { face: ID3D11UnorderedAccessView1 } }
view! { AccessView }

impl ID3D11UnorderedAccessView::Methods for AccessView {
    unsafe fn GetDesc(&self, desc: *mut D3D11_UNORDERED_ACCESS_VIEW_DESC) {
        // SAFETY: the program's pointer. The newer description only has more at its end.
        unsafe { put(desc, core::ptr::from_ref(&self.desc).cast::<D3D11_UNORDERED_ACCESS_VIEW_DESC>().read()) };
    }
}

impl ID3D11UnorderedAccessView1::Methods for AccessView {
    unsafe fn GetDesc1(&self, desc: *mut D3D11_UNORDERED_ACCESS_VIEW_DESC1) {
        // SAFETY: the program's pointer.
        unsafe { put(desc, self.desc) };
    }
}
