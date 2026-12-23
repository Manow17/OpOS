//! The GPU device, `\Device\Gpu` (Phase 8, interfaces D and K): adapters,
//! devices, memory, queues, fences and chains. ARCHITECTURE.md, "The
//! kernel's part", has the design.
//!
//! * `memory.rs`: memory and GPU addresses; `queue.rs`: jobs; `fence.rs`:
//!   fences; `chain.rs`: windows' chains; `test.rs`: the made-up engine.
//! * here: the traits an adapter's driver implements, the device's calls,
//!   and the GPU thread.

#![allow(dead_code)] // Phase 8's pieces fill this in and use it

pub mod chain;
pub mod fence;
pub mod memory;
pub mod queue;
pub mod test;

#[allow(unused_imports)]
pub use {fence::fence_of, memory::memory_of};

use crate::fwcfg;
use crate::ntstatus::*;
use crate::proc::Process;
use crate::sched::{self, Semaphore};
use crate::sync::SpinLock;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::gpu as abi;

pub enum Outcome { Done, Fault { address: u64 }, Hung, Killed }
#[derive(Clone, Copy)]
pub struct Job { pub serial: u64, pub commands: u64, pub length: u64 } // length 0: nothing to do

/// An adapter's driver.
pub trait Engine: Send + Sync {
    fn adapter(&self) -> abi::Adapter;
    fn space(&self) -> Result<Arc<dyn Space>, NtStatus>;
    fn queue(&self, kind: u32, priority: u32, space: Arc<dyn Space>, done: Arc<dyn Done>) -> Result<Arc<dyn Queue>, NtStatus>;
    /// Time each kind of engine has worked, in units of 100 ns.
    fn busy(&self) -> [u64; 3];
    /// Starts the engine again; one beside it that is healthy goes on. Jobs
    /// of queues not killed run again if they had not begun; one that had
    /// ends as `Hung`, and its device is lost: the kernel then kills its queues.
    fn reset(&self) -> Result<(), NtStatus>;
}
/// A device's GPU addresses.
pub trait Space: Send + Sync {
    fn bind(&self, address: u64, frames: &[u64], flags: u32) -> Result<(), NtStatus>;
    /// Returns once no engine can reach the pages any more, its address
    /// caches included.
    fn unbind(&self, address: u64, pages: u64);
}
pub trait Queue: Send + Sync {
    /// Jobs it takes now.
    fn room(&self) -> u32;
    /// The serial of the last job the engine has begun, 0 before the first;
    /// the default is for engines that cannot tell.
    fn begun(&self) -> u64 { u64::MAX }
    /// Starts a job whose waits are over. Never blocks.
    fn submit(&self, job: Job) -> Result<(), NtStatus>;
    /// Its jobs end as `Killed`, also one that hangs; none is running when
    /// this returns.
    fn kill(&self);
}
/// Told of each job once, in the queue's order; may be called from an interrupt.
pub trait Done: Send + Sync { fn done(&self, serial: u64, outcome: Outcome); }

/// The adapters' drivers, in the order found; an adapter's id is one more
/// than its place.
static ENGINES: SpinLock<Vec<Arc<dyn Engine>>> = SpinLock::new(Vec::new());

/// Adds an adapter; returns its id.
pub fn add(engine: Arc<dyn Engine>) -> u32 {
    let mut e = ENGINES.lock();
    e.push(engine);
    e.len() as u32
}

/// The process is going: its devices end (`finish_process` calls it, before
/// the address space goes).
pub fn process_ending(pid: u32) {
    let _ = pid; // no device can be opened yet
}

/// `opos.gpu=` on the command line: which GPUs are used.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Choice {
    /// Not given: those with a manual of their own.
    Proven,
    /// `off`: none, only the software adapter.
    Off,
    /// `try`: also those taken for a relative of a documented chip.
    Try,
}

pub fn choice() -> Choice {
    match fwcfg::value("opos.gpu") {
        None => Choice::Proven,
        Some("off") => Choice::Off,
        Some("try") => Choice::Try,
        Some(other) => {
            kwarn!("GPU: opos.gpu={} is neither off nor try", other);
            Choice::Proven
        }
    }
}

/// An open handle to the device.
pub struct Handle(());

pub fn open() -> Arc<Handle> {
    Arc::new(Handle(()))
}

/// NtDeviceIoControlFile on a handle: bytes in, bytes out, how many.
pub fn ioctl(h: &Handle, p: &Arc<Process>, code: u32, inp: &[u8], out: &mut [u8]) -> Result<usize, NtStatus> {
    match code {
        abi::CHAIN | abi::PRESENT | abi::SHOWN | abi::RELEASE | abi::LOOK => chain::ioctl(h, p, code, inp, out),
        abi::ADAPTERS..=abi::CANCEL if code & 3 == 3 => Err(NOT_SUPPORTED), // piece 2
        _ => Err(INVALID_DEVICE_REQUEST),
    }
}

/// What the GPU thread has to do.
static WORK: SpinLock<VecDeque<Box<dyn FnOnce() + Send>>> = SpinLock::new(VecDeque::new());
static COUNT: Semaphore = Semaphore::new(0);

/// Has the GPU thread call `work`, with no lock held, after what it was
/// given before. Not from an interrupt (it takes memory).
pub fn later(work: Box<dyn FnOnce() + Send>) {
    WORK.lock().push_back(work);
    COUNT.release();
}

/// Starts the GPU thread (priority 16).
pub fn init() {
    sched::spawn_with("gpu", 16, None, || {
        loop {
            COUNT.acquire();
            let work = WORK.lock().pop_front();
            if let Some(work) = work {
                work();
            }
        }
    });
}
