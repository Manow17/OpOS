//! What programs call. Each method finds the objects behind the pointers and
//! hands them on; numbers that name slots there are not make it do nothing.

use super::Context;
use super::clear::Areas;
use super::copy::{Laid, Region, region};
use super::deferred::CommandList;
use super::draw::Draw;
use super::hazard::{COMPUTE, GRAPHICS, Outputs};
use super::slots::Slots;
use super::state::{Constants, Given, Indices, State, Vertices, part};
use super::{Inner, Work};
use crate::child::{self, Class, of};
use crate::layout::InputLayout;
use crate::query::Query;
use crate::resource::{Buffer, Resource, Texture};
use crate::shader::Shader;
use crate::state::{BlendState, DepthState, RasterState, SamplerState};
use crate::view::{AccessView, DepthView, RenderView, ShaderView};
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_com::{E_INVALIDARG, S_OK};
use opos_d3d_abi::common::{D3D_FEATURE_LEVEL_11_1, D3D_PRIMITIVE_TOPOLOGY};
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::dxgi::{DXGI_ERROR_INVALID_CALL, DXGI_FORMAT};
use opos_d3d_abi::windows::RECT;
use opos_d3d_abi::{BOOL, Held, Object};
use opos_gputypes::ClearValue;
use opos_gputypes::shader::Stage;

pub type Pointer = *mut c_void;
/// All constants there are: of a buffer bound without a window.
const ALL_CONSTANTS: u32 = D3D11_REQ_CONSTANT_BUFFER_ELEMENT_COUNT;

/// A hold on what a pointer names; None: nothing of ours.
///
/// # Safety
/// `pointer` is null or an interface of a living object.
pub unsafe fn hold<T: Class>(pointer: Pointer) -> Option<Held<T>> {
    // SAFETY: the caller's word.
    unsafe { of::<T>(pointer) }.map(Held::of)
}

/// Element `at` of a program's array; None: there is no array.
///
/// # Safety
/// `array` is null or has it.
pub unsafe fn entry<T: Copy>(array: *const T, at: u32) -> Option<T> {
    // SAFETY: the caller's word; it need not lie on whole words.
    (!array.is_null()).then(|| unsafe { array.add(at as usize).read_unaligned() })
}

/// Writes element `at` of an array that is there.
///
/// # Safety
/// `array` is null or has room for it.
pub unsafe fn write<T>(array: *mut T, at: u32, value: T) {
    if !array.is_null() {
        // SAFETY: the caller's word.
        unsafe { array.add(at as usize).write_unaligned(value) };
    }
}

fn fits(first: u32, count: u32, slots: u32) -> bool {
    first.checked_add(count).is_some_and(|end| end <= slots)
}


