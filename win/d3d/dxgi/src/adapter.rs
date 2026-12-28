//! Adapters: what they are called, what memory they have and which outputs.
//!
//! The software GPU is an ordinary adapter wherever no other one runs
//! geometry shaders, and Windows's WARP by its other name: the same GPU with
//! the flag, no outputs and the figures measured on Windows 11.

use crate::answers::{hand, write};
use crate::events::Events;
use crate::factory::Factory;
use crate::output::Output;
use crate::sys;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{AtomicU64, Ordering};
use opos_com::{E_INVALIDARG, Guid, S_OK, guid};
use opos_d3d_abi::dxgi::*;
use opos_d3d_abi::windows::LUID;
use opos_d3d_abi::{Counts, Face, Held, Object, d3d10};
use opos_d3d_common::Private;
use opos_winabi::gpu as abi;

/// Ours alone: whose pointer this is.
pub(crate) const OWN_ADAPTER: Guid = guid("6f704f53-0d13-4d5e-9c1a-5d4758490002");

const MICROSOFT: u32 = 0x1414;
const BASIC_RENDER: u32 = 0x8C;
/// Of adapters without PCI's numbers: "Op", which nobody has.
const OPOS: u32 = 0x4F70;

/// One entry of a factory's list.
#[derive(Clone, Copy)]
pub struct Listed {
    pub adapter: abi::Adapter,
    /// By WARP's name.
    pub warp: bool,
    /// The screen is its output.
    pub screen: bool,
}

/// All of them, in the order a factory shows them.
pub fn list() -> Vec<Listed> {
    let all = opos_gpu::adapters();
    let (soft, real): (Vec<_>, Vec<_>) = all.into_iter().partition(|a| a.kind == abi::KIND_SOFTWARE);
    let draws = |a: &abi::Adapter| opos_d3d_common::gpu(a.id).is_ok_and(|g| g.device.info().geometry);
    // (Each real one is opened once, and stays open in whoever draws.)
    let ordinary = !real.iter().any(draws);
    let real = real.into_iter().map(|adapter| (adapter, false));
    let soft = soft.into_iter().map(|adapter| (adapter, !ordinary));
    real.chain(soft).map(|(adapter, warp)| Listed { adapter, warp, screen: !warp && (adapter.kind == abi::KIND_SOFTWARE || adapter.flags & abi::ADAPTER_SCREEN != 0) }).collect()
}

/// The software GPU as WARP.
pub fn warp() -> Option<Listed> {
    let adapter = opos_gpu::adapters().into_iter().find(|a| a.kind == abi::KIND_SOFTWARE)?;
    Some(Listed { adapter, warp: true, screen: false })
}

impl Listed {
    /// Lasts while the system runs, like Windows's.
    pub fn luid(&self) -> LUID {
        LUID { LowPart: 0x1_0000 + 2 * self.adapter.id + u32::from(self.warp), HighPart: 0 }
    }

    fn describe(&self) -> DXGI_ADAPTER_DESC3 {
        let a = &self.adapter;
        let mut all = DXGI_ADAPTER_DESC3 { SharedSystemMemory: (sys::physical_memory() / 2) as usize, AdapterLuid: self.luid(), ..Default::default() };
        let software = a.kind == abi::KIND_SOFTWARE;
        let name = |to: &mut [u16; 128], text: &str| to.iter_mut().zip(text.encode_utf16()).for_each(|(to, c)| *to = c);
        all.Flags = DXGI_ADAPTER_FLAG3_ACG_COMPATIBLE | DXGI_ADAPTER_FLAG3_SUPPORT_MONITORED_FENCES | DXGI_ADAPTER_FLAG3_KEYED_MUTEX_CONFORMANCE;
        if self.warp {
            name(&mut all.Description, "Microsoft Basic Render Driver");
            (all.VendorId, all.DeviceId) = (MICROSOFT, BASIC_RENDER);
            all.Flags |= DXGI_ADAPTER_FLAG3_SOFTWARE;
        } else {
            if software {
                name(&mut all.Description, "OpOS Software GPU");
            } else {
                all.Description[..a.name.len()].copy_from_slice(&a.name);
            }
            (all.VendorId, all.DeviceId, all.Revision) = (a.vendor, a.device, a.revision);
            if a.vendor == 0 {
                (all.VendorId, all.DeviceId) = (OPOS, a.kind);
            }
            // Games refuse to start without any: what a program may take.
            all.DedicatedVideoMemory = a.memory as usize;
        }
        if software {
            all.GraphicsPreemptionGranularity = DXGI_GRAPHICS_PREEMPTION_INSTRUCTION_BOUNDARY;
            all.ComputePreemptionGranularity = DXGI_COMPUTE_PREEMPTION_INSTRUCTION_BOUNDARY;
        }
        all
    }
}

