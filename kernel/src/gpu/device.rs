//! Devices: what OPEN makes of a handle. A device belongs to the process
//! that opened it and ends with the handle or with the process, whichever
//! goes first: its jobs end, no engine reaches its memory any more, and what
//! was bound is let go.
//!
//! A device whose job faults or hangs is *lost*: its jobs end, their
//! fences are signalled all the same, and SUBMIT, BIND and QUEUE are
//! refused from then on. STATE says what happened first.

use super::adapter::Slot;
use super::memory::Bindings;
use super::queue::Queue;
use super::{Space, abi, fits, get, memory, nothing, owns_display, pace, put, queue};
use crate::mm::pmm;
use crate::ntstatus::*;
use crate::proc::Process;
use crate::sched::Mutex;
use crate::sync::SpinLock;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

/// Most devices a process may have at a time.
const MAX_DEVICES: usize = 64;
/// Most jobs a device holds back.
pub const MAX_HELD: usize = 4096;

pub struct Device {
    pub pid: u64,
    pub(super) slot: &'static Slot,
    /// None: the software adapter's, or ended.
    space: SpinLock<Option<Arc<dyn Space>>>,
    pub(super) bindings: Mutex<Bindings>,
    queues: SpinLock<Vec<Arc<Queue>>>,
    /// Jobs its queues have not ended.
    pub(super) jobs: AtomicUsize,
    state: SpinLock<abi::DeviceState>,
    /// PRIORITY's, for its queues.
    level: AtomicI32,
}

static DEVICES: SpinLock<Vec<Arc<Device>>> = SpinLock::new(Vec::new());

/// Every device there is.
pub fn all() -> Vec<Arc<Device>> {
    DEVICES.lock().clone()
}

impl Device {
    pub fn open(p: &Process, slot: &'static Slot) -> Result<Arc<Device>, NtStatus> {
        slot.admits(p.pid)?;
        if !pmm::user_headroom(4) {
            return Err(INSUFFICIENT_RESOURCES);
        }
        let space = slot.engine.as_ref().map(|e| e.space()).transpose()?;
        let device = Arc::new(Device {
            pid: p.pid,
            slot,
            space: SpinLock::new(space),
            bindings: Mutex::new(Bindings::new()),
            queues: SpinLock::new(Vec::new()),
            jobs: AtomicUsize::new(0),
            state: SpinLock::new(abi::DeviceState { state: abi::DEVICE_WELL, queue: 0, address: 0 }),
            level: AtomicI32::new(0),
        });
        {
            let mut devices = DEVICES.lock();
            if devices.iter().filter(|d| d.pid == p.pid).count() >= MAX_DEVICES {
                return Err(INSUFFICIENT_RESOURCES);
            }
            devices.push(device.clone());
        }
        // An adapter given up, or a process shut out, since it was asked:
        // whoever did that may not have seen this device.
        if let Err(e) = slot.admits(p.pid) {
            device.end();
            return Err(e);
        }
        Ok(device)
    }

    pub fn is_on(&self, slot: &Slot) -> bool {
        core::ptr::eq(self.slot, slot)
    }

    pub fn level(&self) -> i32 {
        self.level.load(Ordering::Relaxed)
    }

    /// PRIORITY: whose jobs go first (see [`pace`]).
    fn prioritize(&self, how: &abi::Priority) -> Result<(), NtStatus> {
        match how.what {
            abi::PRIORITY_CLASS => pace::set_class(self.pid, how.value),
            abi::PRIORITY_LEVEL if pace::is_level(how.value) => {
                self.level.store(how.value, Ordering::Relaxed);
                self.queues().iter().for_each(|q| q.pace.set_level(how.value));
                pace::refresh();
                Ok(())
            }
            _ => Err(INVALID_PARAMETER),
        }
    }

    pub fn queues(&self) -> Vec<Arc<Queue>> {
        self.queues.lock().clone()
    }

    pub fn state(&self) -> abi::DeviceState {
        *self.state.lock()
    }

    fn well(&self) -> Result<(), NtStatus> {
        if self.state().state == abi::DEVICE_WELL { Ok(()) } else { Err(DEVICE_REMOVED) }
    }

    /// Its addresses; an error on the software adapter and on a lost device.
    pub fn space(&self) -> Result<Arc<dyn Space>, NtStatus> {
        if self.slot.engine.is_none() {
            return Err(NOT_SUPPORTED);
        }
        self.well()?;
        self.space.lock().clone().ok_or(DEVICE_REMOVED)
    }

    /// The device is lost from now on, unless it was before: what happened
    /// first is what STATE says.
    pub(super) fn blame(&self, state: u32, queue: u32, address: u64) {
        let mut s = self.state.lock();
        if s.state == abi::DEVICE_WELL {
            *s = abi::DeviceState { state, queue, address };
        }
    }

    /// The device is lost. Once this returns, all its jobs have ended.
    pub fn lose(&self, state: u32, queue: u32, address: u64) {
        self.blame(state, queue, address);
        // One that is added after this look sees the state.
        for q in self.queues() {
            q.end();
        }
    }

