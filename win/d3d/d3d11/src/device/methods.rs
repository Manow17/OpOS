//! What programs call on a device.

use super::Device;
use crate::child::{give_some, private_data, put};
use crate::context::{self, Context, ContextState};
use crate::layout::InputLayout;
use crate::linkage::Linkage;
use crate::query::{Query, newer};
use crate::resource::{Buffer, Resource, Texture};
use crate::shader::{Shader, Streams};
use crate::state::{BlendState, DepthState, RasterState, SamplerState, blend, raster};
use crate::view::{AccessView, DepthView, RenderView, ShaderView, check};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::Ordering;
use opos_com::{E_INVALIDARG, E_NOINTERFACE, E_POINTER, Guid};
use opos_d3d_abi::common::D3D_FEATURE_LEVEL;
use opos_d3d_abi::d3d10::ID3D10Device1;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::*;
use opos_d3d_abi::{BOOL, Held, IID_IUNKNOWN, Object, S_OK};
use opos_d3d_dxgi::{IDrawsSource, Source};
use opos_gputypes::shader::Stage;

impl Device {
    /// GetImmediateContext and its kin.
    unsafe fn give_context(&self, iid: &Guid, out: *mut *mut c_void) {
        // SAFETY: the program's pointer.
        unsafe { give_some(self.context().as_ref(), iid, out) };
    }

    /// CreateDeferredContext and its kin.
    unsafe fn defer(&self, flags: u32, iid: &Guid, out: *mut *mut c_void) -> i32 {
        if flags != 0 {
            return E_INVALIDARG;
        }
        // SAFETY: the program's pointer.
        unsafe { hand(iid, out, || Ok(Context::new(self, true))) }
    }

    /// A resource that a program names. Another device's will do, if it lies
    /// on the same adapter.
    unsafe fn own(&self, resource: *mut c_void) -> Result<Resource, i32> {
        // SAFETY: the program's pointer.
        unsafe { Resource::of(resource) }.filter(|r| Arc::ptr_eq(&r.device().gpu, &self.gpu)).ok_or(E_INVALIDARG)
    }

    /// CheckMultisampleQualityLevels and its kin.
    unsafe fn give_qualities(&self, format: DXGI_FORMAT, count: u32, out: *mut u32) -> i32 {
        let (code, levels) = match self.qualities(format, count) {
            Ok(found) if !out.is_null() => found,
            _ => return E_INVALIDARG,
        };
        // SAFETY: the program's pointer.
        unsafe { put(out, levels) };
        code
    }

    /// CreateQuery and its kin: a refusal leaves the program's place as it was.
    unsafe fn give_query(&self, desc: Result<D3D11_QUERY_DESC1, i32>, only: bool, iid: &Guid, out: *mut *mut c_void) -> i32 {
        match desc.and_then(|desc| Query::create(self, &desc, only)) {
            // SAFETY: the program's pointer.
            Ok(query) => unsafe { hand(iid, out, || Ok(query)) },
            Err(code) => code,
        }
    }
}

/// Whether a context state for this interface is Direct3D 10's; None: there is
/// no such state.
fn state_of_ten(like: &Guid) -> Option<bool> {
    let known = |iids: &[Guid]| iids.contains(like) && *like != IID_IUNKNOWN;
    known(ID3D10Device1::IIDS).then_some(true).or(known(ID3D11Device5::IIDS).then_some(false))
}

/// Makes an object for the program. Without a place for it a description is
/// only checked, and a good one gives S_FALSE.
///
/// # Safety
/// `out` is null or takes a pointer.
unsafe fn hand<T: Object>(iid: &Guid, out: *mut *mut c_void, make: impl FnOnce() -> Result<Held<T>, i32>) -> i32 {
    // SAFETY: the caller's word.
    let out = unsafe { out.as_mut() };
    let made = make();
    match (out, made) {
        (Some(out), Ok(made)) => {
            *out = made.give(iid).unwrap_or(core::ptr::null_mut());
            S_OK
        }
        (Some(out), Err(code)) => {
            *out = core::ptr::null_mut();
            code
        }
        (None, Ok(_)) => opos_com::S_FALSE,
        (None, Err(code)) => code,
    }
}

/// The description a program must give.
///
/// # Safety
/// `desc` is null or can be read.
unsafe fn need<T: Copy>(desc: *const T) -> Result<T, i32> {
    if desc.is_null() {
        return Err(E_INVALIDARG);
    }
    // SAFETY: the caller's word; it need not lie on whole words.
    Ok(unsafe { desc.read_unaligned() })
}

