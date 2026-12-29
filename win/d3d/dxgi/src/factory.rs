//! Factories: adapters, windows' associations, and where chains are made.

use crate::adapter::{self, Adapter, Listed};
use crate::answers::{hand, write};
use crate::asked::Asked;
use crate::device;
use crate::events::Events;
use crate::hooks::Windows;
use crate::output::Output;
use crate::swap::SwapChain;
use crate::sys;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_com::{E_FAIL, E_INVALIDARG, Guid, S_OK};
use opos_d3d_abi::dxgi::*;
use opos_d3d_abi::windows::LUID;
use opos_d3d_abi::{BOOL, Counts, Face, Held, Object};
use opos_d3d_common::Private;

pub struct Factory {
    face: Face<IDXGIFactory7::Table>,
    counts: Counts,
    private: Private,
    flags: u32,
    /// Made by CreateDXGIFactory: not an IDXGIFactory1, as Windows has it.
    first: bool,
    adapters: Vec<Listed>,
    /// What programs said about their windows.
    windows: Arc<Windows>,
    stereo: Events,
    occlusion: Events,
    changes: Events,
}

impl Factory {
    pub(crate) fn new(flags: u32, first: bool) -> Held<Factory> {
        Held::new(|this| Factory {
            face: Face::new(&IDXGIFactory7::Of::<Factory>::TABLE, this),
            counts: Counts::new(),
            private: Private::new(),
            flags,
            first,
            adapters: adapter::list(),
            windows: Arc::default(),
            stereo: Events::default(),
            occlusion: Events::default(),
            changes: Events::default(),
        })
    }

    pub(crate) fn adapter(&self, at: u32) -> Option<Held<Adapter>> {
        self.adapters.get(at as usize).map(|&listed| Adapter::new(Held::of(self), listed))
    }

    pub(crate) fn warp(&self) -> Option<Held<Adapter>> {
        adapter::warp().map(|listed| Adapter::new(Held::of(self), listed))
    }

    pub(crate) fn windows(&self) -> &Arc<Windows> {
        &self.windows
    }

    /// The output most of a window is on.
    pub(crate) fn output_of(&self, window: usize) -> Option<Held<Output>> {
        const NEAREST: u32 = 2;
        self.output_on(sys::MonitorFromWindow(window, NEAREST))
    }

    pub(crate) fn output_on(&self, monitor: usize) -> Option<Held<Output>> {
        let with = self.adapters.iter().position(|listed| listed.screen)?;
        self.adapter(with as u32)?.output_of(monitor)
    }

    /// Without a device or a window Windows does not touch `out`.
    ///
    /// # Safety
    /// The program's pointers, or null.
    unsafe fn make(&self, device: *mut c_void, asked: Option<Asked>, out: *mut *mut c_void) -> i32 {
        if out.is_null() || device.is_null() {
            return DXGI_ERROR_INVALID_CALL;
        }
        let Some(asked) = asked else {
            // SAFETY: the program's pointer, not null.
            unsafe { out.write(core::ptr::null_mut()) };
            return DXGI_ERROR_INVALID_CALL;
        };
        if asked.window == 0 {
            return DXGI_ERROR_INVALID_CALL;
        }
        // SAFETY: the program's device.
        let source = match unsafe { device::source(device) } {
            Ok(source) => source,
            Err(why) => return why,
        };
        // SAFETY: as above.
        unsafe { out.write(core::ptr::null_mut()) };
        match SwapChain::make(Held::of(self), source, asked) {
            // SAFETY: as above.
            Ok(chain) => unsafe { hand(Some(&chain), &IDXGISwapChain::IIDS[0], out, E_FAIL) },
            Err(why) => why,
        }
    }
}

impl Object for Factory {
    fn counts(&self) -> &Counts {
        &self.counts
    }

    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        let hidden = self.first && *iid == IDXGIFactory1::IIDS[0];
        self.face.answers(iid, IDXGIFactory7::IIDS).filter(|_| !hidden)
    }
}

dxgi_object!(Factory, _this => None::<&Held<Factory>>);

