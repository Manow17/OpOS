//! ID3DDeviceContextState: all that is bound, kept while another one's is.

use super::state::State;
use super::{Entered, Inner, Work};
use crate::child::{Child, Class, child, same};
use crate::device::Device;
use core::ffi::c_void;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{Face, Held};
use opos_d3d_common::Lock;

pub struct ContextState {
    pub child: Child,
    face: Face<ID3DDeviceContextState::Table>,
    /// What is bound when it is chosen; nothing while it is.
    state: Lock<State>,
    /// What the program sees of the device with it.
    pub level: u32,
    pub ten: bool,
}

static TABLE: ID3DDeviceContextState::Table = ID3DDeviceContextState::Of::<ContextState>::TABLE;

child! { ContextState { face: ID3DDeviceContextState } }
impl ID3DDeviceContextState::Methods for ContextState {}
impl Class for ContextState {
    fn is(table: *const c_void) -> bool {
        same(table, &TABLE)
    }
}

impl ContextState {
    /// Nothing bound. `ten`: made for Direct3D 10's device.
    pub fn new(device: &Device, level: u32, ten: bool) -> Held<ContextState> {
        Held::new(|at| ContextState { child: Child::new(device), face: Face::new(&TABLE, at), state: Lock::new(State::default()), level, ten })
    }
}

impl Entered<'_> {
    /// Binds what `new` keeps; what was chosen until now has what was bound.
    pub fn swap(&mut self, new: Held<ContextState>) -> Option<Held<ContextState>> {
        let Inner { state, chosen, work: Work::Now(rec), .. } = &mut *self.inner else { return None };
        let device = &rec.device;
        let old = chosen.take().unwrap_or_else(|| ContextState::new(device, device.level, false));
        let chosen_state = core::mem::take(&mut *new.state.lock());
        *old.state.lock() = state.replace(chosen_state);
        *chosen = Some(new);
        Some(old)
    }
}
