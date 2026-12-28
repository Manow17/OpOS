//! The device: its faces, and what its children share. `methods.rs` has what
//! programs call; what they ask for is checked and made in the children's own
//! modules.

mod caps;
mod methods;

use crate::context::Context;
use crate::guard::{Guard, multithread};
use crate::memory::Memory;
use crate::resource::Upload;
use crate::state::States;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::AtomicU32;
use opos_com::{E_INVALIDARG, E_OUTOFMEMORY, Guid};
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::*;
use opos_d3d_abi::{Counts, Face, Held, Object, S_OK};
use opos_d3d_common::{Gpu, Lock, Private};
use opos_d3d_dxgi::{Adapter, Com, IDrawsSource, Settings};
use opos_gputypes::Error;
use opos_winabi::gpu as abi;

pub struct Device {
    counts: Counts,
    face: Face<ID3D11Device5::Table>,
    dxgi: Face<IDXGIDevice4::Table>,
    multithread: Face<ID3D11Multithread::Table>,
    source: Face<IDrawsSource::Table>,
    pub gpu: Arc<Gpu>,
    /// D3D_FEATURE_LEVEL.
    pub level: u32,
    /// What it was made with: D3D11_CREATE_DEVICE_FLAG.
    pub flags: u32,
    data: Private,
    pub memory: Memory,
    pub(crate) states: States,
    /// First contents of textures, which the immediate context puts in front
    /// of its next list.
    pub uploads: Lock<Vec<Upload>>,
    /// Which holds this device, until the program lets go of it.
    context: Lock<Option<Held<Context>>>,
    pub guard: Guard,
    raise: AtomicU32,
    adapter: Held<Adapter>,
    /// IDXGIDevice1's, which its swap chains read.
    pub settings: Arc<Settings>,
}

static TABLE: ID3D11Device5::Table = ID3D11Device5::Of::<Device>::TABLE;
static DXGI: IDXGIDevice4::Table = IDXGIDevice4::Of::<Device>::TABLE;
static MULTITHREAD: ID3D11Multithread::Table = ID3D11Multithread::Of::<Device>::TABLE;
static SOURCE: IDrawsSource::Table = IDrawsSource::Of::<Device>::TABLE;

impl Device {
    /// `gpu`: the adapter's.
    pub fn new(adapter: Held<Adapter>, gpu: Arc<Gpu>, level: u32, flags: u32) -> Held<Device> {
        let memory = Memory::new(&gpu.pool);
        let device = Held::new(|at| Device {
            counts: Counts::new(),
            face: Face::new(&TABLE, at),
            dxgi: Face::new(&DXGI, at),
            multithread: Face::new(&MULTITHREAD, at),
            source: Face::new(&SOURCE, at),
            gpu,
            level,
            flags,
            data: Private::new(),
            memory,
            states: States::default(),
            uploads: Lock::default(),
            context: Lock::default(),
            guard: Guard::new(false),
            raise: AtomicU32::new(0),
            adapter,
            settings: Arc::default(),
        });
        *device.context.lock() = Some(Context::new(&device, false));
        device
    }

    /// The immediate context. None once the program has let go of the device.
    pub fn context(&self) -> Option<Held<Context>> {
        self.context.lock().clone()
    }

    /// The factory its adapter comes from.
    pub(crate) fn factory(&self) -> Result<Com, i32> {
        let mut out = core::ptr::null_mut();
        // SAFETY: the counts that the objects give, and an interface by its number.
        unsafe {
            let adapter = Com::owned(self.adapter.give(&IDXGIAdapter::IIDS[0]).unwrap_or_default()).ok_or(E_INVALIDARG)?;
            let table = &**adapter.pointer().cast::<*const IDXGIObject::Table>();
            let code = (table.GetParent)(adapter.pointer(), &IDXGIFactory::IIDS[0], &mut out);
            Com::owned(out).ok_or(code)
        }
    }

    /// S_OK, or why the device is lost.
    pub fn removed(&self) -> i32 {
        match self.gpu.device.lost().map(|l| l.state) {
            None => S_OK,
            Some(abi::DEVICE_HUNG) => DXGI_ERROR_DEVICE_HUNG,
            Some(abi::DEVICE_GONE) => DXGI_ERROR_DEVICE_REMOVED,
            Some(_) => DXGI_ERROR_DEVICE_RESET,
        }
    }

    /// The HRESULT for an error of the layer's.
    pub fn error(&self, error: Error) -> i32 {
        match error {
            Error::NoMemory => E_OUTOFMEMORY,
            Error::Lost => self.removed(),
            _ => E_INVALIDARG,
        }
    }

    fn guard(&self) -> &Guard {
        &self.guard
    }
}

impl Object for Device {
    fn counts(&self) -> &Counts {
        &self.counts
    }
    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        self.face
            .answers(iid, ID3D11Device5::IIDS)
            .or_else(|| self.dxgi.answers(iid, IDXGIDevice4::IIDS))
            .or_else(|| self.multithread.answers(iid, ID3D11Multithread::IIDS))
            .or_else(|| self.source.answers(iid, IDrawsSource::IIDS))
    }
    /// No child is held by the program any more: what the context has bound
    /// goes, and with it the holds on this device.
    fn released(&self) {
        let context = self.context.lock().take();
        if let Some(context) = context {
            context.close();
        }
    }
}

multithread! { Device }
