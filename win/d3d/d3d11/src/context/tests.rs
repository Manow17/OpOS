//! Contexts over the software GPU, whose lists are held to every rule here.
//! What programs see is compared with WARP in `win/tests/d3d/d3d11/draws`.

use super::source;
use crate::child::release;
use crate::device::Device;
use crate::resource::{Resource, Texture};
use crate::tests::device;
use crate::view::RenderView;
use core::ffi::c_void;
use opos_com::S_OK;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::*;
use opos_d3d_abi::{Held, Object};
use opos_d3d_dxgi::{ChainDesc, Model};
use opos_gputypes as gpu;

/// The interface that programs draw with. Its count keeps the device going.
struct Immediate(*mut c_void);

impl Drop for Immediate {
    fn drop(&mut self) {
        // SAFETY: the count that `give` gave.
        unsafe { release(self.0) };
    }
}

impl Immediate {
    fn of(device: &Device) -> Immediate {
        Immediate(device.context().unwrap().give(&ID3D11DeviceContext4::IIDS[0]).unwrap())
    }

    fn table(&self) -> &'static ID3D11DeviceContext::Table {
        // SAFETY: a living context, whose table begins with this one.
        unsafe { &**self.0.cast::<*const ID3D11DeviceContext::Table>() }
    }

    fn clear(&self, view: &Held<RenderView>, color: [f32; 4]) {
        with(view, &ID3D11RenderTargetView::IIDS[0], |view| {
            // SAFETY: living objects.
            unsafe { (self.table().ClearRenderTargetView)(self.0, view, color.as_ptr()) }
        });
    }

    fn bind(&self, view: &Held<RenderView>) {
        with(view, &ID3D11RenderTargetView::IIDS[0], |view| {
            // SAFETY: living objects.
            unsafe { (self.table().OMSetRenderTargets)(self.0, 1, &view, core::ptr::null_mut()) }
        });
    }

    /// The first texel of a texture of four bytes a texel.
    fn first(&self, device: &Device, texture: &Held<Texture>) -> [u8; 4] {
        let desc = crate::resource::Desc { usage: D3D11_USAGE_STAGING, bind: 0, cpu: D3D11_CPU_ACCESS_READ, ..texture.desc };
        let copy = staging(device, &desc);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        with(texture, &ID3D11Texture2D::IIDS[0], |from| {
            with(&copy, &ID3D11Texture2D::IIDS[0], |to| {
                // SAFETY: living objects, and bytes that are mapped.
                unsafe {
                    (self.table().CopyResource)(self.0, to, from);
                    assert_eq!((self.table().Map)(self.0, to, 0, D3D11_MAP_READ, 0, &mut mapped), S_OK);
                    let texel = mapped.pData.cast::<[u8; 4]>().read();
                    (self.table().Unmap)(self.0, to, 0);
                    texel
                }
            })
        })
    }
}

/// A call with an object's interface.
fn with<T: Object, R>(object: &Held<T>, iid: &opos_com::Guid, call: impl FnOnce(*mut c_void) -> R) -> R {
    let pointer = object.give(iid).unwrap();
    let r = call(pointer);
    // SAFETY: the count that `give` gave.
    unsafe { release(pointer) };
    r
}

fn staging(device: &Device, desc: &crate::resource::Desc) -> Held<Texture> {
    let shape = opos_d3d_common::shape(desc.format).unwrap();
    let linear = crate::resource::Linear::new(desc, &shape);
    let place = device.memory.buffer(linear.size, true).unwrap();
    Texture::new(device, desc, shape, Some(linear), None, Some(place))
}

/// A buffer of a chain's is another picture after each flip; what is bound
/// goes with it, and only what the program holds keeps it from being freed.
#[test]
fn a_chains_buffer_moves_on() {
    let device = device();
    let context = Immediate::of(&device);
    let source = source(&device).unwrap();
    let picture = || {
        let desc = gpu::TextureDesc { dimension: gpu::Dimension::D2, format: gpu::Format::Rgba8Unorm, width: 8, height: 8, depth: 1, layers: 1, mips: 1, samples: 1, usage: gpu::usage::TARGET | gpu::usage::SAMPLED };
        device.gpu.pool.texture(&desc).unwrap()
    };
    let pictures = [picture(), picture()];
    let desc = ChainDesc { width: 8, height: 8, format: gpu::Format::Rgba8Unorm, number: DXGI_FORMAT_R8G8B8A8_UNORM, buffers: 2, samples: 1, usage: DXGI_USAGE_RENDER_TARGET_OUTPUT, flags: 0, model: Model::FlipDiscard };
    let back = source.draws.buffers(&pictures, &desc).unwrap().remove(0);
    assert!(back.free());

    let pointer = back.query(&ID3D11Texture2D::IIDS[0]).unwrap();
    // SAFETY: a texture of ours.
    let Some(Resource::Texture(texture)) = (unsafe { Resource::of(pointer) }) else { panic!() };
    // SAFETY: the count of the query.
    unsafe { release(pointer) };
    let view = RenderView::create(&device, &Resource::Texture(texture.clone()), None).unwrap();
    let program = view.give(&ID3D11RenderTargetView::IIDS[0]).unwrap();
    let mut presented = 0;
    for (color, first) in [([1.0, 0.0, 0.0, 1.0], [255, 0, 0, 255]), ([0.0, 1.0, 0.0, 1.0], [0, 255, 0, 255])] {
        context.bind(&view);
        context.clear(&view, color);
        assert_eq!(context.first(&device, &texture), first);
        let mut lasts = 0;
        let (fence, point) = source.draws.finish(&mut |_| lasts += 1).unwrap();
        assert_eq!((lasts, fence.wait(point, -1)), (1, Ok(true)));
        back.unbind();
        presented += 1;
        back.show(&pictures[presented % 2]);
    }
    // It shows the first picture again.
    assert_eq!(context.first(&device, &texture), [255, 0, 0, 255]);
    context.bind(&view);
    drop((texture, view));
    assert!(!back.free(), "the program holds a view");
    // SAFETY: the count of the view.
    unsafe { release(program) };
    assert!(back.free(), "only bound");
}
