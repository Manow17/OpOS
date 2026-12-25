//! Queues: jobs in order, each held back until its fence points are
//! reached. At most two are in the hardware, so that one is ready when the
//! other ends.
//!
//! A job goes through three places: *held* (its turn has not come, or a
//! point is not reached), *out* (the engine has it), and gone, with its
//! fences signalled. Jobs go out from whichever thread sees that they can;
//! they end, and signal, under the queue's `order`, so that the fences move
//! in the queue's order: on the GPU thread, or on the thread that ends the
//! device. A job that failed signals its fences too: nobody hangs behind it.
//!
//! Only the job in front waits in a fence, so a queue has at most one entry
//! in the fences' lists however many jobs it holds.

use super::adapter::Slot;
use super::device::Device;
use super::fence::{Fence, Place};
use super::pace::{Gate, Pace};
use super::{Done, Engine, Job, Outcome, Space, abi, chain, worker};
use crate::arch::cpu;
use crate::mm::pmm;
use crate::ntstatus::*;
use crate::sched::Mutex;
use crate::sync::{SetOnce, SpinLock};
use crate::time;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Jobs in the hardware at a time.
const OUT: usize = 2;
/// Jobs ended in one go: others' wait for the GPU thread too.
const TURN: usize = 64;
/// Commands start and end on this many bytes.
pub const COMMAND: u64 = 4;

type Points = Vec<(Arc<Fence>, u64)>;

struct Held {
    serial: u64,
    commands: u64,
    length: u64,
    waits: Points,
    signals: Points,
    /// When the engine got it (TSC).
    given: u64,
}

struct State {
    held: VecDeque<Held>,
    out: VecDeque<Held>,
    /// Of the last job.
    serial: u64,
    /// The point the job in front waits for, and its place in the fence.
    waiting: Option<(Arc<Fence>, u64, Place)>,
    /// When the job in front of `out` was first seen to have begun.
    begun: Option<u64>,
    /// No more jobs: the device is lost or has ended.
    closed: bool,
}

pub struct Queue {
    /// Its number in the device, from 1.
    pub id: AtomicU32,
    pub kind: u32,
    pid: u64,
    device: Weak<Device>,
    slot: &'static Slot,
    engine: Arc<dyn super::Queue>,
    told: Arc<Told>,
    /// How its jobs stand against other queues'.
    pub(super) pace: Arc<Pace>,
    state: SpinLock<State>,
    /// Held while jobs end.
    order: Mutex<()>,
    /// Held while the queue is ended; whether it was.
    ended: Mutex<bool>,
    /// It is in the GPU thread's list.
    pub(super) listed: AtomicBool,
}

/// What the engine told of jobs, until the GPU thread has seen it.
struct Told {
    jobs: SpinLock<VecDeque<(u64, Outcome, u64)>>,
    queue: SetOnce<Weak<Queue>>,
}

impl Done for Told {
    fn done(&self, serial: u64, outcome: Outcome) {
        self.jobs.lock().push_back((serial, outcome, cpu::rdtsc()));
        if let Some(q) = self.queue.get().and_then(Weak::upgrade) {
            worker::look(q);
        }
    }
}

/// What [`Queue::watch`] saw.
#[derive(Default)]
pub(super) struct Seen {
    /// A job has begun since the last look.
    pub moved: bool,
    pub hung: bool,
}

/// How a device was lost.
pub struct Failure {
    pub state: u32,
    pub address: u64,
    /// The engine stands still.
    pub reset: bool,
}

