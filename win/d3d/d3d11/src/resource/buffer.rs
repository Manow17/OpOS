//! Buffers.

use super::{Priority, check, contents, dxgi_resource};
use crate::child::{Child, Class, child, put, same};
use crate::device::Device;
use crate::memory::Place;
use core::ffi::c_void;
use opos_com::{E_INVALIDARG, S_FALSE};
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::*;
use opos_d3d_abi::{Face, Held, S_OK};
use opos_d3d_common::Lock;

pub struct Buffer {
    pub child: Child,
    face: Face<ID3D11Buffer::Table>,
    dxgi: Face<IDXGIResource1::Table>,
    surface: Face<IDXGISurface2::Table>,
    pub desc: D3D11_BUFFER_DESC,
    priority: Priority,
    /// Where its bytes are, and how often that has changed.
    now: Lock<(u64, Place)>,
}

static TABLE: ID3D11Buffer::Table = ID3D11Buffer::Of::<Buffer>::TABLE;
static DXGI: IDXGIResource1::Table = IDXGIResource1::Of::<Buffer>::TABLE;
static SURFACE: IDXGISurface2::Table = IDXGISurface2::Of::<Buffer>::TABLE;

impl Buffer {
    /// Of a description that was checked.
    pub fn new(device: &Device, desc: &D3D11_BUFFER_DESC, place: Place) -> Held<Buffer> {
        Held::new(|at| Buffer {
            child: Child::new(device),
            face: Face::new(&TABLE, at),
            dxgi: Face::new(&DXGI, at),
            surface: Face::new(&SURFACE, at),
            desc: *desc,
            priority: Priority::new(),
            now: Lock::new((0, place)),
        })
    }

    /// Checks the description and makes what it says. `only`: the program wants
    /// to know, but no buffer.
    ///
    /// # Safety
    /// `data` is null or one, with all of the buffer's bytes.
    pub unsafe fn create(device: &Device, desc: &D3D11_BUFFER_DESC, data: *const D3D11_SUBRESOURCE_DATA, only: bool) -> Result<Held<Buffer>, i32> {
        if !check::buffer(device.level, desc, !data.is_null()) {
            return Err(E_INVALIDARG);
        }
        // SAFETY: the caller's word.
        let data = unsafe { contents::given(data, 1) }?;
        if only {
            return Err(S_FALSE);
        }
        let bytes = desc.ByteWidth;
        let place = device.memory.buffer(bytes.into(), data.is_none()).map_err(|e| device.error(e))?;
        if let Some(data) = data {
            // SAFETY: the caller's word, and a new place of so many bytes.
            unsafe { contents::pointer(&place).copy_from_nonoverlapping(data[0].pSysMem.cast(), bytes as usize) };
        }
        // Without its flag, the stride is nobody's.
        let stride = if desc.MiscFlags & D3D11_RESOURCE_MISC_BUFFER_STRUCTURED != 0 { desc.StructureByteStride } else { 0 };
        Ok(Buffer::new(device, &D3D11_BUFFER_DESC { StructureByteStride: stride, ..*desc }, place))
    }

    /// The serial and the place.
    pub fn now(&self) -> (u64, Place) {
        self.now.lock().clone()
    }

    pub fn serial(&self) -> u64 {
        self.now.lock().0
    }

    /// From now on its bytes are here. (Map with DISCARD.)
    pub fn moved(&self, place: Place) -> u64 {
        let mut now = self.now.lock();
        now.0 += 1;
        // The old place may go back to the memory without our lock.
        let old = core::mem::replace(&mut now.1, place);
        let serial = now.0;
        drop(now);
        drop(old);
        serial
    }

    fn kind(&self) -> D3D11_RESOURCE_DIMENSION {
        D3D11_RESOURCE_DIMENSION_BUFFER
    }

    fn usage(&self) -> u32 {
        super::usage(self.desc.Usage, self.desc.BindFlags)
    }
}

child! { Buffer { face: ID3D11Buffer, dxgi: IDXGIResource1, surface: IDXGISurface2 } }
dxgi_resource! { Buffer }

impl Class for Buffer {
    fn is(table: *const c_void) -> bool {
        same(table, &TABLE)
    }
}

impl ID3D11Buffer::Methods for Buffer {
    unsafe fn GetDesc(&self, desc: *mut D3D11_BUFFER_DESC) {
        // SAFETY: the program's pointer.
        unsafe { put(desc, self.desc) };
    }
}

/// A buffer says that it is a surface: a line of its bytes. (Measured.)
impl IDXGISurface::Methods for Buffer {
    unsafe fn GetDesc(&self, desc: *mut DXGI_SURFACE_DESC) -> i32 {
        // SAFETY: the program's pointer.
        unsafe { put(desc, DXGI_SURFACE_DESC { Width: self.desc.ByteWidth, Height: 1, Format: DXGI_FORMAT_UNKNOWN, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 } }) }
    }
}
impl IDXGISurface1::Methods for Buffer {}
impl IDXGISurface2::Methods for Buffer {}
