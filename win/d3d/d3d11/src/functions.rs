//! What d3d11.dll exports. What is refused was measured with WARP:
//! `win/tests/d3d/d3d11/objects/device.cpp`.

use crate::device::Device;
use core::ffi::c_void;
use opos_com::{E_INVALIDARG, E_NOTIMPL, S_FALSE, S_OK};
use opos_d3d_abi::Held;
use opos_d3d_abi::common::*;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::*;
use opos_d3d_dxgi::{Adapter, Com, adapter, default_adapter};

/// The highest level there is on our adapters.
pub(crate) const BEST: u32 = D3D_FEATURE_LEVEL_11_1;

/// The levels that programs may name.
pub(crate) const KNOWN: [u32; 10] = [D3D_FEATURE_LEVEL_9_1, D3D_FEATURE_LEVEL_9_2, D3D_FEATURE_LEVEL_9_3, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_12_0, D3D_FEATURE_LEVEL_12_1, D3D_FEATURE_LEVEL_12_2];

/// Flags from here on are for the runtime, which does not say them again.
const PRIVATE: u32 = 0x0800_0000;

/// Empties the places a program gave for what it will not get.
///
/// # Safety
/// Each is null or takes a pointer.
pub(crate) unsafe fn none(places: &[*mut *mut c_void]) {
    // SAFETY: the caller's word.
    places.iter().for_each(|p| unsafe { p.as_mut() }.into_iter().for_each(|p| *p = core::ptr::null_mut()));
}

/// What a program asks a device to be.
struct Asked {
    adapter: *mut c_void,
    driver: D3D_DRIVER_TYPE,
    software: usize,
    flags: u32,
    levels: *const D3D_FEATURE_LEVEL,
    count: u32,
    sdk: u32,
}

impl Asked {
    /// # Safety
    /// The adapter is null or an interface pointer, the levels null or as many
    /// as it says.
    unsafe fn make(&self) -> Result<Held<Device>, i32> {
        // SAFETY: the caller's word.
        let level = unsafe { self.level() }?;
        // SAFETY: as above.
        let adapter = unsafe { self.whose() }?;
        match self.flags {
            flags if flags & 0x1000 != 0 => return Err(E_INVALIDARG),
            // Its layers come with Microsoft's tools.
            flags if flags & (D3D11_CREATE_DEVICE_DEBUG | 0x2000_0000) != 0 => return Err(DXGI_ERROR_SDK_COMPONENT_MISSING),
            flags if flags & D3D11_CREATE_DEVICE_VIDEO_SUPPORT != 0 => return Err(DXGI_ERROR_UNSUPPORTED),
            _ => {}
        }
        let gpu = adapter.gpu()?;
        Ok(Device::new(adapter, gpu, level, self.flags & (PRIVATE - 1)))
    }

    /// The first of the program's levels that there is.
    ///
    /// # Safety
    /// As `make`.
    unsafe fn level(&self) -> Result<u32, i32> {
        if self.sdk != D3D11_SDK_VERSION || self.levels.is_null() && self.count != 0 {
            return Err(E_INVALIDARG);
        }
        if self.levels.is_null() {
            return Ok(D3D_FEATURE_LEVEL_11_0);
        }
        // SAFETY: the caller's word.
        let asked = || (0..self.count as usize).map(|i| unsafe { self.levels.add(i).read_unaligned() });
        if asked().any(|level| !KNOWN.contains(&level)) {
            return Err(E_INVALIDARG);
        }
        asked().find(|&level| level <= BEST).ok_or(DXGI_ERROR_UNSUPPORTED)
    }

    /// # Safety
    /// As `make`.
    unsafe fn whose(&self) -> Result<Held<Adapter>, i32> {
        if self.software != 0 && self.driver != D3D_DRIVER_TYPE_SOFTWARE || self.adapter.is_null() == (self.driver == D3D_DRIVER_TYPE_UNKNOWN) {
            return Err(E_INVALIDARG);
        }
        match self.driver {
            // SAFETY: the caller's word.
            D3D_DRIVER_TYPE_UNKNOWN => unsafe { adapter(self.adapter) }.ok_or(E_INVALIDARG),
            D3D_DRIVER_TYPE_HARDWARE => default_adapter(false),
            // The null device draws nothing in Windows; nobody asks for less.
            D3D_DRIVER_TYPE_WARP | D3D_DRIVER_TYPE_NULL => default_adapter(true),
            D3D_DRIVER_TYPE_SOFTWARE if self.software == 0 => Err(E_INVALIDARG),
            D3D_DRIVER_TYPE_SOFTWARE | D3D_DRIVER_TYPE_REFERENCE => Err(DXGI_ERROR_UNSUPPORTED),
            _ => Err(E_INVALIDARG),
        }
    }
}