impl Context {
    /// Binds a row of things.
    ///
    /// # Safety
    /// `at(i)` can be called for all `i` below `count`.
    unsafe fn bind<T: Clone + Send + Sync + 'static>(&self, count: u32, at: impl Fn(u32) -> Option<T>, set: impl Fn(&mut State, Given<T>) + Send + Sync + 'static) {
        let mut entered = self.enter();
        let mut given = (0..count).map(at);
        if let Inner { state, work: Work::Now(_), .. } = &mut *entered.inner {
            return set(state, &mut given);
        }
        let given: Vec<_> = given.collect();
        entered.set(move |state| set(state, &mut given.iter().cloned()));
    }

    unsafe fn set_shader(&self, stage: Stage, shader: Pointer) {
        // SAFETY: the program's pointer.
        let shader = unsafe { hold::<Shader>(shader) }.filter(|s| s.stage == stage);
        self.enter().set(move |state| state.set_shader(stage, shader.clone()));
    }

    unsafe fn set_views(&self, stage: Stage, first: u32, count: u32, views: *const Pointer) {
        if fits(first, count, D3D11_COMMONSHADER_INPUT_RESOURCE_SLOT_COUNT) {
            // SAFETY: the program's array.
            unsafe { self.bind(count, |i| hold::<ShaderView>(entry(views, i)?), move |state, new| state.set_views(stage, first, new)) };
        }
    }

    unsafe fn set_samplers(&self, stage: Stage, first: u32, count: u32, samplers: *const Pointer) {
        if fits(first, count, D3D11_COMMONSHADER_SAMPLER_SLOT_COUNT) {
            // SAFETY: the program's array.
            unsafe { self.bind(count, |i| hold::<SamplerState>(entry(samplers, i)?), move |state, new| state.set_samplers(stage, first, new)) };
        }
    }

    /// `windows`: the first constant and how many, of each.
    ///
    /// # Safety
    /// The arrays are null or `count` long, and what they name lives.
    pub unsafe fn set_constants(&self, stage: Stage, first: u32, count: u32, buffers: *const Pointer, windows: Option<(*const u32, *const u32)>) {
        if !fits(first, count, D3D11_COMMONSHADER_CONSTANT_BUFFER_API_SLOT_COUNT) {
            return;
        }
        // SAFETY: the program's arrays.
        let window = |i| unsafe { windows.and_then(|(from, many)| Some((entry(from, i)?, entry(many, i)?))) };
        // Both or none, and in sixteens; else the call does nothing.
        if windows.is_some_and(|(from, many)| from.is_null() != many.is_null()) {
            return;
        }
        if (0..count).filter_map(window).any(|(from, many)| from % 16 != 0 || many % 16 != 0 || many > ALL_CONSTANTS) {
            return;
        }
        let one = |i| {
            // SAFETY: as above.
            let buffer = unsafe { hold::<Buffer>(entry(buffers, i)?) }?;
            let (first, count) = window(i).unwrap_or((0, ALL_CONSTANTS));
            Some(Constants { buffer, first, count })
        };
        // SAFETY: as above.
        unsafe { self.bind(count, one, move |state, new| state.set_constants(stage, first, new)) };
    }

    // ----------------------------------------------- what is there ----

    /// Of a row of slots, what `count` from `first` on have.
    unsafe fn give<T, const N: usize, O: Object>(slots: &Slots<T, N>, what: impl Fn(&T) -> &Held<O>, iid: &opos_com::Guid, first: u32, count: u32, out: *mut Pointer)
    where
        T: super::slots::Same,
    {
        for i in 0..if out.is_null() { 0 } else { count } {
            let there = first.checked_add(i).and_then(|at| slots.get(at));
            // SAFETY: the program's array has `count`.
            unsafe { child::give_some(there.map(&what), iid, out.add(i as usize)) };
        }
    }

    unsafe fn get_shader(&self, stage: Stage, iid: &opos_com::Guid, out: *mut Pointer, classes: *mut u32) {
        // SAFETY: the program's pointers. No shader has classes.
        unsafe {
            child::give_some(self.enter().state().stage(stage).shader.as_ref(), iid, out);
            write(classes, 0, 0);
        }
    }

    unsafe fn get_views(&self, stage: Stage, first: u32, count: u32, out: *mut Pointer) {
        // SAFETY: the program's array.
        unsafe { Context::give(&self.enter().state().stage(stage).views, |v| v, &ID3D11ShaderResourceView::IIDS[0], first, count, out) };
    }

    unsafe fn get_samplers(&self, stage: Stage, first: u32, count: u32, out: *mut Pointer) {
        // SAFETY: the program's array.
        unsafe { Context::give(&self.enter().state().stage(stage).samplers, |s| s, &ID3D11SamplerState::IIDS[0], first, count, out) };
    }

    ///
    /// # Safety
    /// The arrays are null or `count` long, and what they name lives.
    pub unsafe fn get_constants(&self, stage: Stage, first: u32, count: u32, out: *mut Pointer, windows: (*mut u32, *mut u32)) {
        let entered = self.enter();
        let slots = &entered.state().stage(stage).constants;
        // SAFETY: the program's arrays.
        unsafe {
            Context::give(slots, |c| &c.buffer, &ID3D11Buffer::IIDS[0], first, count, out);
            for i in 0..count {
                let (first, many) = first.checked_add(i).and_then(|at| slots.get(at)).map_or((0, ALL_CONSTANTS), |c| (c.first, c.count));
                write(windows.0, i, first);
                write(windows.1, i, many);
            }
        }
    }

    // --------------------------------------------- output merger ----

    /// Slots of storage: 8 before level 11.1.
    fn access_slots(&self) -> u32 {
        if self.child.device().level >= D3D_FEATURE_LEVEL_11_1 { D3D11_1_UAV_SLOT_COUNT } else { 8 }
    }

    /// `targets`, `storage`: none leaves what is there.
    unsafe fn set_outputs(&self, targets: Option<(u32, *const Pointer, Pointer)>, storage: Option<(u32, u32, *const Pointer, *const u32)>) {
        if targets.is_some_and(|(count, ..)| count > D3D11_SIMULTANEOUS_RENDER_TARGET_COUNT) {
            return;
        }
        // Slots that are not there are left out.
        let storage = storage.map(|(first, count, views, counts)| (first, count.min(self.access_slots().saturating_sub(first)), views, counts));
        // SAFETY: the program's arrays.
        let (outputs, views) = unsafe {
            let outputs = targets.map(|(count, views, depth)| ((0..count).map(|i| hold::<RenderView>(entry(views, i)?)).collect::<Vec<_>>(), hold::<DepthView>(depth)));
            (outputs, storage.map(|(first, count, views, _)| (first, (0..count).map(|i| hold::<AccessView>(entry(views, i)?)).collect::<Vec<_>>())))
        };
        let mut entered = self.enter();
        if let Some((_, views)) = &views {
            // SAFETY: as above.
            unsafe { entered.counters(views, storage.map_or(core::ptr::null(), |(.., counts)| counts)) };
        }
        entered.set(move |state| {
            let outputs = outputs.as_ref().map(|(targets, depth)| Outputs { targets: targets.clone(), depth: depth.clone() });
            state.set_outputs(outputs, views.clone());
        });
    }

    unsafe fn copy_region(&self, to: Pointer, to_sub: u32, at: [u32; 3], from: Pointer, from_sub: u32, asked: Option<Region>) {
        // SAFETY: the program's pointers.
        let (Some(to), Some(from)) = (unsafe { Resource::of(to) }, unsafe { Resource::of(from) }) else { return };
        self.enter().act(move |state, rec| rec.copy(state, (&to, to_sub), at, (&from, from_sub), asked));
    }

    pub(super) unsafe fn update(&self, to: Pointer, subresource: u32, asked: *const D3D11_BOX, data: *const c_void, row: u32, slice: u32) {
        // SAFETY: the program's pointers.
        let (Some(to), asked) = (unsafe { Resource::of(to) }, unsafe { entry(asked, 0) }) else { return };
        let asked = asked.map(|b| region(&b));
        if data.is_null() {
            return;
        }
        // SAFETY: as above.
        let Some(new) = (unsafe { Laid::take(&to, subresource, asked, data.cast(), row, slice) }) else { return };
        self.enter().act(move |state, rec| rec.update(state, &to, subresource, asked, &new));
    }
}

