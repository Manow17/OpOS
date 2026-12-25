//! What programs call on a device.

use super::Device;
use crate::child::{give_some, private_data, put};
use core::ffi::c_void;
use core::sync::atomic::Ordering;
use opos_com::{E_INVALIDARG, E_POINTER, Guid};
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::*;
use opos_d3d_abi::{BOOL, S_OK};

impl Device {
    /// GetImmediateContext and its kin.
    unsafe fn give_context(&self, iid: &Guid, out: *mut *mut c_void) {
        // SAFETY: the program's pointer.
        unsafe { give_some(self.context().as_ref(), iid, out) };
    }
}

impl ID3D11Device::Methods for Device {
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
}
impl ID3D11Device2::Methods for Device {
    unsafe fn GetImmediateContext2(&self, out: *mut *mut c_void) {
        // SAFETY: the program's pointer.
        unsafe { self.give_context(&ID3D11DeviceContext2::IIDS[0], out) };
    }
}
impl ID3D11Device3::Methods for Device {
    unsafe fn GetImmediateContext3(&self, out: *mut *mut c_void) {
        // SAFETY: the program's pointer.
        unsafe { self.give_context(&ID3D11DeviceContext3::IIDS[0], out) };
    }
}
impl ID3D11Device4::Methods for Device {}
impl ID3D11Device5::Methods for Device {}

impl IDXGIObject::Methods for Device {
    private_data!(self, self.data);
}
impl IDXGIDevice::Methods for Device {
    unsafe fn QueryResourceResidency(&self, resources: *const *mut c_void, out: *mut DXGI_RESIDENCY, count: u32) -> i32 {
        if resources.is_null() || out.is_null() {
            return E_POINTER;
        }
        // SAFETY: the program's pointer, `count` places.
        (0..count as usize).for_each(|i| unsafe { out.add(i).write(DXGI_RESIDENCY_FULLY_RESIDENT) });
        S_OK
    }
    unsafe fn SetGPUThreadPriority(&self, priority: i32) -> i32 {
        if !(-7..=7).contains(&priority) {
            return E_INVALIDARG;
        }
        self.priority.store(priority, Ordering::Relaxed);
        S_OK
    }
    unsafe fn GetGPUThreadPriority(&self, out: *mut i32) -> i32 {
        // SAFETY: the program's pointer.
        unsafe { put(out, self.priority.load(Ordering::Relaxed)) }
    }
}
impl IDXGIDevice1::Methods for Device {
    unsafe fn SetMaximumFrameLatency(&self, frames: u32) -> i32 {
        const MOST: u32 = 16;
        if frames > MOST {
            return DXGI_ERROR_INVALID_CALL;
        }
        self.latency.store(if frames == 0 { 3 } else { frames }, Ordering::Relaxed);
        S_OK
    }
    unsafe fn GetMaximumFrameLatency(&self, out: *mut u32) -> i32 {
        // SAFETY: the program's pointer.
        unsafe { put(out, self.latency.load(Ordering::Relaxed)) }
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