/// As many of something as the program says; none of what is null without a
/// count.
///
/// # Safety
/// `at` is null or `count` of them.
unsafe fn list<T: Copy>(at: *const T, count: u32) -> Result<Vec<T>, i32> {
    if at.is_null() && count != 0 {
        return Err(E_INVALIDARG);
    }
    // SAFETY: the caller's word; they need not lie on whole words.
    Ok((0..count as usize).map(|i| unsafe { at.add(i).read_unaligned() }).collect())
}

/// A shader's bytes.
///
/// # Safety
/// `code` is null or `size` bytes.
unsafe fn bytes<'a>(code: *const c_void, size: usize) -> &'a [u8] {
    if code.is_null() || size > isize::MAX as usize {
        return &[];
    }
    // SAFETY: the caller's word.
    unsafe { core::slice::from_raw_parts(code.cast(), size) }
}

/// The create methods that only differ in names.
macro_rules! creates {
    ($( $name:ident($desc:ident: $ty:ty) -> $iid:ident = $make:expr; )*) => { $(
        unsafe fn $name(&self, desc: *const $ty, out: *mut *mut c_void) -> i32 {
            let make: fn(&Device, &$ty) -> _ = $make;
            // SAFETY: the program's pointers.
            unsafe { hand(&$iid::IIDS[0], out, || make(self, &need(desc)?)) }
        }
    )* };
}
macro_rules! creates_shaders {
    ($( $name:ident -> $iid:ident = $stage:expr; )*) => { $(
        unsafe fn $name(&self, code: *const c_void, size: usize, linkage: *mut c_void, out: *mut *mut c_void) -> i32 {
            // SAFETY: the program's pointers.
            unsafe { hand(&$iid::IIDS[0], out, || Linkage::of(linkage).and_then(|_| Shader::create(self, $stage, bytes(code, size)))) }
        }
    )* };
}
macro_rules! creates_views {
    ($( $name:ident($ty:ty) -> $iid:ident = $class:ident; )*) => { $(
        unsafe fn $name(&self, resource: *mut c_void, desc: *const $ty, out: *mut *mut c_void) -> i32 {
            // SAFETY: the program's pointers.
            unsafe { hand(&$iid::IIDS[0], out, || $class::create(self, &self.own(resource)?, need(desc).ok().map(check::newer))) }
        }
    )* };
}

