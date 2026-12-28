//! State objects. Equal descriptions are one object for a device, after
//! fields without effect were put to their defaults: each class says how.

pub(crate) mod blend;
mod depth;
pub(crate) mod raster;
mod sampler;

pub use blend::BlendState;
pub use depth::DepthState;
pub use raster::RasterState;
pub use sampler::SamplerState;

use alloc::collections::BTreeMap;
use core::ptr::NonNull;
use core::sync::atomic::Ordering;
use opos_com::E_INVALIDARG;
use opos_d3d_abi::d3d11::{D3D11_ERROR_TOO_MANY_UNIQUE_STATE_OBJECTS, D3D11_REQ_BLEND_OBJECT_COUNT_PER_DEVICE};
use opos_d3d_abi::{Held, Object};
use opos_d3d_common::Lock;
use opos_gputypes::Compare;

/// Of each kind.
const MOST: usize = D3D11_REQ_BLEND_OBJECT_COUNT_PER_DEVICE as usize;

/// The states of a device that live.
#[derive(Default)]
pub struct States {
    blend: Cache<BlendState>,
    depth: Cache<DepthState>,
    raster: Cache<RasterState>,
    sampler: Cache<SamplerState>,
}

/// A state object: what makes it equal to another one, and where it is kept.
pub(crate) trait State: Object {
    type Key: Ord + Copy;
    fn key(&self) -> Self::Key;
    /// Of the state that is there when none is set.
    fn usual() -> Self::Key;
    fn cache(states: &States) -> &Cache<Self>;
}

/// Objects by their keys. It holds none of them: each takes itself out when
/// it goes ([`Cache::forget`]).
pub(crate) struct Cache<T: State>(Lock<BTreeMap<T::Key, Weak<T>>>);

struct Weak<T>(NonNull<T>);
// SAFETY: a pointer to an object that may be shared; only looked at with the lock.
unsafe impl<T: Send + Sync> Send for Weak<T> {}

impl<T: State> Default for Cache<T> {
    fn default() -> Cache<T> {
        Cache(Lock::new(BTreeMap::new()))
    }
}

impl<T: State> Cache<T> {
    fn get(&self, key: &T::Key, make: impl FnOnce() -> Held<T>) -> Result<Held<T>, i32> {
        let mut all = self.0.lock();
        if let Some(there) = all.get(key).and_then(Weak::hold) {
            return Ok(there);
        }
        // An object on its way out has its place taken over; it sees that. The
        // usual one has its place, whether it is there or not.
        let others = all.len() - usize::from(all.contains_key(&T::usual()));
        if others >= MOST - 1 && *key != T::usual() && !all.contains_key(key) {
            return Err(D3D11_ERROR_TOO_MANY_UNIQUE_STATE_OBJECTS);
        }
        let made = make();
        all.insert(*key, Weak(NonNull::from(&*made)));
        Ok(made)
    }

    /// Called by the object's drop.
    fn forget(&self, object: &T) {
        let mut all = self.0.lock();
        let key = object.key();
        if all.get(&key).is_some_and(|w| core::ptr::eq(w.0.as_ptr(), object)) {
            all.remove(&key);
        }
    }
}

impl<T: State> Weak<T> {
    /// None: its last hold is gone. Only with the cache's lock, without which
    /// the object cannot go.
    fn hold(&self) -> Option<Held<T>> {
        // SAFETY: an object is freed after its drop, which takes it out of the
        // cache with the lock that we have.
        let object = unsafe { self.0.as_ref() };
        let holds = &object.counts().holds;
        holds.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n > 0).then_some(n + 1)).ok()?;
        let held = Held::of(object);
        holds.fetch_sub(1, Ordering::Relaxed); // the one that made sure
        Some(held)
    }
}

/// D3D11_COMPARISON_FUNC.
fn compare(function: u32) -> Result<Compare, i32> {
    use Compare::*;
    [Never, Less, Equal, LessEqual, Greater, NotEqual, GreaterEqual, Always].get(function.wrapping_sub(1) as usize).copied().ok_or(E_INVALIDARG)
}

/// What every state object has: `state! { Class { face: Interface }, field of States }`.
macro_rules! state {
    ($class:ident { $face:ident: $interface:ident }, $kept:ident, $key:ty) => {
        static TABLE: $interface::Table = $interface::Of::<$class>::TABLE;
        crate::child::child! { $class { $face: $interface } }
        impl crate::child::Class for $class {
            fn is(table: *const core::ffi::c_void) -> bool {
                crate::child::same(table, &TABLE)
            }
        }
        impl super::State for $class {
            type Key = $key;
            fn key(&self) -> $key {
                key(&self.desc)
            }
            fn usual() -> $key {
                key(&usual())
            }
            fn cache(states: &super::States) -> &super::Cache<$class> {
                &states.$kept
            }
        }
        impl Drop for $class {
            fn drop(&mut self) {
                super::State::cache(&self.child.device().states).forget(self);
            }
        }
    };
}
use state;