pub struct Adapter {
    face: Face<IDXGIAdapter4::Table>,
    counts: Counts,
    private: Private,
    factory: Held<Factory>,
    listed: Listed,
    /// Bytes the program asked to keep.
    reserved: AtomicU64,
    budget: Events,
    teardown: Events,
}

impl Adapter {
    pub(crate) fn new(factory: Held<Factory>, listed: Listed) -> Held<Adapter> {
        Held::new(|this| Adapter {
            face: Face::new(&IDXGIAdapter4::Of::<Adapter>::TABLE, this),
            counts: Counts::new(),
            private: Private::new(),
            factory,
            listed,
            reserved: AtomicU64::new(0),
            budget: Events::default(),
            teardown: Events::default(),
        })
    }

    /// The layer's number of it.
    pub fn id(&self) -> u32 {
        self.listed.adapter.id
    }

    /// Whether the program sees it as Windows's software adapter.
    pub fn is_warp(&self) -> bool {
        self.listed.warp
    }

    pub fn luid(&self) -> LUID {
        self.listed.luid()
    }

    pub(crate) fn has_screen(&self) -> bool {
        self.listed.screen
    }

    /// Its output for a monitor of user32's.
    pub(crate) fn output_of(&self, monitor: usize) -> Option<Held<Output>> {
        let all = if self.has_screen() { crate::output::monitors() } else { Vec::new() };
        all.contains(&monitor).then(|| Output::new(Held::of(self), monitor))
    }
}

impl Object for Adapter {
    fn counts(&self) -> &Counts {
        &self.counts
    }

    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        self.face.answers(iid, IDXGIAdapter4::IIDS).or_else(|| self.face.answers(iid, &[OWN_ADAPTER]))
    }
}

dxgi_object!(Adapter, this => Some(&this.factory));

/// Copies the fields that the older descriptions have too.
macro_rules! described {
    ($this:ident, $out:ident, $ty:ident { $($more:ident),* }) => {{
        let all = $this.listed.describe();
        let desc = $ty {
            Description: all.Description,
            VendorId: all.VendorId,
            DeviceId: all.DeviceId,
            SubSysId: all.SubSysId,
            Revision: all.Revision,
            DedicatedVideoMemory: all.DedicatedVideoMemory,
            DedicatedSystemMemory: all.DedicatedSystemMemory,
            SharedSystemMemory: all.SharedSystemMemory,
            AdapterLuid: all.AdapterLuid,
            $($more: all.$more),*
        };
        // SAFETY: the program's structure, or null.
        unsafe { write($out, desc, E_INVALIDARG) }
    }};
}

impl IDXGIAdapter::Methods for Adapter {
    unsafe fn EnumOutputs(&self, output: u32, out: *mut *mut c_void) -> i32 {
        if out.is_null() {
            return E_INVALIDARG;
        }
        let all = if self.listed.screen { crate::output::monitors() } else { Vec::new() };
        let made = all.get(output as usize).map(|&monitor| Output::new(Held::of(self), monitor));
        // SAFETY: the program's pointer, not null.
        unsafe { hand(made.as_ref(), &IDXGIOutput::IIDS[0], out, DXGI_ERROR_NOT_FOUND) }
    }

    unsafe fn GetDesc(&self, desc: *mut DXGI_ADAPTER_DESC) -> i32 {
        described!(self, desc, DXGI_ADAPTER_DESC {})
    }

    /// Only Direct3D 10's devices are asked about here, by its rules.
    unsafe fn CheckInterfaceSupport(&self, name: *const Guid, version: *mut i64) -> i32 {
        // SAFETY: the program's GUID, or null.
        let Some(name) = (unsafe { name.as_ref() }) else { return DXGI_ERROR_INVALID_CALL };
        if ![IDXGIDevice::IIDS[0], d3d10::ID3D10Device::IIDS[0], d3d10::ID3D10Device1::IIDS[0]].contains(name) {
            return DXGI_ERROR_UNSUPPORTED;
        }
        // SAFETY: the program's number, or null.
        if let Some(version) = unsafe { version.as_mut() } {
            *version = (10 << 48) | (26100 << 16) | 1; // the Windows we say to be: 10.0.26100.1
        }
        S_OK
    }
}