/// The methods that each stage has for itself.
macro_rules! stages {
    ($( $stage:ident($shader:ident): $set:ident $get:ident $set_views:ident $get_views:ident $set_samplers:ident $get_samplers:ident $set_constants:ident $get_constants:ident; )+) => { $(
        unsafe fn $set(&self, shader: Pointer, _: *const Pointer, _: u32) {
            // SAFETY: the program's pointers, here and in the others.
            unsafe { self.set_shader(Stage::$stage, shader) }
        }
        unsafe fn $get(&self, shader: *mut Pointer, _: *mut Pointer, classes: *mut u32) {
            // SAFETY: as above.
            unsafe { self.get_shader(Stage::$stage, &$shader::IIDS[0], shader, classes) }
        }
        unsafe fn $set_views(&self, first: u32, count: u32, views: *const Pointer) {
            // SAFETY: as above.
            unsafe { self.set_views(Stage::$stage, first, count, views) }
        }
        unsafe fn $get_views(&self, first: u32, count: u32, views: *mut Pointer) {
            // SAFETY: as above.
            unsafe { self.get_views(Stage::$stage, first, count, views) }
        }
        unsafe fn $set_samplers(&self, first: u32, count: u32, samplers: *const Pointer) {
            // SAFETY: as above.
            unsafe { self.set_samplers(Stage::$stage, first, count, samplers) }
        }
        unsafe fn $get_samplers(&self, first: u32, count: u32, samplers: *mut Pointer) {
            // SAFETY: as above.
            unsafe { self.get_samplers(Stage::$stage, first, count, samplers) }
        }
        unsafe fn $set_constants(&self, first: u32, count: u32, buffers: *const Pointer) {
            // SAFETY: as above.
            unsafe { self.set_constants(Stage::$stage, first, count, buffers, None) }
        }
        unsafe fn $get_constants(&self, first: u32, count: u32, buffers: *mut Pointer) {
            // SAFETY: as above.
            unsafe { self.get_constants(Stage::$stage, first, count, buffers, Default::default()) }
        }
    )+ };
}

impl ID3D11DeviceContext::Methods for Context {
    stages! {
        Vertex(ID3D11VertexShader): VSSetShader VSGetShader VSSetShaderResources VSGetShaderResources VSSetSamplers VSGetSamplers VSSetConstantBuffers VSGetConstantBuffers;
        Hull(ID3D11HullShader): HSSetShader HSGetShader HSSetShaderResources HSGetShaderResources HSSetSamplers HSGetSamplers HSSetConstantBuffers HSGetConstantBuffers;
        Domain(ID3D11DomainShader): DSSetShader DSGetShader DSSetShaderResources DSGetShaderResources DSSetSamplers DSGetSamplers DSSetConstantBuffers DSGetConstantBuffers;
        Geometry(ID3D11GeometryShader): GSSetShader GSGetShader GSSetShaderResources GSGetShaderResources GSSetSamplers GSGetSamplers GSSetConstantBuffers GSGetConstantBuffers;
        Pixel(ID3D11PixelShader): PSSetShader PSGetShader PSSetShaderResources PSGetShaderResources PSSetSamplers PSGetSamplers PSSetConstantBuffers PSGetConstantBuffers;
        Compute(ID3D11ComputeShader): CSSetShader CSGetShader CSSetShaderResources CSGetShaderResources CSSetSamplers CSGetSamplers CSSetConstantBuffers CSGetConstantBuffers;
    }

