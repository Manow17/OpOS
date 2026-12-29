//! What the later contexts have beyond the first one.

use super::clear::Areas;
use super::methods::{Pointer, entry, hold, write};
use super::saved::ContextState;
use super::{Context, Work};
use crate::child::give;
use crate::resource::Resource;
use crate::view::{AccessView, DepthView, Look, RenderView};
use core::ffi::c_void;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::windows::RECT;
use opos_d3d_abi::BOOL;
use opos_gputypes::ClearValue;
use opos_gputypes::shader::Stage;

/// Constant buffers by windows, of each stage.
macro_rules! windows {
    ($($stage:ident $set:ident $get:ident;)+) => { $(
        unsafe fn $set(&self, first: u32, count: u32, buffers: *const Pointer, from: *const u32, many: *const u32) {
            // SAFETY: the program's arrays.
            unsafe { self.set_constants(Stage::$stage, first, count, buffers, Some((from, many))) }
        }
        unsafe fn $get(&self, first: u32, count: u32, buffers: *mut Pointer, from: *mut u32, many: *mut u32) {
            // SAFETY: the program's arrays.
            unsafe { self.get_constants(Stage::$stage, first, count, buffers, (from, many)) }
        }
    )+ };
}

/// A colour as a view's numbers have it.
fn value(view: &AccessView, color: [f32; 4]) -> ClearValue {
    let (Look::Texture { format, .. } | Look::Buffer { format, .. }) = view.look;
    match super::pipeline::whole(format) {
        [true, _] => ClearValue::Bits(color.map(|c| c as u32)),
        [_, true] => ClearValue::Bits(color.map(|c| c as i32 as u32)),
        _ => ClearValue::Float(color),
    }
}

impl ID3D11DeviceContext1::Methods for Context {
    windows! {
        Vertex VSSetConstantBuffers1 VSGetConstantBuffers1;
        Hull HSSetConstantBuffers1 HSGetConstantBuffers1;
        Domain DSSetConstantBuffers1 DSGetConstantBuffers1;
        Geometry GSSetConstantBuffers1 GSGetConstantBuffers1;
        Pixel PSSetConstantBuffers1 PSGetConstantBuffers1;
        Compute CSSetConstantBuffers1 CSGetConstantBuffers1;
    }

    unsafe fn CopySubresourceRegion1(&self, to: Pointer, to_sub: u32, x: u32, y: u32, z: u32, from: Pointer, from_sub: u32, asked: *const D3D11_BOX, _flags: u32) {
        // SAFETY: the program's pointers, here and below.
        unsafe { ID3D11DeviceContext::Methods::CopySubresourceRegion(self, to, to_sub, x, y, z, from, from_sub, asked) };
    }
    unsafe fn UpdateSubresource1(&self, to: Pointer, subresource: u32, asked: *const D3D11_BOX, data: *const c_void, row: u32, slice: u32, _flags: u32) {
        // SAFETY: as above.
        unsafe { self.update(to, subresource, asked, data, row, slice) };
    }
    // Whatever was there may stay.
    unsafe fn DiscardResource(&self, _: Pointer) {}
    unsafe fn DiscardView(&self, _: Pointer) {}
    unsafe fn DiscardView1(&self, _: Pointer, _: *const RECT, _: u32) {}

    unsafe fn SwapDeviceContextState(&self, state: Pointer, previous: *mut Pointer) {
        // SAFETY: as above.
        unsafe { write(previous, 0, core::ptr::null_mut()) };
        // SAFETY: as above.
        let Some(state) = (unsafe { hold::<ContextState>(state) }) else { return };
        let old = self.enter().swap(state);
        if let Some(old) = old.filter(|_| !previous.is_null()) {
            // SAFETY: as above.
            unsafe { give(&old, &ID3DDeviceContextState::IIDS[0], previous) };
        }
    }

    unsafe fn ClearView(&self, view: Pointer, color: *const f32, rects: *const RECT, count: u32) {
        // SAFETY: as above.
        let Some(color) = (unsafe { entry(color.cast::<[f32; 4]>(), 0) }) else { return };
        // SAFETY: as above.
        let areas: Areas = (0..count).filter_map(|i| unsafe { entry(rects, i) }).map(|r| [r.left, r.top, r.right, r.bottom]).collect();
        // SAFETY: as above, for each class of views.
        unsafe {
            if let Some(view) = hold::<RenderView>(view) {
                self.enter().act(move |state, rec| rec.clear_target(state, &view, color, &areas));
            } else if let Some(view) = hold::<AccessView>(view) {
                self.enter().act(move |state, rec| rec.clear_storage(state, &view, value(&view, color), &areas));
            } else if let Some(view) = hold::<DepthView>(view).filter(|v| matches!(&v.resource, Resource::Texture(t) if t.shape.planes == 1)) {
                self.enter().act(move |state, rec| rec.clear_depth(state, &view, Some(color[0]), None, &areas));
            }
        }
    }
}

// Tiles are not there: no device says that it has them.
impl ID3D11DeviceContext2::Methods for Context {
    unsafe fn IsAnnotationEnabled(&self) -> BOOL {
        false.into()
    }
}

impl ID3D11DeviceContext3::Methods for Context {
    /// `event` is set when the GPU has done all of it.
    unsafe fn Flush1(&self, _: D3D11_CONTEXT_TYPE, event: usize) {
        if let Work::Now(rec) = &mut self.enter().inner.work
            && let Ok(point) = rec.submit(None)
            && event != 0
        {
            _ = rec.fence().event(point, event);
        }
    }
    unsafe fn GetHardwareProtectionState(&self, out: *mut BOOL) {
        // SAFETY: as above.
        unsafe { write(out, 0, false.into()) };
    }
}

impl ID3D11DeviceContext4::Methods for Context {}

/// Nobody watches.
impl ID3DUserDefinedAnnotation::Methods for Context {
    unsafe fn BeginEvent(&self, _: *const u16) -> i32 {
        -1
    }
    unsafe fn EndEvent(&self) -> i32 {
        -1
    }
    unsafe fn GetStatus(&self) -> BOOL {
        false.into()
    }
}
