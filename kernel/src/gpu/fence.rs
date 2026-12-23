//! Fences: 64-bit counters that only grow, for jobs, chains and the screen.

use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use crate::sync::SpinLock;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;

type Then = Box<dyn FnOnce() + Send>;

pub struct Fence {
    state: SpinLock<State>,
}

struct State {
    value: u64,
    /// Whom to call, and at which value; in the order they came.
    waiting: Vec<(u64, Then)>,
}

impl Fence {
    pub fn new(value: u64) -> Arc<Fence> {
        Arc::new(Fence { state: SpinLock::new(State { value, waiting: Vec::new() }) })
    }

    pub fn value(&self) -> u64 {
        self.state.lock().value
    }

    /// Raises the fence to `value` (the same again is allowed, less is
    /// STATUS_INVALID_PARAMETER).
    pub fn signal(&self, value: u64) -> Result<(), NtStatus> {
        let reached: Vec<_> = {
            let mut st = self.state.lock();
            if value < st.value {
                return Err(INVALID_PARAMETER);
            }
            st.value = value;
            st.waiting.extract_if(.., |(at, _)| *at <= value).collect()
        };
        reached.into_iter().for_each(|(_, then)| super::later(then));
        Ok(())
    }

    /// Calls `then` once when the value is reached: on the GPU thread, with
    /// no lock held.
    pub fn when(self: &Arc<Self>, value: u64, then: Box<dyn FnOnce() + Send>) {
        {
            let mut st = self.state.lock();
            if st.value < value {
                st.waiting.push((value, then));
                return;
            }
        }
        super::later(then);
    }
}

/// The fence behind a handle of `process`.
pub fn fence_of(process: &Process, handle: u64) -> Result<Arc<Fence>, NtStatus> {
    match process.handles.lock().get(handle).ok_or(INVALID_HANDLE)? {
        Object::Fence(f) => Ok(f),
        _ => Err(OBJECT_TYPE_MISMATCH),
    }
}
