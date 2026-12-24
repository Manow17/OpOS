//! Submitting lists, and keeping what they use until they are over.
//!
//! What a finished run held is let go when the program next submits, waits
//! for a queue to be idle, makes a queue or runs out of memory; no thread
//! of the layer's own looks for it.

use crate::device::Inner;
use crate::base::Core;
use crate::fence::{Counter, Fence};
use crate::list::Finished;
use crate::sync::Lock;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::backend::{BackQueue, Point};
use opos_gputypes::{Error, Memory};
use opos_winabi::gpu as abi;

/// What one call to the back end needs while it runs.
#[allow(dead_code)] // held, not read
struct Needs {
    lists: Vec<Finished>,
    /// What the views in the lists' heaps named when it was submitted.
    seen: Vec<Arc<Memory>>,
    fences: Vec<Arc<Counter>>,
}

#[derive(Default)]
struct Submitted {
    /// Of the call made last; the queue's own fence reaches it.
    serial: u64,
    running: VecDeque<(u64, Needs)>,
}

/// A queue as the device keeps it: it outlives the program's `Queue` until
/// what was submitted is over.
pub struct Running {
    kind: u32,
    /// Until the queue goes.
    back: Option<Box<dyn BackQueue>>,
    submitted: Lock<Submitted>,
    fence: Counter,
}

impl Drop for Running {
    fn drop(&mut self) {
        // That stops it, where it can be stopped.
        self.back = None;
        if !self.retire() {
            // A chip's queue ends only with the kernel's device: what still
            // waits there may run later. What it uses stays, and keeps the
            // device, until the program ends.
            core::mem::forget(core::mem::take(&mut *self.submitted.lock()));
        }
    }
}

impl Running {
    fn point(&self, value: u64) -> Point {
        Point { fence: self.fence.handle, value }
    }

    /// Lets go of what is over. True: nothing is left.
    pub fn retire(&self) -> bool {
        let mut submitted = self.submitted.lock();
        if submitted.running.is_empty() {
            return true;
        }
        let value = self.fence.core.system.value(self.fence.handle);
        let over = submitted.running.partition_point(|(serial, _)| *serial <= value);
        let over: Vec<_> = submitted.running.drain(..over).collect();
        let empty = submitted.running.is_empty();
        // What they held is freed without the lock.
        drop(submitted);
        drop(over);
        empty
    }

    /// Waits until everything submitted so far is over, or time is up.
    pub fn idle(&self, timeout: i64) -> Result<bool, Error> {
        let serial = self.submitted.lock().serial;
        let core = &self.fence.core;
        let over = core.wait(self.point(serial), timeout)?;
        self.retire();
        // A lost device's fences are signalled like any other's.
        if core.look().is_some() { Err(Error::Lost) } else { Ok(over) }
    }
}

/// Where lists run, in the order they were submitted.
#[derive(Clone)]
pub struct Queue {
    device: Arc<Inner>,
    inner: Arc<Running>,
}

impl Queue {
    pub(crate) fn new(device: &Arc<Inner>, kind: u32) -> Result<Queue, Error> {
        let core: &Arc<Core> = &device.core;
        core.well()?;
        if kind > abi::QUEUE_COPY {
            return Err(Error::Invalid("a queue of no kind"));
        }
        let fence = Counter { core: core.clone(), handle: core.heed(core.system.fence(0))? };
        let back = core.heed(core.back.queue(kind))?;
        let inner = Arc::new(Running { kind, back: Some(back), submitted: Lock::default(), fence });
        device.queues.lock().push(inner.clone());
        Ok(Queue { device: device.clone(), inner })
    }

    /// Runs `lists` in order once every point of `wait` is reached, then
    /// signals. Does not wait itself. With an error nothing ran, unless there
    /// are more points than one call takes (`MAX_POINTS`): then the lists may
    /// run, and some of the points come. `NoMemory` also says that the queue
    /// holds as much as it can, behind points that are not reached.
    pub fn submit(&self, lists: &[&Finished], wait: &[(&Fence, u64)], signal: &[(&Fence, u64)]) -> Result<(), Error> {
        let core = &self.device.core;
        core.well()?;
        for list in lists {
            if !Arc::ptr_eq(&list.core, core) {
                return Err(Error::Invalid("a list of another device"));
            }
            if list.queue != self.inner.kind {
                return Err(Error::Invalid("a list for another kind of queue"));
            }
        }
        self.device.retire();
        // One call to the back end takes up to MAX_POINTS of each kind, and
        // one signal is the queue's own. More points come in calls that run
        // nothing: waits before the lists, signals after them.
        const MOST: usize = abi::MAX_POINTS;
        let (early, wait) = wait.split_at(wait.len().saturating_sub(1) / MOST * MOST);
        let (first, late) = signal.split_at(signal.len().min(MOST - 1));
        let mut submitted = self.inner.submitted.lock();
        early.chunks(MOST).try_for_each(|w| self.give(&mut submitted, &[], w, &[]))?;
        self.give(&mut submitted, lists, wait, first)?;
        late.chunks(MOST - 1).try_for_each(|s| self.give(&mut submitted, &[], &[], s))
    }

    /// One call to the back end, which takes all of it or nothing.
    fn give(&self, submitted: &mut Submitted, lists: &[&Finished], wait: &[(&Fence, u64)], signal: &[(&Fence, u64)]) -> Result<(), Error> {
        let needs = Needs {
            lists: lists.iter().map(|&l| l.clone()).collect(),
            seen: lists.iter().flat_map(|l| &l.holds.heaps).flat_map(|h| h.named()).collect(),
            fences: wait.iter().chain(signal).map(|(f, _)| f.inner.clone()).collect(),
        };
        let serial = submitted.serial + 1;
        let ready: Vec<_> = lists.iter().map(|l| l.ready.clone()).collect();
        let points = |list: &[(&Fence, u64)]| list.iter().map(|(f, v)| f.point(*v)).collect::<Vec<_>>();
        let (wait, mut signal) = (points(wait), points(signal));
        signal.push(self.inner.point(serial));
        let back = self.inner.back.as_ref().expect("there until the queue goes");
        self.device.core.heed(back.submit(&ready, &wait, &signal))?;
        submitted.serial = serial;
        submitted.running.push_back((serial, needs));
        Ok(())
    }

    /// Until everything submitted so far is over; `Error::Lost` if the device
    /// was lost, so that it may not have been done.
    pub fn idle(&self) -> Result<(), Error> {
        self.device.core.well()?;
        self.inner.idle(-1).map(|_| ())
    }
}
