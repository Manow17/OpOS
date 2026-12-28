//! A device for tests: chains get their buffers from it, which can be
//! cleared, read, bound and held, all with the software GPU. On the host
//! programs get one from `OposTestDevice`; `win/tests/d3d/dxgi/chains.h`
//! draws with it until Direct3D 11 does.

use crate::com::Com;
use crate::device::{IDrawsSource, Settings, Source};
use crate::{Adapter, BackBuffer, ChainDesc, Draws, code, default_adapter};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_com::{E_FAIL, E_INVALIDARG, E_POINTER, Guid, S_OK, guid};
use opos_d3d_abi::d3d11::{ID3D11DeviceChild, ID3D11Resource, ID3D11Texture2D, ID3D11Texture2D1};
use opos_d3d_abi::dxgi::*;
use opos_d3d_abi::{BOOL, Counts, Face, Held, IUnknown, Object, interface};
use opos_d3d_common::{Gpu, Lock};
use opos_gpu::{Fence, Hold, List};
use opos_gputypes::{Area, Attachment, Command, Part, Texture, Use};
use opos_winabi::gpu::QUEUE_GRAPHICS;

const OWN_BUFFER: Guid = guid("6f704f53-0d13-4d5e-9c1a-5d4758490003");

interface! {
    /// `buffer`: a back buffer, by any of its interfaces. `Read` gives its
    /// first texel, of a format with four bytes; `View` something that shows
    /// it; `Bind` makes it the one that is drawn into, or with null none.
    ITestDevice: IUnknown = guid("6f704f53-0d13-4d5e-9c1a-5d4758490004"); {
        fn Clear(buffer: *mut c_void, color: *const f32) -> i32;
        fn Read(buffer: *mut c_void, texel: *mut u32) -> i32;
        fn View(buffer: *mut c_void, view: *mut *mut c_void) -> i32;
        fn Bind(buffer: *mut c_void);
        fn IsBound() -> BOOL;
    }
}

/// OposTestDevice; `queue`: like Direct3D 12's.
///
/// # Safety
/// `out` can be written.
#[cfg_attr(feature = "host", unsafe(no_mangle))]
pub unsafe extern "system" fn OposTestDevice(queue: BOOL, out: *mut *mut c_void) -> i32 {
    let made = default_adapter(true).and_then(|adapter| Device::new(adapter, queue.is()));
    // SAFETY: the caller's word.
    unsafe { crate::answers::hand(made.as_ref().ok(), &ITestDevice::IIDS[0], out, made.as_ref().err().copied().unwrap_or(E_FAIL)) }
}

pub struct Device {
    device: Face<IDXGIDevice1::Table>,
    source: Face<IDrawsSource::Table>,
    test: Face<ITestDevice::Table>,
    counts: Counts,
    draws: Arc<Drawing>,
    settings: Arc<Settings>,
    adapter: Held<Adapter>,
}

/// The buffer that is drawn into.
type Bound = Arc<Lock<Option<Held<Buffer>>>>;

/// What it draws with.
pub struct Drawing {
    gpu: Arc<Gpu>,
    fence: Fence,
    value: Lock<u64>,
    bound: Bound,
    /// An object for each back buffer.
    queue: bool,
}

impl Device {
    pub fn new(adapter: Held<Adapter>, queue: bool) -> Result<Held<Device>, i32> {
        let gpu = adapter.gpu()?;
        let fence = gpu.device.fence(0).map_err(code)?;
        let draws = Arc::new(Drawing { gpu, fence, value: Lock::new(0), bound: Bound::default(), queue });
        Ok(Held::new(|this| Device {
            device: Face::new(&IDXGIDevice1::Of::<Device>::TABLE, this),
            source: Face::new(&IDrawsSource::Of::<Device>::TABLE, this),
            test: Face::new(&ITestDevice::Of::<Device>::TABLE, this),
            counts: Counts::new(),
            draws,
            settings: Arc::default(),
            adapter,
        }))
    }

    #[cfg(test)]
    pub fn draws(&self) -> &Arc<Drawing> {
        &self.draws
    }
}

impl Drawing {
    fn submit(&self, fill: &mut dyn FnMut(&mut List)) -> Result<(Fence, u64), i32> {
        let mut value = self.value.lock();
        let mut list = self.gpu.device.list(QUEUE_GRAPHICS, Hold::Everything);
        fill(&mut list);
        let done = list.finish().map_err(code)?;
        self.gpu.direct.submit(&[&done], &[], &[(&self.fence, *value + 1)]).map_err(code)?;
        *value += 1;
        Ok((self.fence.clone(), *value))
    }

    pub fn clear(&self, texture: &Texture, color: [f32; 4]) -> i32 {
        let turn = |before, after| Command::Barrier { buffer: None, texture: Some(texture.clone()), before, after };
        let target = Attachment { part: whole(texture), format: texture.desc.format, layers: 1 };
        let done = self.submit(&mut |list| {
            list.push(turn(Use::Common, Use::Target));
            list.push(Command::ClearColor { target: target.clone(), color, areas: Vec::new() });
            list.push(turn(Use::Target, Use::Common));
        });
        done.err().unwrap_or(S_OK)
    }

