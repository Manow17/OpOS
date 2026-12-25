//! Queries and predicates. What they have counted is the contexts' matter.

use crate::child::{Child, Class, child, counted, put, same};
use crate::context::Progress;
use crate::device::Device;
use core::ffi::c_void;
use opos_com::Guid;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held, Object};
use opos_d3d_common::Lock;

pub struct Query {
    pub child: Child,
    // A program's pointer is one of these two: a predicate is a query too.
    query: Face<ID3D11Query1::Table>,
    predicate: Face<ID3D11Predicate::Table>,
    pub desc: D3D11_QUERY_DESC1,
    pub progress: Lock<Progress>,
}

static QUERY: ID3D11Query1::Table = ID3D11Query1::Of::<Query>::TABLE;
static PREDICATE: ID3D11Predicate::Table = ID3D11Predicate::Of::<Query>::TABLE;

impl Query {
    /// Of a description that was checked.
    pub fn new(device: &Device, desc: &D3D11_QUERY_DESC1) -> Held<Query> {
        Held::new(|at| Query { child: Child::new(device), query: Face::new(&QUERY, at), predicate: Face::new(&PREDICATE, at), desc: *desc, progress: Lock::default() })
    }

    /// Whether it says yes or no, and draws can hang on it.
    pub fn is_predicate(&self) -> bool {
        predicate(self.desc.Query)
    }
}

pub(crate) const fn predicate(kind: D3D11_QUERY) -> bool {
    matches!(
        kind,
        D3D11_QUERY_OCCLUSION_PREDICATE | D3D11_QUERY_SO_OVERFLOW_PREDICATE | D3D11_QUERY_SO_OVERFLOW_PREDICATE_STREAM0 | D3D11_QUERY_SO_OVERFLOW_PREDICATE_STREAM1 | D3D11_QUERY_SO_OVERFLOW_PREDICATE_STREAM2 | D3D11_QUERY_SO_OVERFLOW_PREDICATE_STREAM3
    )
}

/// Bytes of the answer; None: no such query.
pub(crate) const fn size(kind: D3D11_QUERY) -> Option<u32> {
    Some(match kind {
        D3D11_QUERY_EVENT => 4,
        D3D11_QUERY_OCCLUSION | D3D11_QUERY_TIMESTAMP => 8,
        D3D11_QUERY_TIMESTAMP_DISJOINT => size_of::<D3D11_QUERY_DATA_TIMESTAMP_DISJOINT>() as u32,
        D3D11_QUERY_PIPELINE_STATISTICS => size_of::<D3D11_QUERY_DATA_PIPELINE_STATISTICS>() as u32,
        D3D11_QUERY_SO_STATISTICS | D3D11_QUERY_SO_STATISTICS_STREAM0 | D3D11_QUERY_SO_STATISTICS_STREAM1 | D3D11_QUERY_SO_STATISTICS_STREAM2 | D3D11_QUERY_SO_STATISTICS_STREAM3 => size_of::<D3D11_QUERY_DATA_SO_STATISTICS>() as u32,
        _ if predicate(kind) => 4,
        _ => return None,
    })
}

impl Object for Query {
    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        let predicate = || self.is_predicate().then(|| self.predicate.answers(iid, &ID3D11Predicate::IIDS[..1]))?;
        self.query.answers(iid, ID3D11Query1::IIDS).or_else(predicate)
    }
    counted!();
}
child! { Query }

impl Class for Query {
    fn is(table: *const c_void) -> bool {
        same(table, &QUERY) || same(table, &PREDICATE)
    }
}

impl ID3D11Asynchronous::Methods for Query {
    unsafe fn GetDataSize(&self) -> u32 {
        size(self.desc.Query).unwrap_or(0)
    }
}
impl ID3D11Query::Methods for Query {
    unsafe fn GetDesc(&self, desc: *mut D3D11_QUERY_DESC) {
        // SAFETY: the program's pointer.
        unsafe { put(desc, D3D11_QUERY_DESC { Query: self.desc.Query, MiscFlags: self.desc.MiscFlags }) };
    }
}
impl ID3D11Query1::Methods for Query {
    unsafe fn GetDesc1(&self, desc: *mut D3D11_QUERY_DESC1) {
        // SAFETY: the program's pointer.
        unsafe { put(desc, self.desc) };
    }
}
impl ID3D11Predicate::Methods for Query {}
