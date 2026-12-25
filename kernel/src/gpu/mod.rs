//! The GPU in the kernel (Phase 8): `\Device\Gpu`. The interface to
//! programs is `opos_winabi::gpu` (D), the one to engines is here (K); the
//! design is in ARCHITECTURE.md, "GPU (Phase 8)".
//!
//! ```text
//!  a handle ── OPEN ──► a device           device.rs
//!                        ├── memory and addresses  memory.rs
//!                        ├── queues and jobs       queue.rs, whose first: pace.rs
//!                        └── chains                chain.rs
//!  fences, shared by handle                fence.rs
//!  adapters, figures, recovery             adapter.rs
//!  what a process may have of small things share.rs
//!  the GPU thread                          worker.rs
//!  engines: the test engine                test.rs    (drivers/xe.rs)
//! ```
//!
//! The kernel never looks into a job. It hands out memory and addresses,
//! holds jobs back until their fences are reached, tells who waits, and
//! starts an engine again that a job has stopped. An engine's page tables
//! keep one program out of another's memory.
//!
//! **Locks**, in this order: the window manager's; the table of devices; a
//! device's; a queue's; a gate's (pace.rs); a chain's; a fence's; an engine's own. The waits
//! that sleep (a device's bindings, a queue's order) come before the
//! spinlocks. Nobody holds one while a function given to [`fence::Fence::when`]
//! runs.

pub mod adapter;
pub mod chain;
pub mod device;
pub mod fence;
pub mod memory;
pub mod pace;
pub mod queue;
pub mod share;
pub mod test;
mod worker;

#[allow(unused_imports)] // chains (piece 15), the screen (14)
pub use {fence::fence_of, memory::memory_of, worker::later};
pub use opos_winabi::gpu as abi;

use crate::fwcfg;
use crate::gui::gamemode;
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use crate::sched::Mutex;
use alloc::sync::Arc;
use device::Device;
use opos_winabi::plain::Plain;

/// A job that has run for this long is hung.
pub const HUNG_US: u64 = 2_000_000;

// ------------------------------------------------- interface K: engines --

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Done,
    Fault { address: u64 },
    Hung,
    Killed,
}

/// Length 0 is a job of nothing: it only ends.
#[derive(Clone, Copy)]
pub struct Job {
    pub serial: u64,
    pub commands: u64,
    pub length: u64,
}

/// An adapter's driver.
///
/// After a `Fault` the engine it happened on may stand still; the GPU
/// thread then calls [`reset`](Engine::reset), and kills the device's queues
/// after that. It does the same when a job runs for [`HUNG_US`].
pub trait Engine: Send + Sync {
    fn adapter(&self) -> abi::Adapter;
    fn space(&self) -> Result<Arc<dyn Space>, NtStatus>;
    fn queue(&self, kind: u32, priority: u32, space: Arc<dyn Space>, done: Arc<dyn Done>) -> Result<Arc<dyn Queue>, NtStatus>;
    /// Time each kind of engine has worked, in units of 100 ns.
    fn busy(&self) -> [u64; 3];
    /// Starts the engine again. Jobs of queues not killed run again if they
    /// had not begun; one that had ends as `Hung`, and its device is lost.
    /// (Where an adapter has several engines, only those that stand still.)
    fn reset(&self) -> Result<(), NtStatus>;
}

/// A device's GPU addresses. Its calls come one at a time.
pub trait Space: Send + Sync {
    /// The range is within the address bits and nothing is bound there. An
    /// error may leave a part of it bound: `unbind` takes that away.
    fn bind(&self, address: u64, frames: &[u64], flags: u32) -> Result<(), NtStatus>;
    /// Returns once no engine can reach the pages any more, its address
    /// caches included: soon, also if an engine stands still. An error: it may
    /// reach them for ever, and is of no more use.
    fn unbind(&self, address: u64, pages: u64) -> Result<(), NtStatus>;
}

pub trait Queue: Send + Sync {
    /// Jobs it takes now.
    fn room(&self) -> u32;
    /// The serial of the last job the engine has begun, 0 before the first: a
    /// job that waits behind another device's is not hung. The default is
    /// for engines that cannot tell.
    fn begun(&self) -> u64 {
        u64::MAX
    }
    /// Starts a job whose waits are over. Never blocks.
    fn submit(&self, job: Job) -> Result<(), NtStatus>;
    /// Its jobs end as `Killed`, one that hangs too; none is running when
    /// this returns: soon, also if the engine stands still.
    fn kill(&self);
}

/// Told of each job once, in the queue's order; may be called from an interrupt.
pub trait Done: Send + Sync {
    fn done(&self, serial: u64, outcome: Outcome);
}

/// Adds an engine; the adapter's id.
pub fn add(engine: Arc<dyn Engine>) -> u32 {
    adapter::add(Some(engine))
}

/// `opos.gpu=` on the command line: which GPUs are used.
#[allow(dead_code)] // Xe-LP's driver (piece 20) asks
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Choice {
    /// Not given: those with a manual of their own.
    Proven,
    /// `off`: none, only the software adapter.
    Off,
    /// `try`: also those taken for a relative of a documented chip.
    Try,
}

#[allow(dead_code)] // as above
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

// -------------------------------------------------------- the device ----