    pub fn read(&self, texture: &Texture) -> Result<u32, i32> {
        let to = self.gpu.device.buffer(256).map_err(code)?;
        let turn = |before, after| Command::Barrier { buffer: None, texture: Some(texture.clone()), before, after };
        let (fence, value) = self.submit(&mut |list| {
            list.push(turn(Use::Common, Use::CopyFrom));
            list.push(Command::Download { from: whole(texture), area: Area { x0: 0, y0: 0, z0: 0, x1: 1, y1: 1, z1: 1 }, to: to.clone(), row: 256, slice: 256 });
            list.push(turn(Use::CopyFrom, Use::Common));
        })?;
        fence.wait(value, -1).map_err(code)?;
        // SAFETY: the buffer's memory is mapped, and the GPU is done with it.
        Ok(unsafe { to.memory.cpu.add(to.offset as usize).cast::<u32>().read() })
    }
}

fn whole(texture: &Texture) -> Part {
    Part { texture: texture.clone(), mip: 0, layer: 0, plane: 0 }
}

impl Draws for Drawing {
    fn gpu(&self) -> &Arc<Gpu> {
        &self.gpu
    }

    fn buffers(&self, textures: &[Texture], desc: &ChainDesc) -> Result<Vec<Box<dyn BackBuffer>>, i32> {
        let made = textures[..if self.queue { textures.len() } else { 1 }].iter();
        Ok(made.map(|texture| Box::new(Shown { buffer: Buffer::new(texture, desc), bound: self.bound.clone() }) as Box<dyn BackBuffer>).collect())
    }

    fn finish(&self, last: &mut dyn FnMut(&mut List)) -> Result<(Fence, u64), i32> {
        self.submit(last)
    }

    fn removed(&self) -> i32 {
        S_OK
    }
}

/// The chain's hold on a buffer.
struct Shown {
    buffer: Held<Buffer>,
    bound: Bound,
}

impl BackBuffer for Shown {
    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        self.buffer.give(iid)
    }

    fn free(&self) -> bool {
        self.buffer.counts.refs.load(Ordering::Acquire) == 0 && self.buffer.views.load(Ordering::Acquire) == 0
    }

    fn show(&self, texture: &Texture) {
        *self.buffer.picture.lock() = texture.clone();
    }

    fn unbind(&self) {
        let mut bound = self.bound.lock();
        if bound.as_ref().is_some_and(|b| core::ptr::eq(&**b, &*self.buffer)) {
            *bound = None;
        }
    }
}

struct Buffer {
    texture: Face<ID3D11Texture2D1::Table>,
    surface: Face<IDXGISurface2::Table>,
    resource: Face<IDXGIResource1::Table>,
    counts: Counts,
    views: AtomicU32,
    picture: Lock<Texture>,
    /// DXGI's number, which the picture's need not be.
    format: u32,
}

impl Buffer {
    fn new(texture: &Texture, desc: &ChainDesc) -> Held<Buffer> {
        Held::new(|this| Buffer {
            texture: Face::new(&ID3D11Texture2D1::Of::<Buffer>::TABLE, this),
            surface: Face::new(&IDXGISurface2::Of::<Buffer>::TABLE, this),
            resource: Face::new(&IDXGIResource1::Of::<Buffer>::TABLE, this),
            counts: Counts::new(),
            views: AtomicU32::new(0),
            picture: Lock::new(texture.clone()),
            format: desc.number,
        })
    }

    /// The program's buffer, if it is one of ours.
    ///
    /// # Safety
    /// `pointer` is null or an interface pointer.
    unsafe fn of(pointer: *mut c_void) -> Option<Held<Buffer>> {
        // SAFETY: the caller's word.
        let face = unsafe { Com::ask(pointer, &OWN_BUFFER) }.ok()?;
        // SAFETY: only buffers answer that IID, with one of their faces.
        Some(unsafe { Held::of(opos_d3d_abi::object::<Buffer>(face.pointer())) })
    }
}

impl Object for Buffer {
    fn counts(&self) -> &Counts {
        &self.counts
    }

    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        let texture = self.texture.answers(iid, ID3D11Texture2D1::IIDS).or_else(|| self.texture.answers(iid, &[OWN_BUFFER]));
        texture.or_else(|| self.surface.answers(iid, IDXGISurface2::IIDS)).or_else(|| self.resource.answers(iid, IDXGIResource1::IIDS))
    }
}

