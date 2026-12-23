//! Fences: 64-bit counters that only grow. They are objects of their own,
//! which processes share by handle and which outlive the devices that
//! signal them. Programs, engines (through the GPU thread), chains and the
//! screen signal them; what waits for a value is listed in the fence and
//! told once.
//!
//! A fence's lock is the last one taken. Whoever is told, is told after it
//! was given back: threads and events by the thread that signals, functions
//! by the GPU thread.

use super::queue::Queue;
use super::share::{Kind, Share};
use super::{abi, get, nothing, put, worker};
use crate::arch::cpu;
use crate::mm::pmm;
use crate::ntstatus::*;
use crate::proc::event::Event;
use crate::proc::handle::Object;
use crate::proc::{self, Process};
use crate::sched::{WaitQueue, WaitResult};
use crate::sync::SpinLock;
use crate::time;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

/// Most events that may wait on one fence.
const MAX_EVENTS: usize = 4096;

/// What happens when a value is reached.
enum Then {
    Call(Box<dyn FnOnce() + Send>),
    Set { event: Arc<Event>, _share: Share },
    Wake(Arc<WaitQueue>),
    /// The job at the front of the queue waits for it.
    Look(Weak<Queue>),
}

impl Then {
    fn happen(self) {
        match self {
            Then::Call(f) => worker::later(f),
            Then::Set { event, .. } => {
                event.set();
            }
            Then::Wake(q) => {
                q.wake_all();
            }
            Then::Look(q) => {
                if let Some(q) = q.upgrade() {
                    worker::look(q);
                }
            }
        }
    }
}

/// Where a [`Then`] stands in its fence: the value, then the order of
/// coming.
pub(super) type Place = (u64, u64);

struct State {
    value: u64,
    /// Of the last place given.
    last: u64,
    due: BTreeMap<Place, Then>,
}

pub struct Fence {
    state: SpinLock<State>,
}

impl Fence {
    pub fn new(value: u64) -> Arc<Fence> {
        Arc::new(Fence { state: SpinLock::new(State { value, last: 0, due: BTreeMap::new() }) })
    }

    pub fn value(&self) -> u64 {
        self.state.lock().value
    }

    /// Raises the fence to `value`; an error if it is past it already.
    pub fn signal(&self, value: u64) -> Result<(), NtStatus> {
        let reached = {
            let mut s = self.state.lock();
            if value < s.value {
                return Err(INVALID_PARAMETER);
            }
            s.value = value;
            if s.due.first_key_value().is_none_or(|(&(v, _), _)| v > value) {
                return Ok(());
            }
            let later = value.checked_add(1).map_or_else(BTreeMap::new, |v| s.due.split_off(&(v, 0)));
            core::mem::replace(&mut s.due, later)
        };
        reached.into_values().for_each(Then::happen);
        Ok(())
    }

    /// Calls `then` once when the value is reached: on the GPU thread, with
    /// no lock held.
    #[allow(dead_code)] // chains (piece 15) and the screen (14)
    pub fn when(self: &Arc<Self>, value: u64, then: Box<dyn FnOnce() + Send>) {
        if let Err(then) = self.list(value, Then::Call(then)) {
            then.happen();
        }
    }

    /// Has the GPU thread look at `queue` when the value is reached; None
    /// if it is.
    pub(super) fn watch(&self, value: u64, queue: Weak<Queue>) -> Option<Place> {
        self.list(value, Then::Look(queue)).ok()
    }

    /// Takes back what was to happen, if it has not.
    pub(super) fn forget(&self, place: Place) {
        let then = self.state.lock().due.remove(&place);
        drop(then);
    }

    /// Lists `then`, or gives it back if the value is reached.
    fn list(&self, value: u64, then: Then) -> Result<Place, Then> {
        let mut s = self.state.lock();
        if s.value >= value {
            return Err(then);
        }
        s.last += 1;
        let place = (value, s.last);
        s.due.insert(place, then);
        Ok(place)
    }

    /// What waits on it (for the self-tests).
    pub fn waiting(&self) -> usize {
        self.state.lock().due.len()
    }
}

/// The fence behind a handle of `process`.
pub fn fence_of(process: &Process, handle: u64) -> Result<Arc<Fence>, NtStatus> {
    let object = process.handles.lock().get(handle).ok_or(INVALID_HANDLE)?;
    match object {
        Object::Fence(f) => Ok(f),
        _ => Err(OBJECT_TYPE_MISMATCH),
    }
}

/// The first `count` of a call's points, without those that name none.
pub(super) fn points_of(process: &Process, points: &[abi::FencePoint], count: u32) -> Result<Vec<(Arc<Fence>, u64)>, NtStatus> {
    let points = points.get(..count as usize).ok_or(INVALID_PARAMETER)?;
    points.iter().filter(|p| p.fence != 0).map(|p| Ok((fence_of(process, p.fence)?, p.value))).collect()
}

