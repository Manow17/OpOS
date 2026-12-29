//! Contexts. A call changes the state or does something with the GPU, and it
//! is written once for both kinds: [`Entered::set`] and [`Entered::act`]
//! make it now, or keep it for a command list too.
//!
//! * `methods.rs`, `later.rs`: what programs call; it only finds the objects;
//! * `state.rs`, `slots.rs`, `hazard.rs`: what is bound, and what unbinds it;
//! * `recorder.rs`, `heap.rs`: the immediate context's lists and their memory;
//! * `bind.rs`, `pipeline.rs`, `draw.rs`: from the state to a draw;
//! * `copy.rs`, `map.rs`, `clear.rs`, `query.rs`: the rest;
//! * `deferred.rs`: deferred contexts and command lists;
//! * `saved.rs`: states that a program keeps and swaps;
//! * `chain.rs`: what swap chains ask of a device.
//!
//! **Locks.** All of a context lies in one lock, so threads that share one
//! without asking for the device's guard break nothing of ours. What a call
//! takes out of the state may go for good while the lock is held: an object's
//! drop never comes back to a context.

mod bind;
mod chain;
mod clear;
mod copy;
mod deferred;
mod draw;
mod hazard;
mod heap;
mod later;
mod map;
mod methods;
mod pipeline;
mod query;
mod recorder;
mod saved;
mod slots;
mod state;
#[cfg(test)]
mod tests;

pub(crate) use chain::source;
pub use query::Progress;
pub use saved::ContextState;

use crate::child::{Child, Class, child, counted, same};
use crate::device::Device;
use crate::guard::{Guard, Guarded, multithread};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use deferred::Stream;
use map::Mapped;
use opos_com::Guid;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held, Object};
use opos_d3d_common::{Lock, Locked};
use recorder::Recorder;
use state::State;

/// The immediate context, or a deferred one.
pub struct Context {
    pub child: Child,
    face: Face<ID3D11DeviceContext4::Table>,
    multithread: Face<ID3D11Multithread::Table>,
    annotation: Face<ID3DUserDefinedAnnotation::Table>,
    pub deferred: bool,
    inner: Lock<Inner>,
}

struct Inner {
    state: State,
    mapped: Vec<Mapped>,
    /// Whose state it is, once a program has chosen one.
    chosen: Option<Held<ContextState>>,
    work: Work,
}

/// What becomes of calls.
enum Work {
    /// They are made.
    Now(Box<Recorder>),
    /// They are kept for a command list.
    Later(Stream),
    /// Nothing: the device is gone, or never got its memory.
    Never,
}

/// A context that a call is in.
struct Entered<'a> {
    // Dropped in this order.
    inner: Locked<'a, Inner>,
    _guarded: Option<Guarded<'a>>,
}

static TABLE: ID3D11DeviceContext4::Table = ID3D11DeviceContext4::Of::<Context>::TABLE;
static MULTITHREAD: ID3D11Multithread::Table = ID3D11Multithread::Of::<Context>::TABLE;
static ANNOTATION: ID3DUserDefinedAnnotation::Table = ID3DUserDefinedAnnotation::Of::<Context>::TABLE;

impl Context {
    pub fn new(device: &Device, deferred: bool) -> Held<Context> {
        let work = if deferred { Work::Later(Stream::default()) } else { Recorder::new(device).map_or(Work::Never, |rec| Work::Now(Box::new(rec))) };
        Held::new(|at| Context {
            child: Child::new(device),
            face: Face::new(&TABLE, at),
            multithread: Face::new(&MULTITHREAD, at),
            annotation: Face::new(&ANNOTATION, at),
            deferred,
            inner: Lock::new(Inner { state: State::default(), mapped: Vec::new(), chosen: None, work }),
        })
    }

    /// The program is done with the device: nothing stays bound, nothing is
    /// recorded any more. (What is bound holds the device.)
    pub(crate) fn close(&self) {
        let mut entered = self.enter();
        let Inner { state, mapped, chosen, work } = &mut *entered.inner;
        let old = ((core::mem::take(state), core::mem::take(mapped), chosen.take()), core::mem::replace(work, Work::Never));
        drop(entered);
        let (_bound, work) = old;
        if let Work::Now(mut rec) = work {
            // What was drawn is still shown, and its memory is ours until then.
            _ = rec.submit(None).and_then(|point| rec.over(point, true));
        }
    }

    fn guard(&self) -> &Guard {
        &self.child.device().guard
    }

    fn enter(&self) -> Entered<'_> {
        let guarded = self.guard().call();
        Entered { inner: self.inner.lock(), _guarded: guarded }
    }
}

impl Entered<'_> {
    fn state(&self) -> &State {
        &self.inner.state
    }

    /// Changes the state.
    fn set(&mut self, call: impl Fn(&mut State) + Send + Sync + 'static) {
        let Inner { state, work, .. } = &mut *self.inner;
        call(state);
        if let Work::Later(stream) = work {
            stream.push(Box::new(move |state, _| call(state)));
        }
    }

    /// Does something with the state as it is.
    fn act(&mut self, call: impl Fn(&mut State, &mut Recorder) + Send + Sync + 'static) {
        let Inner { state, work, .. } = &mut *self.inner;
        match work {
            Work::Now(rec) => call(state, rec),
            Work::Later(stream) => stream.push(Box::new(call)),
            Work::Never => {}
        }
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