impl Queue {
    pub fn new(device: &Arc<Device>, slot: &'static Slot, engine: &dyn Engine, space: Arc<dyn Space>, how: &abi::NewQueue) -> Result<Arc<Queue>, NtStatus> {
        let told = Arc::new(Told { jobs: SpinLock::new(VecDeque::with_capacity(OUT * 2)), queue: SetOnce::new() });
        let engine = engine.queue(how.kind, how.priority, space, told.clone())?;
        let pace = |queue: &Weak<Queue>| Pace::new(queue.clone(), device.pid, chain::looks(device.pid), device.level());
        let queue = Arc::new_cyclic(|this| Queue {
            id: AtomicU32::new(0),
            kind: how.kind,
            pid: device.pid,
            device: Arc::downgrade(device),
            slot,
            engine,
            told,
            pace: pace(this),
            state: SpinLock::new(State { held: VecDeque::new(), out: VecDeque::with_capacity(OUT), serial: 0, waiting: None, begun: None, closed: false }),
            order: Mutex::new(()),
            ended: Mutex::new(false),
            listed: AtomicBool::new(false),
        });
        queue.told.queue.get_or_set(|| Arc::downgrade(&queue));
        slot.gates[how.kind as usize].add(&queue.pace);
        Ok(queue)
    }

    pub fn id(&self) -> u32 {
        self.id.load(Ordering::Relaxed)
    }

