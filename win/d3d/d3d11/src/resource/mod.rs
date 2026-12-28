//! Buffers and textures: what a program wrote about them, and where they
//! are now.
//!
//! The object stays and its memory may change: Map with DISCARD gives a
//! buffer another place, Present gives a back buffer another picture. Each
//! change has a new `serial`, by which views and contexts notice.

mod buffer;
mod check;
mod contents;
mod linear;
#[cfg(test)]
mod tests;
mod texture;

pub use buffer::Buffer;
pub use linear::{Linear, Rows, Upload};
pub use texture::{Desc, Now, Texture};

use crate::child::{self, of};
use crate::device::Device;
use core::ffi::c_void;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_d3d_abi::Held;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::*;

/// A buffer or a texture that something of ours holds.
#[derive(Clone)]
pub enum Resource {
    Buffer(Held<Buffer>),
    Texture(Held<Texture>),
}

impl Resource {
    /// What a program's ID3D11Resource is; None for null or a stranger.
    ///
    /// # Safety
    /// `pointer` is null or an interface of a living object.
    pub unsafe fn of(pointer: *mut c_void) -> Option<Resource> {
        // SAFETY: the caller's word.
        unsafe { of::<Texture>(pointer).map(|t| Resource::Texture(Held::of(t))).or_else(|| of::<Buffer>(pointer).map(|b| Resource::Buffer(Held::of(b)))) }
    }

    pub fn device(&self) -> &Device {
        match self {
            Resource::Buffer(b) => b.child.device(),
            Resource::Texture(t) => t.child.device(),
        }
    }

    /// Changes when it gets other memory.
    pub fn serial(&self) -> u64 {
        match self {
            Resource::Buffer(b) => b.serial(),
            Resource::Texture(t) => t.serial(),
        }
    }

    /// Whether both are one object.
    pub fn is(&self, other: &Resource) -> bool {
        match (self, other) {
            (Resource::Buffer(a), Resource::Buffer(b)) => core::ptr::eq(&**a, &**b),
            (Resource::Texture(a), Resource::Texture(b)) => core::ptr::eq(&**a, &**b),
            _ => false,
        }
    }

    /// `D3D11_BIND_FLAG`s.
    pub fn bind(&self) -> u32 {
        match self {
            Resource::Buffer(b) => b.desc.BindFlags,
            Resource::Texture(t) => t.desc.bind,
        }
    }

    /// GetResource.
    ///
    /// # Safety
    /// `out` is null or takes a pointer.
    pub(crate) unsafe fn give(&self, out: *mut *mut c_void) {
        // SAFETY: the caller's word.
        unsafe {
            match self {
                Resource::Buffer(b) => child::give(b, &ID3D11Resource::IIDS[0], out),
                Resource::Texture(t) => child::give(t, &ID3D11Resource::IIDS[0], out),
            }
        };
    }
}

/// `SetEvictionPriority`'s number; it changes nothing.
struct Priority(AtomicU32);

impl Priority {
    const fn new() -> Priority {
        const NORMAL: u32 = 0x7800_0000;
        Priority(AtomicU32::new(NORMAL))
    }

    fn set(&self, priority: u32) {
        self.0.store(priority, Ordering::Relaxed);
    }

    fn get(&self) -> u32 {
        self.0.load(Ordering::Relaxed)
    }
}

/// What it is for, as DXGI has it: how the processor sees it, and
/// `D3D11_BIND_FLAG`s.
fn usage(usage: D3D11_USAGE, bind: u32) -> u32 {
    let mut out = match usage {
        D3D11_USAGE_DYNAMIC => DXGI_CPU_ACCESS_DYNAMIC,
        D3D11_USAGE_STAGING => DXGI_CPU_ACCESS_SCRATCH,
        _ => DXGI_CPU_ACCESS_NONE,
    };
    for (bit, dxgi) in [(D3D11_BIND_SHADER_RESOURCE, DXGI_USAGE_SHADER_INPUT), (D3D11_BIND_RENDER_TARGET, DXGI_USAGE_RENDER_TARGET_OUTPUT), (D3D11_BIND_UNORDERED_ACCESS, DXGI_USAGE_UNORDERED_ACCESS)] {
        if bind & bit != 0 {
            out |= dxgi;
        }
    }
    out
}

/// What a buffer and a texture say as DXGI's resources and surfaces. The
/// class has `child`, `priority`, `kind()` and `usage()`.
macro_rules! dxgi_resource {
    ($class:ident) => {
        impl IDXGIObject::Methods for $class {
            crate::child::private_data!(self, self.child.data);
            unsafe fn GetParent(&self, iid: *const opos_com::Guid, out: *mut *mut c_void) -> i32 {
                // SAFETY: the program's pointers.
                unsafe { IDXGIDeviceSubObject::Methods::GetDevice(self, iid, out) }
            }
        }
        impl IDXGIDeviceSubObject::Methods for $class {
            unsafe fn GetDevice(&self, iid: *const opos_com::Guid, out: *mut *mut c_void) -> i32 {
                // SAFETY: the program's pointers.
                unsafe { crate::child::ask(self.child.device(), iid, out) }
            }
        }
        impl IDXGIResource::Methods for $class {
            unsafe fn GetUsage(&self, out: *mut u32) -> i32 {
                // SAFETY: the program's pointer.
                unsafe { crate::child::put(out, self.usage()) }
            }
            unsafe fn SetEvictionPriority(&self, priority: u32) -> i32 {
                self.priority.set(priority);
                S_OK
            }
            unsafe fn GetEvictionPriority(&self, out: *mut u32) -> i32 {
                // SAFETY: the program's pointer.
                unsafe { crate::child::put(out, self.priority.get()) }
            }
        }
        impl IDXGIResource1::Methods for $class {}
        impl ID3D11Resource::Methods for $class {
            unsafe fn GetType(&self, out: *mut D3D11_RESOURCE_DIMENSION) {
                // SAFETY: the program's pointer.
                unsafe { crate::child::put(out, self.kind()) };
            }
            unsafe fn SetEvictionPriority(&self, priority: u32) {
                self.priority.set(priority);
            }
            unsafe fn GetEvictionPriority(&self) -> u32 {
                self.priority.get()
            }
        }
    };
}
use dxgi_resource;