    // ------------------------------------------- input assembler ----

    unsafe fn IASetInputLayout(&self, layout: Pointer) {
        // SAFETY: the program's pointers, here and below.
        let layout = unsafe { hold::<InputLayout>(layout) };
        self.enter().set(move |state| {
            state.layout = layout.clone();
            state.changed |= part::LAYOUT;
        });
    }
    unsafe fn IAGetInputLayout(&self, out: *mut Pointer) {
        // SAFETY: as above.
        unsafe { child::give_some(self.enter().state().layout.as_ref(), &ID3D11InputLayout::IIDS[0], out) };
    }
    unsafe fn IASetVertexBuffers(&self, first: u32, count: u32, buffers: *const Pointer, strides: *const u32, offsets: *const u32) {
        if !fits(first, count, D3D11_IA_VERTEX_INPUT_RESOURCE_SLOT_COUNT) {
            return;
        }
        // SAFETY: as above.
        let one = |i| unsafe { Some(Vertices { buffer: entry(buffers, i).and_then(|b| hold::<Buffer>(b)), stride: entry(strides, i).unwrap_or(0), offset: entry(offsets, i).unwrap_or(0) }) };
        // SAFETY: as above.
        unsafe { self.bind(count, one, move |state, new| state.set_vertices(first, new)) };
    }
    unsafe fn IAGetVertexBuffers(&self, first: u32, count: u32, buffers: *mut Pointer, strides: *mut u32, offsets: *mut u32) {
        let entered = self.enter();
        for i in 0..count {
            let v = first.checked_add(i).and_then(|at| entered.state().vertices.get(at));
            // SAFETY: as above.
            unsafe {
                if !buffers.is_null() {
                    child::give_some(v.and_then(|v| v.buffer.as_ref()), &ID3D11Buffer::IIDS[0], buffers.add(i as usize));
                }
                write(strides, i, v.map_or(0, |v| v.stride));
                write(offsets, i, v.map_or(0, |v| v.offset));
            }
        }
    }
    unsafe fn IASetIndexBuffer(&self, buffer: Pointer, format: DXGI_FORMAT, offset: u32) {
        // SAFETY: as above.
        let buffer = unsafe { hold::<Buffer>(buffer) };
        self.enter().set(move |state| state.set_indices(Indices { buffer: buffer.clone(), format, offset }));
    }
    unsafe fn IAGetIndexBuffer(&self, buffer: *mut Pointer, format: *mut DXGI_FORMAT, offset: *mut u32) {
        let entered = self.enter();
        let i = &entered.state().indices;
        // SAFETY: as above.
        unsafe {
            child::give_some(i.buffer.as_ref(), &ID3D11Buffer::IIDS[0], buffer);
            write(format, 0, i.format);
            write(offset, 0, i.offset);
        }
    }
    unsafe fn IASetPrimitiveTopology(&self, topology: D3D_PRIMITIVE_TOPOLOGY) {
        self.enter().set(move |state| {
            state.topology = topology;
            state.changed |= part::TOPOLOGY;
        });
    }
    unsafe fn IAGetPrimitiveTopology(&self, out: *mut D3D_PRIMITIVE_TOPOLOGY) {
        // SAFETY: as above.
        unsafe { write(out, 0, self.enter().state().topology) };
    }

    // ------------------------------------------------- rasterizer ----