    fn gate(&self) -> &'static Gate {
        &self.slot.gates[self.kind as usize]
    }

    pub fn submit(self: &Arc<Self>, commands: u64, length: u64, waits: Points, signals: Points) -> Result<(), NtStatus> {
        if !pmm::user_headroom(64) {
            return Err(INSUFFICIENT_RESOURCES);
        }
        let ready = {
            let mut s = self.state.lock();
            if s.closed {
                return Err(DEVICE_REMOVED);
            }
            s.held.try_reserve(1).map_err(|_| INSUFFICIENT_RESOURCES)?;
            s.serial += 1;
            let serial = s.serial;
            s.held.push_back(Held { serial, commands, length, waits, signals, given: 0 });
            self.start(&mut s)
        };
        if ready {
            worker::look(self.clone());
        }
        Ok(())
    }

    /// Gives the engine what it can take. True: the job in front is one of
    /// nothing whose turn has come, for [`serve`](Self::serve) to end.
    fn start(self: &Arc<Self>, s: &mut State) -> bool {
        while let Some(front) = s.held.front_mut() {
            if let Some((fence, value, _)) = &s.waiting {
                if fence.value() < *value {
                    return false;
                }
                // (Reached: the fence has struck the entry.)
                s.waiting = None;
            }
            let next = front.waits.iter().find(|(f, v)| f.value() < *v);
            if let Some((fence, value)) = next {
                if let Some(place) = fence.watch(*value, Arc::downgrade(self)) {
                    s.waiting = Some((fence.clone(), *value, place));
                    return false;
                }
                continue; // reached in this moment
            }
            if front.length == 0 {
                return s.out.is_empty();
            }
            if s.out.len() >= OUT || self.engine.room() == 0 {
                return false;
            }
            let now = cpu::rdtsc();
            if !self.gate().goes(&self.pace, now) {
                return false;
            }
            front.given = now;
            let job = Job { serial: front.serial, commands: front.commands, length: front.length };
            s.out.extend(s.held.pop_front());
            self.slot.job_out(self.kind as usize);
            if let Err(e) = self.engine.submit(job) {
                kwarn!("gpu: a job was not taken: {}", name(e));
                self.told.done(job.serial, Outcome::Killed);
            }
        }
        false
    }

    /// Ends what has ended and starts what can start. On the GPU thread.
    pub fn serve(self: &Arc<Self>) {
        if let Some(f) = self.settle(TURN) {
            self.fail(f);
        }
    }

    /// Loses the device, if it is still there, and starts the engine again
    /// if it stands still. On the GPU thread.
    pub fn fail(self: &Arc<Self>, f: Failure) {
        // (Before the reset, which may cost its process all its devices.)
        let device = self.device.upgrade();
        if let Some(d) = &device {
            d.blame(f.state, self.id(), f.address);
        }
        // The engine stands still, whether the device is still there or not.
        if f.reset {
            self.slot.recover(Some(self.pid), self.kind as usize);
        }
        if let Some(d) = device {
            d.lose(f.state, self.id(), f.address);
        }
    }

    /// [`serve`](Self::serve), up to what lost the device, for `most` jobs.
    fn settle(self: &Arc<Self>, most: usize) -> Option<Failure> {
        let _order = self.order.lock();
        let mut failure: Option<Failure> = None;
        for _ in 0..most {
            // (Its lock is given back before the queue's is taken.)
            let told = self.told.jobs.lock().pop_front();
            let ended = {
                let mut s = self.state.lock();
                match told {
                    Some((serial, outcome, at)) => {
                        let Some(i) = s.out.iter().position(|h| h.serial == serial) else { continue };
                        s.begun = None;
                        let held = s.out.remove(i);
                        self.slot.job_back(self.kind as usize, outcome);
                        self.gate().back(&self.pace);
                        // The engine stands still after a fault, whoever ends
                        // the device meanwhile and whatever came before.
                        let stands = matches!(outcome, Outcome::Fault { .. });
                        if let Some(f) = &mut failure {
                            f.reset |= stands;
                        } else if !s.closed || stands {
                            failure = match outcome {
                                Outcome::Done => None,
                                Outcome::Fault { address } => Some(Failure { state: abi::DEVICE_FAULT, address, reset: true }),
                                Outcome::Hung => Some(Failure { state: abi::DEVICE_HUNG, address: 0, reset: false }),
                                Outcome::Killed => Some(Failure { state: abi::DEVICE_GONE, address: 0, reset: false }),
                            };
                        }
                        held.map(|h| (h, Some(at)))
                    }
                    None if !s.closed && failure.is_none() && self.start(&mut s) => s.held.pop_front().map(|h| (h, None)),
                    None => return failure,
                }
            };
            if let Some((held, at)) = ended {
                if let Some(at) = at {
                    self.slot.job_ended(self.pid, self.kind as usize, held.given, at);
                }
                self.over(held);
            }
        }
        worker::look(self.clone());
        failure
    }

    /// The job has ended: its fences are signalled.
    fn over(&self, held: Held) {
        for (fence, value) in &held.signals {
            // One that somebody has raised past it stays there.
            let _ = fence.signal(*value);
        }
        if let Some(d) = self.device.upgrade() {
            d.jobs.fetch_sub(1, Ordering::AcqRel);
        }
    }

    /// Ends the queue: its jobs end, and all fences they were to signal are
    /// signalled. When it returns the engine runs none of them any more.
    pub fn end(self: &Arc<Self>) {
        let mut ended = self.ended.lock();
        if *ended {
            return;
        }
        let waiting = {
            let mut s = self.state.lock();
            s.closed = true;
            s.waiting.take()
        };
        if let Some((fence, _, place)) = waiting {
            fence.forget(place);
        }
        // An engine that was given up may never answer.
        if !self.slot.is_gone() {
            self.engine.kill();
        }
        if self.settle(usize::MAX).is_some_and(|f| f.reset) {
            let (slot, pid, kind) = (self.slot, self.pid, self.kind as usize);
            worker::later(Box::new(move || slot.recover(Some(pid), kind)));
        }
        let _order = self.order.lock();
        loop {
            let left = {
                let mut s = self.state.lock();
                let out = s.out.pop_front();
                if out.is_some() {
                    self.slot.job_back(self.kind as usize, Outcome::Killed);
                    self.gate().back(&self.pace);
                }
                out.or_else(|| s.held.pop_front())
            };
            let Some(held) = left else { break };
            self.over(held);
        }
        self.gate().remove(&self.pace);
        *ended = true;
    }

    /// How its job in front is doing.
    pub(super) fn watch(&self) -> Seen {
        let mut s = self.state.lock();
        let mut seen = Seen::default();
        let Some(front) = s.out.front() else { return seen };
        if s.closed || self.engine.begun() < front.serial {
            return seen;
        }
        let now = cpu::rdtsc();
        seen.moved = s.begun.is_none();
        let since = *s.begun.get_or_insert(now);
        // One that has ended waits only for the GPU thread, which is here.
        seen.hung = now.saturating_sub(since) >= time::us_to_ticks(super::HUNG_US) && self.told.jobs.lock().is_empty();
        seen
    }

    /// Jobs held back and jobs the engine has (for the self-tests).
    pub fn jobs(&self) -> (usize, usize) {
        let s = self.state.lock();
        (s.held.len(), s.out.len())
    }
}
