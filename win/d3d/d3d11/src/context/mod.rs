//! Contexts: state, hazards, draws, Map, queries, deferred contexts
//! (Phase 9 piece 15). So far only the objects that devices give out.

use crate::child::{Child, Class, child, counted, same};
use crate::device::Device;
use crate::guard::{Guard, multithread};
use core::ffi::c_void;
use opos_com::Guid;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held, Object};

/// What a query has counted so far.
#[derive(Default)]
pub struct Progress;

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