impl ID3D11Device::Methods for Device {
    unsafe fn CreateBuffer(&self, desc: *const D3D11_BUFFER_DESC, data: *const D3D11_SUBRESOURCE_DATA, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        unsafe { hand(&ID3D11Buffer::IIDS[0], out, || Buffer::create(self, &need(desc)?, data, out.is_null())) }
    }
    unsafe fn CreateTexture1D(&self, desc: *const D3D11_TEXTURE1D_DESC, data: *const D3D11_SUBRESOURCE_DATA, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        unsafe { hand(&ID3D11Texture1D::IIDS[0], out, || Texture::create(self, need(desc)?.into(), data, out.is_null())) }
    }
    unsafe fn CreateTexture2D(&self, desc: *const D3D11_TEXTURE2D_DESC, data: *const D3D11_SUBRESOURCE_DATA, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        unsafe { hand(&ID3D11Texture2D::IIDS[0], out, || Texture::create(self, need(desc)?.into(), data, out.is_null())) }
    }
    unsafe fn CreateTexture3D(&self, desc: *const D3D11_TEXTURE3D_DESC, data: *const D3D11_SUBRESOURCE_DATA, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        unsafe { hand(&ID3D11Texture3D::IIDS[0], out, || Texture::create(self, need(desc)?.into(), data, out.is_null())) }
    }
    creates_views! {
        CreateShaderResourceView(D3D11_SHADER_RESOURCE_VIEW_DESC) -> ID3D11ShaderResourceView = ShaderView;
        CreateUnorderedAccessView(D3D11_UNORDERED_ACCESS_VIEW_DESC) -> ID3D11UnorderedAccessView = AccessView;
        CreateRenderTargetView(D3D11_RENDER_TARGET_VIEW_DESC) -> ID3D11RenderTargetView = RenderView;
        CreateDepthStencilView(D3D11_DEPTH_STENCIL_VIEW_DESC) -> ID3D11DepthStencilView = DepthView;
    }
    unsafe fn CreateInputLayout(&self, elements: *const D3D11_INPUT_ELEMENT_DESC, count: u32, code: *const c_void, size: usize, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        unsafe { hand(&ID3D11InputLayout::IIDS[0], out, || InputLayout::create(self, elements, count, bytes(code, size))) }
    }
    creates_shaders! {
        CreateVertexShader -> ID3D11VertexShader = Stage::Vertex;
        CreateHullShader -> ID3D11HullShader = Stage::Hull;
        CreateDomainShader -> ID3D11DomainShader = Stage::Domain;
        CreateGeometryShader -> ID3D11GeometryShader = Stage::Geometry;
        CreatePixelShader -> ID3D11PixelShader = Stage::Pixel;
        CreateComputeShader -> ID3D11ComputeShader = Stage::Compute;
    }
    unsafe fn CreateGeometryShaderWithStreamOutput(&self, code: *const c_void, size: usize, entries: *const D3D11_SO_DECLARATION_ENTRY, count: u32, strides: *const u32, stride_count: u32, drawn: u32, linkage: *mut c_void, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        unsafe { hand(&ID3D11GeometryShader::IIDS[0], out, || {
            Linkage::of(linkage)?;
            let (entries, strides) = (list(entries, count)?, list(strides, stride_count)?);
            Shader::create_streaming(self, bytes(code, size), &Streams { entries: &entries, strides: &strides, drawn })
        }) }
    }
    unsafe fn CreateClassLinkage(&self, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointer.
        unsafe { hand(&ID3D11ClassLinkage::IIDS[0], out, || Ok(Linkage::new(self))) }
    }
    creates! {
        CreateBlendState(desc: D3D11_BLEND_DESC) -> ID3D11BlendState = |device, desc| BlendState::get(device, &blend::newer(desc));
        CreateDepthStencilState(desc: D3D11_DEPTH_STENCIL_DESC) -> ID3D11DepthStencilState = DepthState::get;
        CreateRasterizerState(desc: D3D11_RASTERIZER_DESC) -> ID3D11RasterizerState = |device, desc| RasterState::get(device, &raster::newer(desc));
        CreateSamplerState(desc: D3D11_SAMPLER_DESC) -> ID3D11SamplerState = SamplerState::get;
    }
    unsafe fn CreateQuery(&self, desc: *const D3D11_QUERY_DESC, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        unsafe { self.give_query(need(desc).map(newer), false, &ID3D11Query::IIDS[0], out) }
    }
    unsafe fn CreatePredicate(&self, desc: *const D3D11_QUERY_DESC, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        unsafe { self.give_query(need(desc).map(newer), true, &ID3D11Predicate::IIDS[0], out) }
    }
    unsafe fn CreateCounter(&self, _desc: *const D3D11_COUNTER_DESC, _out: *mut *mut c_void) -> i32 {
        E_INVALIDARG // the device has none, as CheckCounterInfo says
    }
    unsafe fn CreateDeferredContext(&self, flags: u32, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointer.
        unsafe { self.defer(flags, &ID3D11DeviceContext::IIDS[0], out) }
    }
    unsafe fn CheckFormatSupport(&self, format: DXGI_FORMAT, out: *mut u32) -> i32 {
        let [support, _] = self.format(format);
        // SAFETY: the program's pointer.
        unsafe { put(out, support) };
        if support == 0 { opos_com::E_FAIL } else { S_OK }
    }
    unsafe fn CheckMultisampleQualityLevels(&self, format: DXGI_FORMAT, count: u32, out: *mut u32) -> i32 {
        // SAFETY: the program's pointer.
        unsafe { self.give_qualities(format, count, out) }
    }
    unsafe fn CheckCounterInfo(&self, out: *mut D3D11_COUNTER_INFO) {
        // SAFETY: the program's pointer.
        unsafe { put(out, D3D11_COUNTER_INFO { NumDetectableParallelUnits: 1, ..Default::default() }) };
    }
    unsafe fn CheckFeatureSupport(&self, feature: D3D11_FEATURE, out: *mut c_void, size: u32) -> i32 {
        if out.is_null() {
            return E_INVALIDARG;
        }
        // SAFETY: the program's bytes, as many as it says.
        self.feature(feature, unsafe { core::slice::from_raw_parts_mut(out.cast(), size as usize) })
    }
    private_data!(self, self.data);
    unsafe fn GetFeatureLevel(&self) -> u32 {
        self.level
    }
    unsafe fn GetCreationFlags(&self) -> u32 {
        self.flags
    }
    unsafe fn GetDeviceRemovedReason(&self) -> i32 {
        self.removed()
    }
    unsafe fn GetImmediateContext(&self, out: *mut *mut c_void) {
        // SAFETY: the program's pointer.
        unsafe { self.give_context(&ID3D11DeviceContext::IIDS[0], out) };
    }
    unsafe fn SetExceptionMode(&self, flags: u32) -> i32 {
        if flags & !D3D11_RAISE_FLAG_DRIVER_INTERNAL_ERROR != 0 {
            return E_INVALIDARG;
        }
        self.raise.store(flags, Ordering::Relaxed);
        S_OK
    }
    unsafe fn GetExceptionMode(&self) -> u32 {
        self.raise.load(Ordering::Relaxed)
    }
}

