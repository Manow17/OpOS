//! What swap chains ask of a device: `opos_d3d_dxgi::Draws`. A chain has one
//! buffer of ours, whose picture is another one after each flip.

use super::state::part;
use super::{Inner, Work};
use crate::device::Device;
use crate::resource::{Desc, Resource, Texture};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::Ordering;
use opos_com::{E_INVALIDARG, Guid};
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::*;
use opos_d3d_abi::{Held, IID_IUNKNOWN, Object};
use opos_d3d_common::Gpu;
use opos_d3d_dxgi::{BackBuffer, ChainDesc, Com, Draws, Source};
use opos_gpu::{Fence, List};
use opos_gputypes::{self as gpu, Dimension};

/// What a device answers for `IDrawsSource`. None: the program is done with it.
pub fn source(device: &Device) -> Option<Source> {
    let held = Held::of(device);
    // SAFETY: the count that `give` takes.
    let com = unsafe { Com::owned(held.give(&IID_IUNKNOWN)?) }?;
    Some(Source { draws: Arc::new(Drawing(held)), settings: device.settings.clone(), device: com, queue: false })
}

struct Drawing(Held<Device>);

impl Draws for Drawing {
    fn gpu(&self) -> &Arc<Gpu> {
        &self.0.gpu
    }

    fn buffers(&self, textures: &[gpu::Texture], desc: &ChainDesc) -> Result<Vec<Box<dyn BackBuffer>>, i32> {
        let device = &*self.0;
        const BINDS: [(u32, u32); 3] = [(DXGI_USAGE_RENDER_TARGET_OUTPUT, D3D11_BIND_RENDER_TARGET), (DXGI_USAGE_SHADER_INPUT, D3D11_BIND_SHADER_RESOURCE), (DXGI_USAGE_UNORDERED_ACCESS, D3D11_BIND_UNORDERED_ACCESS)];
        let bind = BINDS.iter().filter(|(usage, _)| desc.usage & usage != 0).fold(0, |all, (_, bit)| all | bit);
        let desc = Desc {
            dimension: Dimension::D2,
            width: desc.width,
            height: desc.height,
            depth: 1,
            layers: 1,
            mips: 1,
            format: desc.number,
            samples: desc.samples,
            quality: 0,
            usage: D3D11_USAGE_DEFAULT,
            bind,
            cpu: 0,
            misc: 0,
            layout: D3D11_TEXTURE_LAYOUT_UNDEFINED,
        };
        let texture = textures.first().and_then(|first| Texture::presented(device, &desc, device.memory.shown(first))).ok_or(E_INVALIDARG)?;
        Ok(vec![Box::new(Back(texture))])
    }

    fn finish(&self, last: &mut dyn FnMut(&mut List)) -> Result<(Fence, u64), i32> {
        let context = self.0.context().ok_or(DXGI_ERROR_DEVICE_REMOVED)?;
        let Inner { work: Work::Now(rec), .. } = &mut *context.enter().inner else { return Err(DXGI_ERROR_DEVICE_REMOVED) };
        // Every list leaves what it used to whoever comes next.
        let point = rec.submit(Some(last)).map_err(|e| self.0.error(e))?;
        Ok((rec.fence().clone(), point))
    }

    fn removed(&self) -> i32 {
        self.0.removed()
    }
}

/// The chain's hold on its buffer.
struct Back(Held<Texture>);

impl Back {
    /// With what is bound to the immediate context, if there still is one.
    fn bound<R>(&self, with: impl FnOnce(&mut super::State) -> R) -> Option<R> {
        self.0.child.device().context().map(|context| with(&mut context.enter().inner.state))
    }
}

impl BackBuffer for Back {
    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        self.0.give(iid)
    }

    /// Views that are only bound are nobody's: they count as gone.
    fn free(&self) -> bool {
        let counts = self.0.counts();
        let own = |resource: &Resource| matches!(resource, Resource::Texture(t) if core::ptr::eq(&**t, &*self.0));
        let bound = self.bound(|state| state.views_of(own)).unwrap_or(0);
        counts.refs.load(Ordering::Acquire) == 0 && counts.holds.load(Ordering::Acquire) == 1 + bound
    }

    fn show(&self, texture: &gpu::Texture) {
        self.0.moved(self.0.child.device().memory.shown(texture));
        self.bound(|state| state.changed |= part::TARGETS | part::ACCESS | part::COMPUTE_ACCESS | part::each(part::VIEWS));
    }

    fn unbind(&self) {
        let own = Resource::Texture(self.0.clone());
        self.bound(|state| state.unaim_all(&own));
    }
}