    unsafe fn RSSetState(&self, raster: Pointer) {
        // SAFETY: as above.
        let raster = unsafe { hold::<RasterState>(raster) };
        self.enter().set(move |state| {
            state.raster = raster.clone();
            state.changed |= part::RASTER;
        });
    }
    unsafe fn RSGetState(&self, out: *mut Pointer) {
        // SAFETY: as above.
        unsafe { child::give_some(self.enter().state().raster.as_ref(), &ID3D11RasterizerState::IIDS[0], out) };
    }
    unsafe fn RSSetViewports(&self, count: u32, viewports: *const D3D11_VIEWPORT) {
        if count > D3D11_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE {
            return;
        }
        // SAFETY: as above.
        let all: Vec<_> = (0..count).filter_map(|i| unsafe { entry(viewports, i) }).collect();
        // Numbers that are none are not good either.
        let good = |v: &D3D11_VIEWPORT| v.Width >= 0.0 && v.Height >= 0.0 && v.MinDepth >= 0.0 && v.MinDepth <= v.MaxDepth && v.MaxDepth <= 1.0;
        if !all.iter().all(good) {
            return;
        }
        self.enter().set(move |state| {
            state.viewports.clone_from(&all);
            state.changed |= part::VIEWPORTS;
        });
    }
    unsafe fn RSGetViewports(&self, count: *mut u32, out: *mut D3D11_VIEWPORT) {
        // SAFETY: as above.
        unsafe { list(&self.enter().state().viewports, count, out) };
    }
    unsafe fn RSSetScissorRects(&self, count: u32, rects: *const RECT) {
        if count > D3D11_VIEWPORT_AND_SCISSORRECT_OBJECT_COUNT_PER_PIPELINE {
            return;
        }
        // SAFETY: as above.
        let all: Vec<_> = (0..count).filter_map(|i| unsafe { entry(rects, i) }).collect();
        if all.iter().any(|r| r.right < r.left || r.bottom < r.top) {
            return;
        }
        self.enter().set(move |state| {
            state.scissors.clone_from(&all);
            state.changed |= part::SCISSORS;
        });
    }
    unsafe fn RSGetScissorRects(&self, count: *mut u32, out: *mut RECT) {
        // SAFETY: as above.
        unsafe { list(&self.enter().state().scissors, count, out) };
    }

    // ---------------------------------------------- output merger ----

    unsafe fn OMSetRenderTargets(&self, count: u32, views: *const Pointer, depth: Pointer) {
        // SAFETY: as above.
        unsafe { self.set_outputs(Some((count, views, depth)), Some((count, 0, core::ptr::null(), core::ptr::null()))) };
    }
    unsafe fn OMSetRenderTargetsAndUnorderedAccessViews(&self, count: u32, views: *const Pointer, depth: Pointer, first: u32, storage: u32, access: *const Pointer, counts: *const u32) {
        let targets = (count != D3D11_KEEP_RENDER_TARGETS_AND_DEPTH_STENCIL).then_some((count, views, depth));
        let storage = (storage != D3D11_KEEP_UNORDERED_ACCESS_VIEWS).then_some((first, storage, access, counts));
        // SAFETY: as above.
        unsafe { self.set_outputs(targets, storage) };
    }
    unsafe fn OMGetRenderTargets(&self, count: u32, views: *mut Pointer, depth: *mut Pointer) {
        let entered = self.enter();
        // SAFETY: as above.
        unsafe {
            Context::give(&entered.state().targets, |v| v, &ID3D11RenderTargetView::IIDS[0], 0, count, views);
            child::give_some(entered.state().target_depth.as_ref(), &ID3D11DepthStencilView::IIDS[0], depth);
        }
    }
    unsafe fn OMGetRenderTargetsAndUnorderedAccessViews(&self, count: u32, views: *mut Pointer, depth: *mut Pointer, first: u32, storage: u32, access: *mut Pointer) {
        // SAFETY: as above.
        unsafe {
            ID3D11DeviceContext::Methods::OMGetRenderTargets(self, count, views, depth);
            Context::give(&self.enter().state().access[GRAPHICS], |v| v, &ID3D11UnorderedAccessView::IIDS[0], first, storage, access);
        }
    }
    unsafe fn OMSetBlendState(&self, blend: Pointer, factor: *const f32, mask: u32) {
        // SAFETY: as above.
        let (blend, factor) = unsafe { (hold::<BlendState>(blend), entry(factor.cast::<[f32; 4]>(), 0).unwrap_or([1.0; 4])) };
        self.enter().set(move |state| {
            (state.blend, state.factor, state.mask) = (blend.clone(), factor, mask);
            state.changed |= part::BLEND | part::FACTOR;
        });
    }
    unsafe fn OMGetBlendState(&self, out: *mut Pointer, factor: *mut f32, mask: *mut u32) {
        let entered = self.enter();
        let state = entered.state();
        // SAFETY: as above.
        unsafe {
            child::give_some(state.blend.as_ref(), &ID3D11BlendState::IIDS[0], out);
            write(factor.cast(), 0, state.factor);
            write(mask, 0, state.mask);
        }
    }
    unsafe fn OMSetDepthStencilState(&self, depth: Pointer, reference: u32) {
        // SAFETY: as above.
        let depth = unsafe { hold::<DepthState>(depth) };
        self.enter().set(move |state| {
            (state.depth, state.reference) = (depth.clone(), reference & 255);
            state.changed |= part::DEPTH | part::REFERENCE;
        });
    }
    unsafe fn OMGetDepthStencilState(&self, out: *mut Pointer, reference: *mut u32) {
        let entered = self.enter();
        // SAFETY: as above.
        unsafe {
            child::give_some(entered.state().depth.as_ref(), &ID3D11DepthStencilState::IIDS[0], out);
            write(reference, 0, entered.state().reference);
        }
    }

