//! Contexts: state, hazards, draws, Map, queries, deferred contexts
//! (Phase 9 piece 15). So far only the objects that devices give out.

use crate::child::{Child, Class, child, counted, same};
use crate::device::Device;
use crate::guard::{Guard, multithread};
use core::ffi::c_void;
use opos_com::Guid;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held, Object};
use opos_d3d_dxgi::Source;

/// What a query has counted so far.
#[derive(Default)]
pub struct Progress;

/// Whom a swap chain of the device's draws with.
pub(crate) fn source(_device: &Device) -> Option<Source> {
    None
}

/// All that is bound to a context, to be exchanged as one.
pub struct ContextState {
    pub child: Child,
    face: Face<ID3DDeviceContextState::Table>,
    /// D3D_FEATURE_LEVEL.
    pub level: u32,
    /// The context behaves as Direct3D 10's.
    pub ten: bool,
}

static STATE: ID3DDeviceContextState::Table = ID3DDeviceContextState::Of::<ContextState>::TABLE;

impl ContextState {
    pub fn new(device: &Device, level: u32, ten: bool) -> Held<ContextState> {
        Held::new(|at| ContextState { child: Child::new(device), face: Face::new(&STATE, at), level, ten })
    }
}

child! { ContextState { face: ID3DDeviceContextState } }
impl ID3DDeviceContextState::Methods for ContextState {}
impl Class for ContextState {
    fn is(table: *const c_void) -> bool {
        same(table, &STATE)
    }
}

/// The immediate context, or a deferred one.
pub struct Context {
    pub child: Child,
    face: Face<ID3D11DeviceContext4::Table>,
    multithread: Face<ID3D11Multithread::Table>,
    annotation: Face<ID3DUserDefinedAnnotation::Table>,
    pub deferred: bool,
}

static TABLE: ID3D11DeviceContext4::Table = ID3D11DeviceContext4::Of::<Context>::TABLE;
static MULTITHREAD: ID3D11Multithread::Table = ID3D11Multithread::Of::<Context>::TABLE;
static ANNOTATION: ID3DUserDefinedAnnotation::Table = ID3DUserDefinedAnnotation::Of::<Context>::TABLE;

impl Context {
    pub fn new(device: &Device, deferred: bool) -> Held<Context> {
        Held::new(|at| Context { child: Child::new(device), face: Face::new(&TABLE, at), multithread: Face::new(&MULTITHREAD, at), annotation: Face::new(&ANNOTATION, at), deferred })
    }

    /// The program is done with the device: nothing stays bound, nothing is
    /// recorded any more. (What is bound holds the device.)
    pub(crate) fn close(&self) {}

    fn guard(&self) -> &Guard {
        &self.child.device().guard
    }
}

impl Object for Context {
    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        self.face
            .answers(iid, ID3D11DeviceContext4::IIDS)
            .or_else(|| self.multithread.answers(iid, ID3D11Multithread::IIDS))
            .or_else(|| self.annotation.answers(iid, ID3DUserDefinedAnnotation::IIDS))
    }
    counted!();
}
child! { Context }
multithread! { Context }

impl Class for Context {
    fn is(table: *const c_void) -> bool {
        same(table, &TABLE)
    }
}

impl ID3D11DeviceContext::Methods for Context {
    unsafe fn GetType(&self) -> D3D11_DEVICE_CONTEXT_TYPE {
        if self.deferred { D3D11_DEVICE_CONTEXT_DEFERRED } else { D3D11_DEVICE_CONTEXT_IMMEDIATE }
    }
    unsafe fn GetContextFlags(&self) -> u32 {
        0
    }
}
impl ID3D11DeviceContext1::Methods for Context {}
impl ID3D11DeviceContext2::Methods for Context {}
impl ID3D11DeviceContext3::Methods for Context {}
impl ID3D11DeviceContext4::Methods for Context {}
impl ID3DUserDefinedAnnotation::Methods for Context {}