/// D3D11CreateDevice.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3D11CreateDevice(adapter: *mut c_void, driver: D3D_DRIVER_TYPE, software: usize, flags: u32, levels: *const D3D_FEATURE_LEVEL, count: u32, sdk: u32, device: *mut *mut c_void, level: *mut D3D_FEATURE_LEVEL, context: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        none(&[device, context]);
        level.as_mut().into_iter().for_each(|l| *l = 0);
        match (Asked { adapter, driver, software, flags, levels, count, sdk }).make() {
            Ok(made) => hand(&made, device, level, context),
            Err(code) => code,
        }
    }
}

/// S_FALSE: the program wanted to know only whether there is one.
///
/// # Safety
/// The places are null or can be written.
unsafe fn hand(made: &Held<Device>, device: *mut *mut c_void, level: *mut D3D_FEATURE_LEVEL, context: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        level.as_mut().into_iter().for_each(|l| *l = made.level);
        // The context first: it is the device's as long as somebody has one.
        if let (Some(out), Some(own)) = (context.as_mut(), made.context()) {
            *out = own.give(&ID3D11DeviceContext::IIDS[0]).unwrap_or_default();
        }
        if let Some(out) = device.as_mut() {
            *out = made.give(&ID3D11Device::IIDS[0]).unwrap_or_default();
        }
    }
    if device.is_null() && context.is_null() { S_FALSE } else { S_OK }
}

/// D3D11CreateDeviceAndSwapChain: the other, and a chain of its adapter's
/// factory.
///
/// # Safety
/// The pointers are what Direct3D's documentation asks for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3D11CreateDeviceAndSwapChain(adapter: *mut c_void, driver: D3D_DRIVER_TYPE, software: usize, flags: u32, levels: *const D3D_FEATURE_LEVEL, count: u32, sdk: u32, desc: *const DXGI_SWAP_CHAIN_DESC, chain: *mut *mut c_void, device: *mut *mut c_void, level: *mut D3D_FEATURE_LEVEL, context: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        none(&[chain, device, context]);
        level.as_mut().into_iter().for_each(|l| *l = 0);
        let made = match (Asked { adapter, driver, software, flags, levels, count, sdk }).make() {
            Ok(made) => made,
            Err(code) => return code,
        };
        if !desc.is_null() && !chain.is_null() {
            let code = swap_chain(&made, &*desc, chain);
            if code < 0 {
                return code;
            }
        }
        match hand(&made, device, level, context) {
            S_FALSE if !chain.is_null() => S_OK,
            code => code,
        }
    }
}

/// # Safety
/// `out` can be written.
unsafe fn swap_chain(device: &Held<Device>, desc: &DXGI_SWAP_CHAIN_DESC, out: *mut *mut c_void) -> i32 {
    let mut desc = *desc;
    // SAFETY: counts that the objects give, and interfaces by their numbers.
    unsafe {
        let Some(own) = Com::owned(device.give(&IDXGIDevice::IIDS[0]).unwrap_or_default()) else { return E_INVALIDARG };
        let factory = match device.factory() {
            Ok(factory) => factory,
            Err(code) => return code,
        };
        ((**factory.pointer().cast::<*const IDXGIFactory::Table>()).CreateSwapChain)(factory.pointer(), own.pointer(), &mut desc, out)
    }
}

opos_d3d_abi::refuses! {
    D3D11On12CreateDevice -> i32 = E_NOTIMPL;
    CreateDirect3D11DeviceFromDXGIDevice -> i32 = E_NOTIMPL;
    CreateDirect3D11SurfaceFromDXGISurface -> i32 = E_NOTIMPL;
}