impl IDXGIFactory::Methods for Factory {
    unsafe fn EnumAdapters(&self, at: u32, out: *mut *mut c_void) -> i32 {
        if out.is_null() {
            return DXGI_ERROR_INVALID_CALL;
        }
        // SAFETY: the program's pointer.
        unsafe { hand(self.adapter(at).as_ref(), &IDXGIAdapter::IIDS[0], out, DXGI_ERROR_NOT_FOUND) }
    }

    unsafe fn MakeWindowAssociation(&self, window: usize, flags: u32) -> i32 {
        if flags & !DXGI_MWA_VALID != 0 {
            return DXGI_ERROR_INVALID_CALL;
        }
        self.windows.associate(window, flags);
        S_OK
    }

    /// (Windows 11 never says which.)
    unsafe fn GetWindowAssociation(&self, out: *mut usize) -> i32 {
        // SAFETY: the program's place, or null.
        unsafe { write(out, 0, DXGI_ERROR_INVALID_CALL) }
    }

    unsafe fn CreateSwapChain(&self, device: *mut c_void, desc: *mut DXGI_SWAP_CHAIN_DESC, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's structure, or null.
        let asked = unsafe { desc.as_ref() }.map(Asked::older);
        // SAFETY: the program's pointers.
        unsafe { self.make(device, asked, out) }
    }

    /// The program's rasterizer stays unused: ours is as good as any.
    unsafe fn CreateSoftwareAdapter(&self, module: usize, out: *mut *mut c_void) -> i32 {
        if out.is_null() || module == 0 {
            return DXGI_ERROR_INVALID_CALL;
        }
        // SAFETY: the program's pointer.
        unsafe { hand(self.warp().as_ref(), &IDXGIAdapter::IIDS[0], out, DXGI_ERROR_NOT_FOUND) }
    }
}

impl IDXGIFactory1::Methods for Factory {
    unsafe fn EnumAdapters1(&self, at: u32, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointer: an adapter's faces are one.
        unsafe { IDXGIFactory::Methods::EnumAdapters(self, at, out) }
    }

    unsafe fn IsCurrent(&self) -> BOOL {
        BOOL::TRUE // adapters stay as they are
    }
}

impl IDXGIFactory2::Methods for Factory {
    unsafe fn IsWindowedStereoEnabled(&self) -> BOOL {
        BOOL::FALSE
    }

    unsafe fn CreateSwapChainForHwnd(&self, device: *mut c_void, window: usize, desc: *const DXGI_SWAP_CHAIN_DESC1, full: *const DXGI_SWAP_CHAIN_FULLSCREEN_DESC, _only: *mut c_void, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's structures, or null.
        let asked = unsafe { desc.as_ref().map(|desc| Asked::newer(window, desc, full.as_ref())) };
        // SAFETY: the program's pointers.
        unsafe { self.make(device, asked, out) }
    }

    /// Windows of Windows's own frameworks, which are not here.
    unsafe fn CreateSwapChainForCoreWindow(&self, _device: *mut c_void, _window: *mut c_void, _desc: *const DXGI_SWAP_CHAIN_DESC1, _only: *mut c_void, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointer, or null.
        unsafe { hand(None::<&Held<SwapChain>>, &IDXGISwapChain1::IIDS[0], out, DXGI_ERROR_UNSUPPORTED) }
    }

    unsafe fn GetSharedResourceAdapterLuid(&self, resource: usize, out: *mut LUID) -> i32 {
        if resource == 0 || out.is_null() { DXGI_ERROR_INVALID_CALL } else { E_FAIL }
    }

    unsafe fn RegisterStereoStatusWindow(&self, window: usize, _message: u32, cookie: *mut u32) -> i32 {
        // SAFETY: the program's number, or null.
        unsafe { self.stereo.add(sys::IsWindow(window) != 0, cookie) }
    }

    unsafe fn RegisterStereoStatusEvent(&self, event: usize, cookie: *mut u32) -> i32 {
        // SAFETY: as above.
        unsafe { self.stereo.add(event != 0, cookie) }
    }