impl ID3D11Device1::Methods for Device {
    unsafe fn GetImmediateContext1(&self, out: *mut *mut c_void) {
        // SAFETY: the program's pointer.
        unsafe { self.give_context(&ID3D11DeviceContext1::IIDS[0], out) };
    }
    unsafe fn CreateDeferredContext1(&self, flags: u32, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointer.
        unsafe { self.defer(flags, &ID3D11DeviceContext1::IIDS[0], out) }
    }
    creates! {
        CreateBlendState1(desc: D3D11_BLEND_DESC1) -> ID3D11BlendState1 = BlendState::get;
        CreateRasterizerState1(desc: D3D11_RASTERIZER_DESC1) -> ID3D11RasterizerState1 = |device, desc| RasterState::get(device, &raster::newest(desc));
    }
    unsafe fn CreateDeviceContextState(&self, flags: u32, levels: *const D3D_FEATURE_LEVEL, count: u32, sdk: u32, like: *const Guid, chosen: *mut D3D_FEATURE_LEVEL, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        unsafe {
            let ten = like.as_ref().and_then(state_of_ten);
            let level = match (ten, list(levels, count)) {
                (Some(ten), Ok(levels)) if sdk == D3D11_SDK_VERSION => self.state_level(flags, &levels, ten),
                _ => Err(E_INVALIDARG),
            };
            put(chosen, level.unwrap_or(0));
            hand(&ID3DDeviceContextState::IIDS[0], out, || Ok(ContextState::new(self, level?, ten == Some(true))))
        }
    }
}

/// What DXGI asks of a device that a program gives it.
impl IDrawsSource::Methods for Device {
    unsafe fn Source(&self, out: *mut Option<Source>) -> i32 {
        // SAFETY: DXGI's own place.
        unsafe { put(out, context::source(self)) }
    }
}

impl ID3D11Device2::Methods for Device {
    unsafe fn GetImmediateContext2(&self, out: *mut *mut c_void) {
        // SAFETY: the program's pointer.
        unsafe { self.give_context(&ID3D11DeviceContext2::IIDS[0], out) };
    }
    unsafe fn CreateDeferredContext2(&self, flags: u32, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointer.
        unsafe { self.defer(flags, &ID3D11DeviceContext2::IIDS[0], out) }
    }
    unsafe fn CheckMultisampleQualityLevels1(&self, format: DXGI_FORMAT, count: u32, flags: u32, out: *mut u32) -> i32 {
        if flags & D3D11_CHECK_MULTISAMPLE_QUALITY_LEVELS_TILED_RESOURCE != 0 {
            // SAFETY: the program's pointer.
            return unsafe { put(out, 0) }; // there are none
        }
        // SAFETY: as above.
        unsafe { self.give_qualities(format, count, out) }
    }
}

