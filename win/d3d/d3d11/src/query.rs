//! Queries and predicates. What they have counted is the contexts' matter.

use crate::child::{Child, Class, child, counted, put, same};
use crate::context::Progress;
use crate::device::Device;
use core::ffi::c_void;
use opos_com::{E_INVALIDARG, Guid};
use opos_d3d_abi::common::*;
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

/// The older description in the newer one's words: on every kind of context.
pub(crate) fn newer(desc: D3D11_QUERY_DESC) -> D3D11_QUERY_DESC1 {
    D3D11_QUERY_DESC1 { Query: desc.Query, MiscFlags: desc.MiscFlags, ContextType: D3D11_CONTEXT_TYPE_ALL }
}

impl Query {
    /// Checks the description. `only`: it must be one that draws can hang on.
    pub fn create(device: &Device, desc: &D3D11_QUERY_DESC1, only: bool) -> Result<Held<Query>, i32> {
        let D3D11_QUERY_DESC1 { Query: kind, MiscFlags: flags, ContextType: context } = *desc;
        let hint = matches!(kind, D3D11_QUERY_OCCLUSION_PREDICATE) && context <= D3D11_CONTEXT_TYPE_3D;
        // Those without a 3D part count no more than time and samples.
        let there = size(kind).is_some() && (context <= D3D11_CONTEXT_TYPE_3D || context <= D3D11_CONTEXT_TYPE_VIDEO && kind <= D3D11_QUERY_TIMESTAMP_DISJOINT);
        let hangs = matches!(kind, D3D11_QUERY_OCCLUSION_PREDICATE | D3D11_QUERY_SO_OVERFLOW_PREDICATE);
        let least = match kind {
            D3D11_QUERY_EVENT | D3D11_QUERY_TIMESTAMP | D3D11_QUERY_TIMESTAMP_DISJOINT => D3D_FEATURE_LEVEL_9_1,
            D3D11_QUERY_OCCLUSION => D3D_FEATURE_LEVEL_9_2,
            ..=D3D11_QUERY_SO_OVERFLOW_PREDICATE => D3D_FEATURE_LEVEL_10_0,
            _ => D3D_FEATURE_LEVEL_11_0,
        };
        let good = device.level >= least && there && (flags == 0 || flags == D3D11_QUERY_MISC_PREDICATEHINT && hint) && (hangs || !only);
        if good { Ok(Query::new(device, desc)) } else { Err(E_INVALIDARG) }
    }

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
        // A predicate's older interfaces are at one place: programs cast.
        if self.is_predicate() {
            return self.predicate.answers(iid, ID3D11Predicate::IIDS).or_else(|| self.query.answers(iid, &ID3D11Query1::IIDS[..1]));
        }
        self.query.answers(iid, ID3D11Query1::IIDS)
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
