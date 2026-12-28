//! Views: which part of a resource, and as what.
//!
//! A view's resource may get other memory behind it (`resource`), so a view
//! keeps where it looks ([`Look`]) and makes the layer's description of it
//! when it is asked.

mod access;
pub(crate) mod check;
mod depth;
mod render;
mod shader;
#[cfg(test)]
mod tests;

pub use access::AccessView;
pub use depth::DepthView;
pub use render::RenderView;
pub use shader::ShaderView;

use crate::resource::Resource;
use opos_d3d_common::Lock;
use opos_gpu::Device;
use opos_gputypes::{Attachment, Buffer, Dimension, Error, Format, Part, VIEW_BYTES, ViewDesc};

/// Where a view looks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    /// Bytes from the buffer's start. `stride` 0: typed by `format`, or raw
    /// with `Unknown`.
    Buffer { offset: u64, size: u64, stride: u32, format: Format },
    /// Of a volume, `layer` and `layers` are slices.
    Texture { format: Format, dimension: Dimension, mip: u32, mips: u32, layer: u32, layers: u32, plane: u8 },
}

/// The subresources behind a view, for hazards and barriers: first and count.
/// A volume's slices are one. All of a buffer is one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Parts {
    pub mips: [u32; 2],
    pub layers: [u32; 2],
    /// Bit 0 colour or depth, bit 1 stencil.
    pub planes: u8,
}

impl Parts {
    /// Whether two views of one resource share a subresource.
    pub fn meet(&self, other: &Parts) -> bool {
        let meet = |a: [u32; 2], b: [u32; 2]| a[0] < b[0] + b[1] && b[0] < a[0] + a[1];
        self.planes & other.planes != 0 && meet(self.mips, other.mips) && meet(self.layers, other.layers)
    }
}

impl Look {
    pub fn parts(&self) -> Parts {
        match *self {
            Look::Buffer { .. } => Parts { mips: [0, 1], layers: [0, 1], planes: 1 },
            Look::Texture { dimension, mip, mips, layer, layers, plane, .. } => {
                let layers = if dimension == Dimension::D3 { [0, 1] } else { [layer, layers] };
                Parts { mips: [mip, mips], layers, planes: 1 << plane }
            }
        }
    }

    /// As the layer wants it, over what the resource is now, and the serial
    /// that this is of.
    pub fn desc(&self, of: &Resource, write: bool, counter: Option<&Buffer>) -> (u64, ViewDesc) {
        match (*self, of) {
            (Look::Buffer { offset, size, stride, format }, Resource::Buffer(b)) => {
                let (serial, place) = b.now();
                let buffer = Buffer { offset: place.buffer.offset + offset, size, memory: place.buffer.memory };
                (serial, ViewDesc::Buffer { buffer, stride, format, write, counter: counter.cloned() })
            }
            (Look::Texture { format, dimension, mip, mips, layer, layers, plane }, Resource::Texture(t)) => {
                let now = t.now();
                let desc = now.picture.map_or(ViewDesc::Null(dimension), |p| ViewDesc::Texture { texture: p.texture, format, dimension, mip, mips, layer, layers, plane, swizzle: [0, 1, 2, 3], write });
                (now.serial, desc)
            }
            // Views are made of the kind that their resource is.
            _ => (0, ViewDesc::Null(Dimension::D2)),
        }
    }

    /// As a target. None: of a buffer, which the layer does not draw into.
    pub fn attachment(&self, of: &Resource) -> Option<Attachment> {
        let (Look::Texture { format, mip, layer, layers, plane, .. }, Resource::Texture(t)) = (*self, of) else { return None };
        let texture = t.now().picture?.texture;
        Some(Attachment { part: Part { texture, mip, layer, plane }, format, layers })
    }
}

/// A view's bytes for the heap, made again when its resource has moved.
#[derive(Default)]
pub struct Packed(Lock<Option<(u64, [u8; VIEW_BYTES])>>);

impl Packed {
    /// `serial`: the resource's now; `make` is asked if it is another one.
    pub fn get(&self, serial: u64, device: &Device, make: impl FnOnce() -> (u64, ViewDesc)) -> Result<[u8; VIEW_BYTES], Error> {
        let mut kept = self.0.lock();
        if let Some((_, bytes)) = kept.as_ref().filter(|(of, _)| *of == serial) {
            return Ok(*bytes);
        }
        let (serial, desc) = make();
        let bytes = device.pack_view(&desc)?;
        *kept = Some((serial, bytes));
        Ok(bytes)
    }
}

/// What every view answers: `resource` is a field of it.
macro_rules! view {
    ($class:ident) => {
        impl opos_d3d_abi::d3d11::ID3D11View::Methods for $class {
            unsafe fn GetResource(&self, out: *mut *mut core::ffi::c_void) {
                // SAFETY: the program's pointer.
                unsafe { self.resource.give(out) };
            }
        }
        impl crate::child::Class for $class {
            fn is(table: *const core::ffi::c_void) -> bool {
                crate::child::same(table, &TABLE)
            }
        }
    };
}
use view;