    // ----------------------------------------------- stream output ----

    unsafe fn SOSetTargets(&self, count: u32, buffers: *const Pointer, _offsets: *const u32) {
        if count <= D3D11_SO_BUFFER_SLOT_COUNT {
            // SAFETY: as above.
            unsafe { self.bind(count, |i| hold::<Buffer>(entry(buffers, i)?), |state, new| state.set_streams(new)) };
        }
    }
    unsafe fn SOGetTargets(&self, count: u32, out: *mut Pointer) {
        let entered = self.enter();
        for i in 0..if out.is_null() { 0 } else { count } {
            let there = entered.state().streams.get(i as usize).and_then(Option::as_ref);
            // SAFETY: as above.
            unsafe { child::give_some(there, &ID3D11Buffer::IIDS[0], out.add(i as usize)) };
        }
    }

    // -------------------------------------------- draws, dispatches ----

    unsafe fn Draw(&self, count: u32, first: u32) {
        self.draw(Draw::Vertices { count, instances: 1, first, first_instance: 0 });
    }
    unsafe fn DrawInstanced(&self, count: u32, instances: u32, first: u32, first_instance: u32) {
        self.draw(Draw::Vertices { count, instances, first, first_instance });
    }
    unsafe fn DrawIndexed(&self, count: u32, first: u32, base: i32) {
        self.draw(Draw::Indexed { count, instances: 1, first, base, first_instance: 0 });
    }
    unsafe fn DrawIndexedInstanced(&self, count: u32, instances: u32, first: u32, base: i32, first_instance: u32) {
        self.draw(Draw::Indexed { count, instances, first, base, first_instance });
    }
    unsafe fn DrawInstancedIndirect(&self, args: Pointer, offset: u32) {
        // SAFETY: as above.
        if let Some(args) = unsafe { hold::<Buffer>(args) } {
            self.draw(Draw::Indirect { args, offset, indexed: false });
        }
    }
    unsafe fn DrawIndexedInstancedIndirect(&self, args: Pointer, offset: u32) {
        // SAFETY: as above.
        if let Some(args) = unsafe { hold::<Buffer>(args) } {
            self.draw(Draw::Indirect { args, offset, indexed: true });
        }
    }
    unsafe fn Dispatch(&self, x: u32, y: u32, z: u32) {
        self.enter().act(move |state, rec| rec.dispatch(state, [x, y, z]));
    }
    unsafe fn DispatchIndirect(&self, args: Pointer, offset: u32) {
        // SAFETY: as above.
        if let Some(args) = unsafe { hold::<Buffer>(args) } {
            self.enter().act(move |state, rec| rec.dispatch_indirect(state, &args, offset));
        }
    }
    unsafe fn CSSetUnorderedAccessViews(&self, first: u32, count: u32, views: *const Pointer, counts: *const u32) {
        let slots = self.access_slots();
        // SAFETY: as above.
        let views: Vec<_> = (0..count.min(slots.saturating_sub(first))).map(|i| unsafe { hold::<AccessView>(entry(views, i)?) }).collect();
        let mut entered = self.enter();
        // SAFETY: as above.
        unsafe { entered.counters(&views, counts) };
        entered.set(move |state| state.set_compute_access(first, &mut views.iter().cloned()));
    }
    unsafe fn CSGetUnorderedAccessViews(&self, first: u32, count: u32, out: *mut Pointer) {
        // SAFETY: as above.
        unsafe { Context::give(&self.enter().state().access[COMPUTE], |v| v, &ID3D11UnorderedAccessView::IIDS[0], first, count, out) };
    }

    // ------------------------------------------- bytes and pictures ----