impl ID3D11DeviceChild::Methods for Buffer {}
impl ID3D11Resource::Methods for Buffer {}
impl ID3D11Texture2D::Methods for Buffer {}
impl ID3D11Texture2D1::Methods for Buffer {}
impl IDXGIObject::Methods for Buffer {}
impl IDXGIDeviceSubObject::Methods for Buffer {}
impl IDXGIResource::Methods for Buffer {}
impl IDXGIResource1::Methods for Buffer {}
impl IDXGISurface1::Methods for Buffer {}
impl IDXGISurface2::Methods for Buffer {}
impl IDXGISurface::Methods for Buffer {
    unsafe fn GetDesc(&self, desc: *mut DXGI_SURFACE_DESC) -> i32 {
        let is = self.picture.lock().desc;
        // SAFETY: the program's structure, or null.
        unsafe { crate::answers::write(desc, DXGI_SURFACE_DESC { Width: is.width, Height: is.height, Format: self.format, SampleDesc: DXGI_SAMPLE_DESC { Count: is.samples, Quality: 0 } }, E_INVALIDARG) }
    }
}

struct View {
    face: Face<IUnknown::Table>,
    counts: Counts,
    buffer: Held<Buffer>,
}

impl Object for View {
    fn counts(&self) -> &Counts {
        &self.counts
    }

    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        self.face.answers(iid, IUnknown::IIDS)
    }
}

impl Drop for View {
    fn drop(&mut self) {
        self.buffer.views.fetch_sub(1, Ordering::Release);
    }
}

impl Object for Device {
    fn counts(&self) -> &Counts {
        &self.counts
    }

    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        self.device.answers(iid, IDXGIDevice1::IIDS).or_else(|| self.source.answers(iid, IDrawsSource::IIDS)).or_else(|| self.test.answers(iid, ITestDevice::IIDS))
    }
}

impl IDXGIObject::Methods for Device {}

impl IDXGIDevice::Methods for Device {
    unsafe fn GetAdapter(&self, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointer, or null.
        unsafe { crate::answers::write(out, self.adapter.give(&IDXGIAdapter::IIDS[0]).unwrap_or(core::ptr::null_mut()), E_INVALIDARG) }
    }

    unsafe fn SetGPUThreadPriority(&self, priority: i32) -> i32 {
        self.settings.set_priority(priority)
    }

    unsafe fn GetGPUThreadPriority(&self, out: *mut i32) -> i32 {
        // SAFETY: the program's number, or null.
        unsafe { crate::answers::write(out, self.settings.priority(), E_INVALIDARG) }
    }
}

impl IDXGIDevice1::Methods for Device {
    unsafe fn SetMaximumFrameLatency(&self, most: u32) -> i32 {
        self.settings.set_latency(most)
    }

    unsafe fn GetMaximumFrameLatency(&self, out: *mut u32) -> i32 {
        // SAFETY: the program's number, or null.
        unsafe { crate::answers::write(out, self.settings.latency(), E_INVALIDARG) }
    }
}

impl IDrawsSource::Methods for Device {
    unsafe fn Source(&self, out: *mut Option<Source>) -> i32 {
        let face = Held::of(self).give(&IUnknown::IIDS[0]).unwrap_or(core::ptr::null_mut());
        // SAFETY: a pointer with a count, which becomes the source's.
        let Some(device) = (unsafe { Com::owned(face) }) else { return E_FAIL };
        // SAFETY: DXGI's own place.
        unsafe { out.write(Some(Source { draws: self.draws.clone(), settings: self.settings.clone(), device, queue: self.draws.queue })) };
        S_OK
    }
}

impl ITestDevice::Methods for Device {
    unsafe fn Clear(&self, buffer: *mut c_void, color: *const f32) -> i32 {
        // SAFETY: the program's pointers.
        let (Some(buffer), Some(color)) = (unsafe { Buffer::of(buffer) }, unsafe { color.cast::<[f32; 4]>().as_ref() }) else { return E_INVALIDARG };
        let picture = buffer.picture.lock().clone();
        self.draws.clear(&picture, *color)
    }

    unsafe fn Read(&self, buffer: *mut c_void, texel: *mut u32) -> i32 {
        // SAFETY: the program's pointer.
        let Some(buffer) = (unsafe { Buffer::of(buffer) }) else { return E_INVALIDARG };
        let picture = buffer.picture.lock().clone();
        match self.draws.read(&picture) {
            // SAFETY: as above.
            Ok(now) => unsafe { crate::answers::write(texel, now, E_INVALIDARG) },
            Err(why) => why,
        }
    }

    unsafe fn View(&self, buffer: *mut c_void, view: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        let (Some(buffer), Some(view)) = (unsafe { Buffer::of(buffer) }, unsafe { view.as_mut() }) else { return E_POINTER };
        buffer.views.fetch_add(1, Ordering::Relaxed);
        let made = Held::new(|this| View { face: Face::new(&IUnknown::Of::<View>::TABLE, this), counts: Counts::new(), buffer });
        *view = made.give(&IUnknown::IIDS[0]).unwrap_or(core::ptr::null_mut());
        S_OK
    }

    unsafe fn Bind(&self, buffer: *mut c_void) {
        // SAFETY: the program's pointer.
        *self.draws.bound.lock() = unsafe { Buffer::of(buffer) };
    }

    unsafe fn IsBound(&self) -> BOOL {
        self.draws.bound.lock().is_some().into()
    }
}
