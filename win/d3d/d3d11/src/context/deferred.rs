//! Deferred contexts and what they make: lists of calls that the immediate
//! context makes later, as often as a program likes.
//!
//! A deferred context has a state of its own, for its `Get`s; each call that
//! changes it is recorded too. So a list needs nothing from where it runs: it
//! begins with nothing bound, as the context did.

use super::recorder::Recorder;
use super::state::{State, part};
use crate::child::{Child, Class, child, same};
use crate::device::Device;
use crate::memory::Place;
use crate::resource::Buffer as Bytes;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held};

/// One call, as it is made in the end.
pub type Call = Box<dyn Fn(&mut State, &mut Recorder) + Send + Sync>;

pub struct CommandList {
    pub child: Child,
    face: Face<ID3D11CommandList::Table>,
    calls: Vec<Call>,
}

static TABLE: ID3D11CommandList::Table = ID3D11CommandList::Of::<CommandList>::TABLE;

child! { CommandList { face: ID3D11CommandList } }
impl ID3D11CommandList::Methods for CommandList {
    unsafe fn GetContextFlags(&self) -> u32 {
        0
    }
}
impl Class for CommandList {
    fn is(table: *const c_void) -> bool {
        same(table, &TABLE)
    }
}

impl CommandList {
    /// Makes all calls, beginning with nothing bound.
    pub fn run(&self, rec: &mut Recorder) {
        let outer = core::mem::replace(&mut rec.playing, true);
        let mut state = State::default();
        for call in &self.calls {
            call(&mut state, rec);
        }
        rec.playing = outer;
    }
}

/// What a deferred context has recorded since its last list.
#[derive(Default)]
pub struct Stream {
    calls: Vec<Call>,
    /// Dynamic buffers that were given another place in this list.
    given: Vec<(Held<Bytes>, Place)>,
}

impl Stream {
    pub fn push(&mut self, call: Call) {
        self.calls.push(call);
    }

    /// The list so far. `state`: what the next one begins with, if it goes on.
    pub fn finish(&mut self, device: &Device, state: Option<&State>) -> Held<CommandList> {
        let Stream { calls, .. } = core::mem::take(self);
        if let Some(state) = state {
            let state = state.clone();
            self.push(Box::new(move |own, _| {
                *own = state.clone();
                own.changed = part::ALL;
            }));
        }
        Held::new(|at| CommandList { child: Child::new(device), face: Face::new(&TABLE, at), calls })
    }

    /// Another place for a buffer, which it is moved to when the list runs.
    pub fn discard(&mut self, buffer: &Held<Bytes>) -> Result<Place, i32> {
        let device = buffer.child.device();
        let place = device.memory.buffer(buffer.desc.ByteWidth.into(), false).map_err(|e| device.error(e))?;
        self.given.retain(|(b, _)| !core::ptr::eq(&**b, &**buffer));
        self.given.push((buffer.clone(), place.clone()));
        let (buffer, to) = (buffer.clone(), place.clone());
        self.push(Box::new(move |state, _| {
            buffer.moved(to.clone());
            state.moved(buffer.desc.BindFlags);
        }));
        Ok(place)
    }

    /// The same place again. Only after a DISCARD in this list: nobody knows
    /// what the buffer will hold when it runs.
    pub fn append(&mut self, buffer: &Held<Bytes>) -> Result<Place, i32> {
        let place = self.given.iter().find(|(b, _)| core::ptr::eq(&**b, &**buffer)).map(|(_, place)| place.clone());
        place.ok_or(D3D11_ERROR_DEFERRED_CONTEXT_MAP_WITHOUT_INITIAL_DISCARD)
    }
}