impl IDXGIAdapter1::Methods for Adapter {
    unsafe fn GetDesc1(&self, desc: *mut DXGI_ADAPTER_DESC1) -> i32 {
        let mut one = DXGI_ADAPTER_DESC1::default();
        let answer = {
            let one = &mut one as *mut _;
            described!(self, one, DXGI_ADAPTER_DESC1 { Flags })
        };
        one.Flags &= DXGI_ADAPTER_FLAG_SOFTWARE; // the newer ones are DESC3's
        // SAFETY: the program's structure, or null.
        if answer == S_OK { unsafe { write(desc, one, E_INVALIDARG) } } else { answer }
    }
}

impl IDXGIAdapter2::Methods for Adapter {
    unsafe fn GetDesc2(&self, desc: *mut DXGI_ADAPTER_DESC2) -> i32 {
        let mut two = DXGI_ADAPTER_DESC2::default();
        let answer = {
            let two = &mut two as *mut _;
            described!(self, two, DXGI_ADAPTER_DESC2 { Flags, GraphicsPreemptionGranularity, ComputePreemptionGranularity })
        };
        two.Flags &= DXGI_ADAPTER_FLAG_SOFTWARE;
        // SAFETY: the program's structure, or null.
        if answer == S_OK { unsafe { write(desc, two, E_INVALIDARG) } } else { answer }
    }
}

/// DXGI_QUERY_VIDEO_MEMORY_INFO.
#[repr(C)]
#[derive(Default)]
struct VideoMemory {
    budget: u64,
    used: u64,
    reservable: u64,
    reserved: u64,
}

impl IDXGIAdapter3::Methods for Adapter {
    unsafe fn RegisterHardwareContentProtectionTeardownStatusEvent(&self, event: usize, cookie: *mut u32) -> i32 {
        // SAFETY: the program's number, or null.
        unsafe { self.teardown.add(event != 0, cookie) }
    }

    unsafe fn UnregisterHardwareContentProtectionTeardownStatus(&self, cookie: u32) {
        self.teardown.remove(cookie);
    }

    unsafe fn QueryVideoMemoryInfo(&self, node: u32, group: DXGI_MEMORY_SEGMENT_GROUP, info: *mut c_void) -> i32 {
        if node != 0 || group > DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL {
            return E_INVALIDARG;
        }
        let budget = self.listed.adapter.memory;
        let mut now = VideoMemory::default();
        // All of a software GPU's and an integrated one's memory is near.
        if group == DXGI_MEMORY_SEGMENT_GROUP_LOCAL {
            now = VideoMemory { budget, used: 0, reservable: budget / 2, reserved: self.reserved.load(Ordering::Relaxed) };
        }
        // SAFETY: the program's structure, or null.
        unsafe { write(info.cast(), now, E_INVALIDARG) }
    }

    unsafe fn SetVideoMemoryReservation(&self, node: u32, group: DXGI_MEMORY_SEGMENT_GROUP, bytes: u64) -> i32 {
        let most = if group == DXGI_MEMORY_SEGMENT_GROUP_LOCAL { self.listed.adapter.memory / 2 } else { 0 };
        // (WARP refuses every one.)
        if node != 0 || group > DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL || bytes > most || self.listed.warp {
            return E_INVALIDARG;
        }
        if group == DXGI_MEMORY_SEGMENT_GROUP_LOCAL {
            self.reserved.store(bytes, Ordering::Relaxed);
        }
        S_OK
    }

    /// The budget is what one program may have, and stays so.
    unsafe fn RegisterVideoMemoryBudgetChangeNotificationEvent(&self, event: usize, cookie: *mut u32) -> i32 {
        // SAFETY: the program's number, or null.
        unsafe { self.budget.add(event != 0, cookie) }
    }

    unsafe fn UnregisterVideoMemoryBudgetChangeNotification(&self, cookie: u32) {
        self.budget.remove(cookie);
    }
}

impl IDXGIAdapter4::Methods for Adapter {
    unsafe fn GetDesc3(&self, desc: *mut DXGI_ADAPTER_DESC3) -> i32 {
        // SAFETY: the program's structure, or null.
        unsafe { write(desc, self.listed.describe(), E_INVALIDARG) }
    }
}