    unsafe fn Map(&self, resource: Pointer, subresource: u32, kind: D3D11_MAP, flags: u32, out: *mut D3D11_MAPPED_SUBRESOURCE) -> i32 {
        // SAFETY: as above.
        let (resource, out) = unsafe { (Resource::of(resource), out.as_mut()) };
        let shown = resource.ok_or(E_INVALIDARG).and_then(|r| self.map(&r, subresource, kind, flags, out.is_some()));
        match (shown, out) {
            (Ok((data, row, slice)), Some(out)) => *out = D3D11_MAPPED_SUBRESOURCE { pData: data.cast(), RowPitch: row, DepthPitch: slice },
            (Err(_), Some(out)) => out.pData = core::ptr::null_mut(),
            _ => {}
        }
        shown.err().unwrap_or(S_OK)
    }
    unsafe fn Unmap(&self, resource: Pointer, subresource: u32) {
        // SAFETY: as above.
        if let Some(resource) = unsafe { Resource::of(resource) } {
            self.unmap(&resource, subresource);
        }
    }
    unsafe fn CopySubresourceRegion(&self, to: Pointer, to_sub: u32, x: u32, y: u32, z: u32, from: Pointer, from_sub: u32, asked: *const D3D11_BOX) {
        // SAFETY: as above.
        unsafe { self.copy_region(to, to_sub, [x, y, z], from, from_sub, entry(asked, 0).map(|b| region(&b))) };
    }
    unsafe fn CopyResource(&self, to: Pointer, from: Pointer) {
        // SAFETY: as above.
        let (Some(to), Some(from)) = (unsafe { Resource::of(to) }, unsafe { Resource::of(from) }) else { return };
        self.enter().act(move |state, rec| rec.copy_all(state, &to, &from));
    }
    unsafe fn UpdateSubresource(&self, to: Pointer, subresource: u32, asked: *const D3D11_BOX, data: *const c_void, row: u32, slice: u32) {
        // Constants are only written as a whole, or by UpdateSubresource1.
        let constants = |r: Resource| r.bind() & D3D11_BIND_CONSTANT_BUFFER != 0;
        // SAFETY: as above.
        unsafe {
            if asked.is_null() || !Resource::of(to).is_some_and(constants) {
                self.update(to, subresource, asked, data, row, slice);
            }
        }
    }
    unsafe fn ResolveSubresource(&self, to: Pointer, to_sub: u32, from: Pointer, from_sub: u32, format: DXGI_FORMAT) {
        // SAFETY: as above.
        let (Some(to), Some(from)) = (unsafe { hold::<Texture>(to) }, unsafe { hold::<Texture>(from) }) else { return };
        self.enter().act(move |state, rec| _ = rec.resolve(state, (&to, to_sub), (&from, from_sub), format));
    }
    unsafe fn ClearRenderTargetView(&self, view: Pointer, color: *const f32) {
        // SAFETY: as above.
        let (Some(view), Some(color)) = (unsafe { hold::<RenderView>(view) }, unsafe { entry(color.cast::<[f32; 4]>(), 0) }) else { return };
        self.enter().act(move |state, rec| rec.clear_target(state, &view, color, &Areas::new()));
    }
    unsafe fn ClearDepthStencilView(&self, view: Pointer, flags: u32, depth: f32, stencil: u8) {
        // SAFETY: as above.
        let Some(view) = (unsafe { hold::<DepthView>(view) }) else { return };
        let (depth, stencil) = ((flags & D3D11_CLEAR_DEPTH != 0).then_some(depth), (flags & D3D11_CLEAR_STENCIL != 0).then_some(stencil));
        self.enter().act(move |state, rec| rec.clear_depth(state, &view, depth, stencil, &Areas::new()));
    }
    unsafe fn ClearUnorderedAccessViewUint(&self, view: Pointer, values: *const u32) {
        // SAFETY: as above.
        let (Some(view), Some(bits)) = (unsafe { hold::<AccessView>(view) }, unsafe { entry(values.cast::<[u32; 4]>(), 0) }) else { return };
        self.enter().act(move |state, rec| rec.clear_storage(state, &view, ClearValue::Bits(bits), &Areas::new()));
    }
    unsafe fn ClearUnorderedAccessViewFloat(&self, view: Pointer, values: *const f32) {
        // SAFETY: as above.
        let (Some(view), Some(color)) = (unsafe { hold::<AccessView>(view) }, unsafe { entry(values.cast::<[f32; 4]>(), 0) }) else { return };
        self.enter().act(move |state, rec| rec.clear_storage(state, &view, ClearValue::Float(color), &Areas::new()));
    }
    unsafe fn CopyStructureCount(&self, to: Pointer, at: u32, view: Pointer) {
        // SAFETY: as above.
        let (Some(to), Some(view)) = (unsafe { hold::<Buffer>(to) }, unsafe { hold::<AccessView>(view) }) else { return };
        self.enter().act(move |state, rec| rec.copy_count(state, &to, at, &view));
    }
    unsafe fn GenerateMips(&self, view: Pointer) {
        // SAFETY: as above.
        if let Some(view) = unsafe { hold::<ShaderView>(view) } {
            self.enter().act(move |state, rec| rec.make_mips(state, &view));
        }
    }

    // ------------------------------------------ queries, predication ----