    /// The device ends. It may be called more than once, by several.
    pub fn end(self: &Arc<Self>) {
        self.lose(abi::DEVICE_GONE, 0, 0);
        {
            let mut bindings = self.bindings.lock();
            let space = self.space.lock().take();
            let queues = core::mem::take(&mut *self.queues.lock());
            if self.slot.is_gone() {
                // Nobody knows what the engine still reaches.
                self.slot.keep((core::mem::replace(&mut *bindings, Bindings::new()), space, queues));
            } else if let Some(space) = space {
                bindings.cut(self.slot, &*space, 0, u64::MAX);
            }
        }
        let gone = {
            let mut devices = DEVICES.lock();
            devices.iter().position(|d| Arc::ptr_eq(d, self)).map(|i| devices.swap_remove(i))
        };
        drop(gone);
        super::chain::device_ending(self);
    }

    fn queue(self: &Arc<Self>, p: &Process, how: &abi::NewQueue) -> Result<abi::QueueId, NtStatus> {
        if how.kind > abi::QUEUE_COPY || how.priority > 1 {
            return Err(INVALID_PARAMETER);
        }
        let space = self.space()?;
        let engine = self.slot.engine.as_ref().ok_or(NOT_SUPPORTED)?;
        if how.priority > 0 && !owns_display(p) {
            return Err(ACCESS_DENIED);
        }
        if engine.adapter().queues[how.kind as usize] == 0 {
            return Err(NOT_SUPPORTED);
        }
        if self.queues.lock().len() >= abi::MAX_QUEUES || !pmm::user_headroom(8) {
            return Err(INSUFFICIENT_RESOURCES);
        }
        let new = Queue::new(self, self.slot, &**engine, space, how)?;
        let added = {
            let mut queues = self.queues.lock();
            // (Another thread may have added one, or lost the device.)
            if self.state().state != abi::DEVICE_WELL {
                Err(DEVICE_REMOVED)
            } else if queues.len() >= abi::MAX_QUEUES {
                Err(INSUFFICIENT_RESOURCES)
            } else {
                queues.push(new.clone());
                new.id.store(queues.len() as u32, Ordering::Relaxed);
                Ok(queues.len() as u32)
            }
        };
        match added {
            Ok(queue) => Ok(abi::QueueId { queue, reserved: 0 }),
            Err(e) => {
                new.end();
                Err(e)
            }
        }
    }

    fn submit(&self, p: &Process, how: &abi::Submit) -> Result<(), NtStatus> {
        if how.reserved != 0 || how.waits as usize > abi::MAX_POINTS || how.signals as usize > abi::MAX_POINTS {
            return Err(INVALID_PARAMETER);
        }
        let engine = self.slot.engine.as_ref().ok_or(NOT_SUPPORTED)?;
        self.well()?;
        let end = how.commands.checked_add(how.length).filter(|e| *e <= 1 << engine.adapter().address_bits);
        if end.is_none() || how.commands % queue::COMMAND != 0 || how.length % queue::COMMAND != 0 {
            return Err(INVALID_PARAMETER);
        }
        // Queues are numbered from 1, so that 0 is none in a DeviceState.
        let i = (how.queue as usize).checked_sub(1).ok_or(INVALID_PARAMETER)?;
        let queue = self.queues.lock().get(i).cloned().ok_or(INVALID_PARAMETER)?;
        let waits = super::fence::points_of(p, &how.wait, how.waits)?;
        let signals = super::fence::points_of(p, &how.signal, how.signals)?;
        if self.jobs.fetch_add(1, Ordering::AcqRel) >= MAX_HELD {
            self.jobs.fetch_sub(1, Ordering::AcqRel);
            return Err(INSUFFICIENT_RESOURCES);
        }
        queue.submit(how.commands, how.length, waits, signals).inspect_err(|_| {
            self.jobs.fetch_sub(1, Ordering::AcqRel);
        })
    }

    /// The codes that are a device's.
    pub(super) fn ioctl(self: &Arc<Self>, p: &Arc<Process>, code: u32, data: &[u8], reply: &mut [u8]) -> Result<usize, NtStatus> {
        match code {
            abi::MEMORY => {
                let how = get(data)?;
                fits::<abi::NewHandle>(reply)?;
                put(reply, &memory::make(p, self.slot.id, &how)?)
            }
            abi::BIND => {
                let how = get(data)?;
                nothing(reply)?;
                let engine = self.slot.engine.as_ref().ok_or(NOT_SUPPORTED)?;
                self.bind(p, &how, engine.adapter().address_bits)?;
                Ok(0)
            }
            abi::QUEUE => {
                let how = get(data)?;
                fits::<abi::QueueId>(reply)?;
                put(reply, &self.queue(p, &how)?)
            }
            abi::SUBMIT => {
                let how = get(data)?;
                nothing(reply)?;
                self.submit(p, &how)?;
                Ok(0)
            }
            abi::PRIORITY => {
                let how = get(data)?;
                nothing(reply)?;
                self.prioritize(&how)?;
                Ok(0)
            }
            abi::STATE => {
                nothing(data)?;
                fits::<abi::DeviceState>(reply)?;
                put(reply, &self.state())
            }
            _ => Err(INVALID_DEVICE_REQUEST),
        }
    }
}