    unsafe fn UnregisterStereoStatus(&self, cookie: u32) {
        self.stereo.remove(cookie);
    }

    unsafe fn RegisterOcclusionStatusWindow(&self, window: usize, _message: u32, cookie: *mut u32) -> i32 {
        // SAFETY: as above.
        unsafe { self.occlusion.add(sys::IsWindow(window) != 0, cookie) }
    }

    unsafe fn RegisterOcclusionStatusEvent(&self, event: usize, cookie: *mut u32) -> i32 {
        // SAFETY: as above.
        unsafe { self.occlusion.add(event != 0, cookie) }
    }

    unsafe fn UnregisterOcclusionStatus(&self, cookie: u32) {
        self.occlusion.remove(cookie);
    }

    /// Pictures for DirectComposition, which is not here.
    unsafe fn CreateSwapChainForComposition(&self, _device: *mut c_void, _desc: *const DXGI_SWAP_CHAIN_DESC1, _only: *mut c_void, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointer, or null.
        unsafe { hand(None::<&Held<SwapChain>>, &IDXGISwapChain1::IIDS[0], out, DXGI_ERROR_UNSUPPORTED) }
    }
}

impl IDXGIFactory3::Methods for Factory {
    unsafe fn GetCreationFlags(&self) -> u32 {
        self.flags
    }
}

impl IDXGIFactory4::Methods for Factory {
    unsafe fn EnumAdapterByLuid(&self, luid: LUID, iid: *const Guid, out: *mut *mut c_void) -> i32 {
        if out.is_null() {
            return DXGI_ERROR_INVALID_CALL;
        }
        let same = |l: &&Listed| (l.luid().LowPart, l.luid().HighPart) == (luid.LowPart, luid.HighPart);
        let warp = adapter::warp();
        let found = self.adapters.iter().chain(&warp).find(same).map(|&listed| Adapter::new(Held::of(self), listed));
        // SAFETY: the program's pointers.
        unsafe { hand(found.as_ref(), iid, out, DXGI_ERROR_NOT_FOUND) }
    }

    unsafe fn EnumWarpAdapter(&self, iid: *const Guid, out: *mut *mut c_void) -> i32 {
        if out.is_null() {
            return DXGI_ERROR_INVALID_CALL;
        }
        // SAFETY: the program's pointers.
        unsafe { hand(self.warp().as_ref(), iid, out, DXGI_ERROR_NOT_FOUND) }
    }
}

impl IDXGIFactory5::Methods for Factory {
    unsafe fn CheckFeatureSupport(&self, feature: DXGI_FEATURE, data: *mut c_void, size: u32) -> i32 {
        if feature != DXGI_FEATURE_PRESENT_ALLOW_TEARING || size as usize != size_of::<BOOL>() {
            return DXGI_ERROR_INVALID_CALL;
        }
        // SAFETY: the program's BOOL, or null.
        unsafe { write(data.cast(), BOOL::TRUE, E_INVALIDARG) }
    }
}

impl IDXGIFactory6::Methods for Factory {
    unsafe fn EnumAdapterByGpuPreference(&self, at: u32, _preference: DXGI_GPU_PREFERENCE, iid: *const Guid, out: *mut *mut c_void) -> i32 {
        if out.is_null() {
            return DXGI_ERROR_INVALID_CALL;
        }
        // SAFETY: the program's pointers.
        unsafe { hand(self.adapter(at).as_ref(), iid, out, DXGI_ERROR_NOT_FOUND) }
    }
}

impl IDXGIFactory7::Methods for Factory {
    unsafe fn RegisterAdaptersChangedEvent(&self, event: usize, cookie: *mut u32) -> i32 {
        // SAFETY: the program's number, or null.
        unsafe { self.changes.add(event != 0, cookie) }
    }

    unsafe fn UnregisterAdaptersChangedEvent(&self, cookie: u32) -> i32 {
        if self.changes.remove(cookie) { S_OK } else { DXGI_ERROR_NOT_FOUND }
    }
}