    unsafe fn Begin(&self, query: Pointer) {
        // SAFETY: as above.
        if let Some(query) = unsafe { hold::<Query>(query) } {
            self.enter().act(move |_, rec| rec.begin(&query));
        }
    }
    unsafe fn End(&self, query: Pointer) {
        // SAFETY: as above.
        if let Some(query) = unsafe { hold::<Query>(query) } {
            self.enter().act(move |_, rec| rec.end(&query));
        }
    }
    unsafe fn GetData(&self, query: Pointer, data: *mut c_void, size: u32, flags: u32) -> i32 {
        // SAFETY: as above; the program's bytes, if it asks for some.
        let (query, data) = unsafe { (hold::<Query>(query), (size != 0 && !data.is_null()).then(|| core::slice::from_raw_parts_mut(data.cast::<u8>(), size as usize))) };
        match query {
            Some(query) if data.is_some() || size == 0 => self.data(&query, data, flags),
            _ => E_INVALIDARG,
        }
    }
    unsafe fn SetPredication(&self, predicate: Pointer, value: BOOL) {
        // SAFETY: as above.
        let predicate = unsafe { hold::<Query>(predicate) }.filter(|q| q.is_predicate());
        self.enter().set(move |state| {
            (state.predicate, state.predicate_value) = (predicate.clone(), value.is());
            state.changed |= part::PREDICATE;
        });
    }
    unsafe fn GetPredication(&self, out: *mut Pointer, value: *mut BOOL) {
        let entered = self.enter();
        // SAFETY: as above.
        unsafe {
            child::give_some(entered.state().predicate.as_ref(), &ID3D11Predicate::IIDS[0], out);
            write(value, 0, entered.state().predicate_value.into());
        }
    }

    // --------------------------------------------- the context itself ----

    unsafe fn ClearState(&self) {
        self.enter().set(State::clear);
    }
    unsafe fn Flush(&self) {
        if let Work::Now(rec) = &mut self.enter().inner.work {
            _ = rec.submit(None);
        }
    }
    unsafe fn GetType(&self) -> D3D11_DEVICE_CONTEXT_TYPE {
        if self.deferred { D3D11_DEVICE_CONTEXT_DEFERRED } else { D3D11_DEVICE_CONTEXT_IMMEDIATE }
    }
    unsafe fn GetContextFlags(&self) -> u32 {
        0
    }
    unsafe fn ExecuteCommandList(&self, commands: Pointer, restore: BOOL) {
        // SAFETY: as above.
        let Some(commands) = (unsafe { hold::<CommandList>(commands) }) else { return };
        let mut entered = self.enter();
        entered.act(move |_, rec| commands.run(rec));
        let restore = restore.is();
        entered.set(move |state| if restore { state.changed = part::ALL } else { state.clear() });
    }
    unsafe fn FinishCommandList(&self, restore: BOOL, out: *mut Pointer) -> i32 {
        let mut entered = self.enter();
        let Inner { state, work: Work::Later(stream), .. } = &mut *entered.inner else { return DXGI_ERROR_INVALID_CALL };
        let made = stream.finish(self.child.device(), restore.is().then_some(state));
        if !restore.is() {
            state.clear();
        }
        // SAFETY: as above.
        if out.is_null() { S_OK } else { unsafe { child::give(&made, &ID3D11CommandList::IIDS[0], out) } }
    }
}

/// `Get` of a list: how many there are, or as many as there is place for, and
/// nothing in the places that are left.
///
/// # Safety
/// `count` is null or says how many `out` has, if it is not null.
unsafe fn list<T: Copy + Default>(all: &[T], count: *mut u32, out: *mut T) {
    // SAFETY: the caller's word.
    unsafe {
        let Some(places) = entry(count, 0) else { return };
        if out.is_null() {
            return write(count, 0, all.len() as u32);
        }
        for i in 0..places {
            write(out, i, all.get(i as usize).copied().unwrap_or_default());
        }
        write(count, 0, places.min(all.len() as u32));
    }
}

impl Context {
    fn draw(&self, draw: Draw) {
        self.enter().act(move |state, rec| rec.draw(state, &draw));
    }
}

impl super::Entered<'_> {
    /// First values of hidden counters: at once, not when something is drawn.
    ///
    /// # Safety
    /// `counts` is null or has one for each view.
    unsafe fn counters(&mut self, views: &[Option<Held<AccessView>>], counts: *const u32) {
        for (i, view) in views.iter().enumerate() {
            // SAFETY: the caller's word.
            let count = unsafe { entry(counts, i as u32) }.filter(|&count| count != u32::MAX);
            if let (Some(view), Some(count)) = (view.clone().filter(|v| v.counter.is_some()), count) {
                self.act(move |_, rec| rec.count(&view, count));
            }
        }
    }
}