/// The software adapter, the test engine where the harness runs, and the
/// GPU thread. (Drivers of real engines call [`add`].)
pub fn init() {
    worker::start();
    adapter::add(None);
    if fwcfg::fakes() {
        add(test::TestEngine::new());
    }
    kprintln!("  GPU       {} adapter(s)", adapter::list().count);
}

/// An open handle to `\Device\Gpu`.
pub struct Handle {
    waits: fence::Waits,
    /// After OPEN.
    device: Mutex<Option<Arc<Device>>>,
}

pub fn open() -> Arc<Handle> {
    Arc::new(Handle { waits: fence::Waits::new(), device: Mutex::new(None) })
}

impl Drop for Handle {
    fn drop(&mut self) {
        let device = self.device.lock().take();
        if let Some(d) = device {
            d.end();
        }
    }
}

/// The process is going: its devices end, even if another holds a handle to
/// one, and what it was charged with is forgotten.
pub fn process_ending(pid: u32) {
    for d in device::all() {
        if d.pid as u32 == pid {
            d.end();
        }
    }
    adapter::forget_process(pid);
    pace::forget_process(u64::from(pid));
}

impl Handle {
    /// The handle's device. It answers its own process only, whoever else
    /// was given the handle.
    pub fn device(&self, p: &Process) -> Result<Arc<Device>, NtStatus> {
        let d = self.device.lock().clone().ok_or(INVALID_DEVICE_STATE)?;
        if d.pid == p.pid { Ok(d) } else { Err(ACCESS_DENIED) }
    }

    fn open(&self, p: &Arc<Process>, how: &abi::OpenAdapter) -> Result<abi::Adapter, NtStatus> {
        if how.reserved != 0 {
            return Err(INVALID_PARAMETER);
        }
        let mut device = self.device.lock();
        if device.is_some() {
            return Err(INVALID_DEVICE_STATE);
        }
        let slot = adapter::find(how.id).ok_or(INVALID_PARAMETER)?;
        *device = Some(Device::open(p, slot)?);
        Ok(slot.describe())
    }
}

/// One NtDeviceIoControlFile: `data` in, `reply` out; the bytes of `reply`
/// that count.
pub fn ioctl(h: &Handle, p: &Arc<Process>, code: u32, data: &[u8], reply: &mut [u8]) -> Result<usize, NtStatus> {
    match code {
        abi::ADAPTERS => {
            nothing(data)?;
            fits::<abi::Adapters>(reply)?;
            put(reply, &adapter::list())
        }
        abi::OPEN => {
            let how = get(data)?;
            fits::<abi::Adapter>(reply)?;
            put(reply, &h.open(p, &how)?)
        }
        abi::FIGURES => {
            let ask: abi::AskFigures = get(data)?;
            fits::<abi::Figures>(reply)?;
            let slot = adapter::find(ask.adapter).filter(|_| ask.reserved == 0).ok_or(INVALID_PARAMETER)?;
            put(reply, &slot.figures(ask.process))
        }
        abi::CANCEL => {
            nothing(data)?;
            nothing(reply)?;
            h.waits.cancel();
            Ok(0)
        }
        abi::FENCE | abi::VALUE | abi::SIGNAL | abi::WAIT | abi::EVENT => fence::ioctl(&h.waits, p, code, data, reply),
        abi::MEMORY | abi::BIND | abi::QUEUE | abi::SUBMIT | abi::STATE | abi::PRIORITY => h.device(p)?.ioctl(p, code, data, reply),
        abi::CHAIN | abi::PRESENT | abi::SHOWN | abi::RELEASE | abi::LOOK | abi::SCAN | abi::PLACES => chain::ioctl(h, p, code, data, reply),
        // Anyone may ask: every program may open every other here and list them
        // all, so this tells nothing new; and Task Manager runs as any program.
        abi::GAME => {
            nothing(data)?;
            fits::<abi::Game>(reply)?;
            let g = gamemode::game();
            put(reply, &abi::Game { process: g.map_or(0, |g| g.pid), since: g.map_or(0, |g| g.since) })
        }
        _ => Err(INVALID_DEVICE_REQUEST),
    }
}

/// Whether the process owns the display.
fn owns_display(p: &Process) -> bool {
    crate::gui::display::owner() == Some(p.pid)
}

/// A handle of `p` to `object`.
fn give(p: &Process, object: Object) -> Result<u64, NtStatus> {
    // (The object of a full table is dropped outside its lock.)
    let r = p.handles.lock().insert(object);
    r.map_err(|(e, _)| e)
}

// ------------------------------------------------------ what is passed ----

/// The one structure a call was given.
fn get<T: Plain>(data: &[u8]) -> Result<T, NtStatus> {
    T::from_bytes(data).ok_or(INFO_LENGTH_MISMATCH)
}

/// The call takes nothing (or gives nothing).
fn nothing(buffer: &[u8]) -> Result<(), NtStatus> {
    if buffer.is_empty() { Ok(()) } else { Err(INFO_LENGTH_MISMATCH) }
}

/// The reply is one T.
fn fits<T: Plain>(reply: &[u8]) -> Result<(), NtStatus> {
    if reply.len() == size_of::<T>() { Ok(()) } else { Err(INFO_LENGTH_MISMATCH) }
}

/// Writes `v` as the reply; its size.
fn put<T: Plain>(reply: &mut [u8], v: &T) -> Result<usize, NtStatus> {
    fits::<T>(reply)?;
    reply.copy_from_slice(v.as_bytes());
    Ok(reply.len())
}