impl ID3D11Device3::Methods for Device {
    unsafe fn CreateTexture2D1(&self, desc: *const D3D11_TEXTURE2D_DESC1, data: *const D3D11_SUBRESOURCE_DATA, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        unsafe { hand(&ID3D11Texture2D1::IIDS[0], out, || Texture::create(self, need(desc)?.into(), data, out.is_null())) }
    }
    unsafe fn CreateTexture3D1(&self, desc: *const D3D11_TEXTURE3D_DESC1, data: *const D3D11_SUBRESOURCE_DATA, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        unsafe { hand(&ID3D11Texture3D1::IIDS[0], out, || Texture::create(self, need(desc)?.into(), data, out.is_null())) }
    }
    creates! {
        CreateRasterizerState2(desc: D3D11_RASTERIZER_DESC2) -> ID3D11RasterizerState2 = RasterState::get;
    }
    unsafe fn CreateQuery1(&self, desc: *const D3D11_QUERY_DESC1, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        unsafe { self.give_query(need(desc), false, &ID3D11Query1::IIDS[0], out) }
    }
    creates_views! {
        CreateShaderResourceView1(D3D11_SHADER_RESOURCE_VIEW_DESC1) -> ID3D11ShaderResourceView1 = ShaderView;
        CreateUnorderedAccessView1(D3D11_UNORDERED_ACCESS_VIEW_DESC1) -> ID3D11UnorderedAccessView1 = AccessView;
        CreateRenderTargetView1(D3D11_RENDER_TARGET_VIEW_DESC1) -> ID3D11RenderTargetView1 = RenderView;
    }
    unsafe fn GetImmediateContext3(&self, out: *mut *mut c_void) {
        // SAFETY: the program's pointer.
        unsafe { self.give_context(&ID3D11DeviceContext3::IIDS[0], out) };
    }
    unsafe fn CreateDeferredContext3(&self, flags: u32, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointer.
        unsafe { self.defer(flags, &ID3D11DeviceContext3::IIDS[0], out) }
    }
}
impl ID3D11Device4::Methods for Device {}
impl ID3D11Device5::Methods for Device {}

impl IDXGIObject::Methods for Device {
    private_data!(self, self.data);
    unsafe fn GetParent(&self, iid: *const Guid, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        match unsafe { iid.as_ref() }.and_then(|iid| self.adapter.give(iid)) {
            // SAFETY: as above.
            Some(adapter) => unsafe { put(out, adapter) },
            None => {
                // SAFETY: as above.
                unsafe { put(out, core::ptr::null_mut()) };
                E_NOINTERFACE
            }
        }
    }
}
impl IDXGIDevice::Methods for Device {
    unsafe fn GetAdapter(&self, out: *mut *mut c_void) -> i32 {
        if out.is_null() {
            return E_INVALIDARG;
        }
        // SAFETY: the program's pointer.
        unsafe { IDXGIObject::Methods::GetParent(self, &IDXGIAdapter::IIDS[0], out) }
    }
    unsafe fn QueryResourceResidency(&self, resources: *const *mut c_void, out: *mut DXGI_RESIDENCY, count: u32) -> i32 {
        if resources.is_null() || out.is_null() {
            return E_POINTER;
        }
        // SAFETY: the program's pointer, `count` places.
        (0..count as usize).for_each(|i| unsafe { out.add(i).write(DXGI_RESIDENCY_FULLY_RESIDENT) });
        S_OK
    }
    unsafe fn SetGPUThreadPriority(&self, priority: i32) -> i32 {
        self.settings.set_priority(priority)
    }
    unsafe fn GetGPUThreadPriority(&self, out: *mut i32) -> i32 {
        // SAFETY: the program's pointer.
        unsafe { put(out, self.settings.priority()) }
    }
}
impl IDXGIDevice1::Methods for Device {
    unsafe fn SetMaximumFrameLatency(&self, frames: u32) -> i32 {
        self.settings.set_latency(frames)
    }
    unsafe fn GetMaximumFrameLatency(&self, out: *mut u32) -> i32 {
        // SAFETY: the program's pointer.
        if unsafe { put(out, self.settings.latency()) } == S_OK { S_OK } else { DXGI_ERROR_INVALID_CALL }
    }
}
impl IDXGIDevice2::Methods for Device {
    unsafe fn OfferResources(&self, _count: u32, _resources: *const *mut c_void, _priority: DXGI_OFFER_RESOURCE_PRIORITY) -> i32 {
        S_OK // they are kept
    }
    unsafe fn ReclaimResources(&self, count: u32, _resources: *const *mut c_void, discarded: *mut BOOL) -> i32 {
        if !discarded.is_null() {
            // SAFETY: the program's pointer, `count` places.
            (0..count as usize).for_each(|i| unsafe { discarded.add(i).write(BOOL::FALSE) });
        }
        S_OK
    }
}
impl IDXGIDevice3::Methods for Device {
    unsafe fn Trim(&self) {
        self.gpu.pool.trim();
    }
}
impl IDXGIDevice4::Methods for Device {}