/// The waits on one handle of the device, and their end.
pub(super) struct Waits {
    sleepers: Arc<WaitQueue>,
    cancelled: AtomicBool,
}

impl Waits {
    pub fn new() -> Waits {
        Waits { sleepers: Arc::new(WaitQueue::new()), cancelled: AtomicBool::new(false) }
    }

    /// CANCEL: no wait on the handle lasts any more, now or later.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.sleepers.wake_all();
    }

    /// WAIT. A point that names no fence has nothing to wait for: it counts
    /// as reached.
    fn wait(&self, process: &Process, how: &abi::WaitPoints) -> Result<abi::Waited, NtStatus> {
        if how.count == 0 || how.count as usize > abi::MAX_POINTS || how.all > 1 {
            return Err(INVALID_PARAMETER);
        }
        let mut points = Vec::with_capacity(how.count as usize);
        for p in &how.points[..how.count as usize] {
            points.push(if p.fence == 0 { None } else { Some((fence_of(process, p.fence)?, p.value)) });
        }
        let reached = |p: &Option<(Arc<Fence>, u64)>| p.as_ref().is_none_or(|(f, v)| f.value() >= *v);
        // The first reached, once enough are.
        let done = || match points.iter().position(reached) {
            Some(i) if how.all == 0 || points.iter().all(reached) => Some(i as u32),
            _ => None,
        };
        let answer = |index| abi::Waited { index, reserved: 0 };
        let cancelled = || self.cancelled.load(Ordering::Acquire);
        if cancelled() {
            return Err(CANCELLED);
        }
        if let Some(i) = done() {
            return Ok(answer(i));
        }
        let deadline = deadline(how.timeout);
        let listed: Vec<_> = points.iter().flatten().filter_map(|(f, v)| Some((f, f.list(*v, Then::Wake(self.sleepers.clone())).ok()?))).collect();
        let mut first = None;
        let ended = self.sleepers.wait_timeout(
            || {
                first = done();
                cancelled() || first.is_some()
            },
            deadline,
            proc::current_killed,
        );
        for (f, place) in listed {
            f.forget(place);
        }
        match (ended, first) {
            (WaitResult::Interrupted, _) => Err(THREAD_IS_TERMINATING),
            _ if cancelled() => Err(CANCELLED),
            (_, Some(i)) => Ok(answer(i)),
            _ => Err(TIMEOUT),
        }
    }
}

/// When a wait of `timeout` (in units of 100 ns; negative: none) ends.
fn deadline(timeout: i64) -> Option<u64> {
    /// A hundred years: as good as for ever, and far from overflowing.
    const LONGEST_US: u64 = 100 * 365 * 86_400 * 1_000_000;
    let us = u64::try_from(timeout).ok()?.div_ceil(10);
    (us < LONGEST_US).then(|| cpu::rdtsc().saturating_add(time::us_to_ticks(us)))
}

/// The codes that are the fences': any handle of the device answers them,
/// whichever process has it and whether OPEN was called or not.
pub(super) fn ioctl(waits: &Waits, p: &Arc<Process>, code: u32, data: &[u8], reply: &mut [u8]) -> Result<usize, NtStatus> {
    match code {
        abi::FENCE => {
            let new: abi::NewFence = get(data)?;
            super::fits::<abi::NewHandle>(reply)?;
            if !pmm::user_headroom(1) {
                return Err(INSUFFICIENT_RESOURCES);
            }
            let handle = super::give(p, Object::Fence(Fence::new(new.value)))?;
            put(reply, &abi::NewHandle { handle, size: 0 })
        }
        abi::VALUE => {
            let point: abi::FencePoint = get(data)?;
            super::fits::<u64>(reply)?;
            if point.value != 0 {
                return Err(INVALID_PARAMETER);
            }
            put(reply, &fence_of(p, point.fence)?.value())
        }
        abi::SIGNAL => {
            let point: abi::FencePoint = get(data)?;
            nothing(reply)?;
            fence_of(p, point.fence)?.signal(point.value)?;
            Ok(0)
        }
        abi::WAIT => {
            let how: abi::WaitPoints = get(data)?;
            super::fits::<abi::Waited>(reply)?;
            put(reply, &waits.wait(p, &how)?)
        }
        abi::EVENT => {
            let how: abi::FenceEvent = get(data)?;
            nothing(reply)?;
            let fence = fence_of(p, how.fence)?;
            let object = p.handles.lock().get(how.event).ok_or(INVALID_HANDLE)?;
            let Object::Event(event) = object else { return Err(OBJECT_TYPE_MISMATCH) };
            if fence.waiting() >= MAX_EVENTS || !pmm::user_headroom(1) {
                return Err(INSUFFICIENT_RESOURCES);
            }
            let share = Share::new(p.pid, Kind::Event)?;
            if let Err(then) = fence.list(how.value, Then::Set { event, _share: share }) {
                then.happen();
            }
            Ok(0)
        }
        _ => Err(INVALID_DEVICE_REQUEST),
    }
}
