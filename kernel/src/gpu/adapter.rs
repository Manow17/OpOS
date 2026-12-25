//! Adapters: the engines there are and the software adapter, what each
//! process has used of them, and their recovery.
//!
//! **Recovery** is the GPU thread's. A job that faults or hangs has its
//! engine started again ([`Slot::recover`]) and its device lost; the
//! process that caused it is charged for the reset, and after three in a
//! minute it loses its other devices there too and may open none. Then an
//! empty job (the *probe*) shows whether the engine works. When a reset
//! fails, or the probe never ends, the adapter is given up: its devices are
//! gone and it is listed no more. (Nothing else gives it up: a probe that
//! finds no memory is tried again.) Whether such an engine still writes to
//! memory nobody can say, so what was bound for it is never freed.

use super::device::{self, Device};
use super::memory;
use super::pace::Gate;
use super::{Done, Engine, Job, Outcome, Queue, Space, abi, worker};
use crate::arch::cpu;
use crate::mm::pmm;
use crate::ntstatus::*;
use crate::sync::SpinLock;
use crate::{percpu, proc, time};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::any::Any;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use opos_winabi::plain::Plain;

/// Resets within [`MINUTE_US`] that shut a process out.
const RESETS: usize = 3;
const MINUTE_US: u64 = 60_000_000;
/// An engine that has jobs, began none and ended none for this long has
/// stopped.
const STALLED_US: u64 = 4_000_000;

/// One adapter. Never freed.
pub struct Slot {
    pub id: u32,
    /// None: the software adapter.
    pub engine: Option<Arc<dyn Engine>>,
    gone: AtomicBool,
    accounts: SpinLock<Vec<Account>>,
    /// By QUEUE_*: when a job ended last (TSC), for the time the next took.
    ended: [AtomicU64; 3],
    /// By QUEUE_*: jobs the engine has, and when one was seen to begin or
    /// end, or the first was given to it (TSC).
    out: [AtomicUsize; 3],
    moved: [AtomicU64; 3],
    /// By QUEUE_*: whose jobs go first.
    pub(super) gates: [Gate; 3],
    /// The probes' addresses: none are bound. Made with the adapter, so that
    /// recovery needs no memory for it.
    empty: Option<Arc<dyn Space>>,
    probe: SpinLock<Option<Probe>>,
    /// What a given-up engine may still reach.
    kept: SpinLock<Vec<Box<dyn Any + Send>>>,
}

/// What a process has used. It lasts as long as the process.
struct Account {
    pid: u64,
    busy: [u64; 3],
    jobs: u64,
    resets: u64,
    /// When the last resets were (TSC), the oldest first.
    recent: Vec<u64>,
    barred: bool,
}

/// The empty job after a reset.
struct Probe {
    kind: usize,
    /// None: it could not be made yet.
    job: Option<(Arc<dyn Queue>, Arc<Told>)>,
    begun: Option<u64>,
}

struct Told(AtomicBool);

impl Done for Told {
    fn done(&self, _serial: u64, _outcome: Outcome) {
        self.0.store(true, Ordering::Release);
        worker::wake();
    }
}

static SLOTS: SpinLock<Vec<&'static Slot>> = SpinLock::new(Vec::new());

fn slots() -> Vec<&'static Slot> {
    SLOTS.lock().clone()
}

/// Calls `f` for every adapter's gates.
pub(super) fn gates(f: impl Fn(&Gate)) {
    slots().iter().flat_map(|s| &s.gates).for_each(f);
}

/// Adds an adapter; its id.
pub(super) fn add(engine: Option<Arc<dyn Engine>>) -> u32 {
    static LAST: AtomicU32 = AtomicU32::new(0);
    let id = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    let empty = engine.as_ref().and_then(|e| e.space().ok());
    let slot = Slot {
        id,
        engine,
        gone: AtomicBool::new(false),
        accounts: SpinLock::new(Vec::new()),
        ended: [const { AtomicU64::new(0) }; 3],
        out: [const { AtomicUsize::new(0) }; 3],
        moved: [const { AtomicU64::new(0) }; 3],
        gates: [const { Gate::new() }; 3],
        empty,
        probe: SpinLock::new(None),
        kept: SpinLock::new(Vec::new()),
    };
    SLOTS.lock().push(Box::leak(Box::new(slot)));
    id
}

pub fn find(id: u32) -> Option<&'static Slot> {
    SLOTS.lock().iter().find(|s| s.id == id).copied()
}

/// The adapters there are, the software adapter last.
pub fn list() -> abi::Adapters {
    let mut all = abi::Adapters::zeroed();
    let there = slots();
    let engines = there.iter().filter(|s| s.engine.is_some() && !s.is_gone()).take(abi::MAX_ADAPTERS - 1);
    for s in engines.chain(there.iter().filter(|s| s.engine.is_none()).take(1)) {
        all.list[all.count as usize] = s.describe();
        all.count += 1;
    }
    all
}

/// The process has ended. (So have others whose last reset was charged
/// after this was called for them.)
pub(super) fn forget_process(pid: u32) {
    for s in slots() {
        let known: Vec<u64> = s.accounts.lock().iter().map(|a| a.pid).collect();
        for gone in known.into_iter().filter(|p| *p as u32 == pid || proc::find(*p).is_none()) {
            let mut accounts = s.accounts.lock();
            let account = accounts.iter().position(|a| a.pid == gone).map(|i| accounts.swap_remove(i));
            drop(accounts);
            drop(account);
        }
    }
}

impl Slot {
    pub fn is_gone(&self) -> bool {
        self.gone.load(Ordering::Acquire)
    }

    pub fn describe(&self) -> abi::Adapter {
        let mut a = match &self.engine {
            Some(e) => e.adapter(),
            None => software(),
        };
        (a.id, a.memory) = (self.id, memory::limit());
        a
    }

    /// Whether `pid` may open a device here.
    pub fn admits(&self, pid: u64) -> Result<(), NtStatus> {
        if self.is_gone() {
            return Err(DEVICE_REMOVED);
        }
        if self.accounts.lock().iter().any(|a| a.pid == pid && a.barred) { Err(ACCESS_DENIED) } else { Ok(()) }
    }

    fn account<R>(&self, pid: u64, f: impl FnOnce(&mut Account) -> R) -> R {
        let mut accounts = self.accounts.lock();
        let i = accounts.iter().position(|a| a.pid == pid).unwrap_or_else(|| {
            accounts.push(Account { pid, busy: [0; 3], jobs: 0, resets: 0, recent: Vec::new(), barred: false });
            accounts.len() - 1
        });
        f(&mut accounts[i])
    }

    /// A job of `pid` that was given to the engine at `given` ended at
    /// `ended` (TSC).
    pub fn job_ended(&self, pid: u64, kind: usize, given: u64, ended: u64) {
        // It began when it was given, or when the one before it ended.
        let before = self.ended[kind].fetch_max(ended, Ordering::Relaxed);
        let took = time::ticks_to_ns(ended.saturating_sub(given.max(before))) / 100;
        self.account(pid, |a| {
            a.busy[kind] += took;
            a.jobs += 1;
        });
    }

    /// The engine did something, or has something to do from now on.
    fn moved(&self, kind: usize) {
        self.moved[kind].store(cpu::rdtsc(), Ordering::Relaxed);
    }

    /// An engine took a job.
    pub(super) fn job_out(&self, kind: usize) {
        if self.out[kind].fetch_add(1, Ordering::AcqRel) == 0 {
            self.moved(kind);
        }
        worker::job_out();
    }

    /// One of them has ended. (That it was killed says nothing of the engine.)
    pub(super) fn job_back(&self, kind: usize, how: Outcome) {
        self.out[kind].fetch_sub(1, Ordering::AcqRel);
        if how != Outcome::Killed {
            self.moved(kind);
        }
        worker::job_back();
    }

    /// FIGURES: of one process, or (0) of all.
    pub fn figures(&self, pid: u64) -> abi::Figures {
        let mut f = abi::Figures { busy: [0; 3], memory: memory::used(self.id, pid), jobs: 0, resets: 0 };
        for a in self.accounts.lock().iter().filter(|a| pid == 0 || a.pid == pid) {
            f.jobs += a.jobs;
            f.resets += a.resets;
            for (sum, b) in f.busy.iter_mut().zip(a.busy) {
                *sum += b;
            }
        }
        if let Some(e) = self.engine.as_ref().filter(|_| pid == 0) {
            f.busy = e.busy();
        }
        f
    }

    // ---------------------------------------------------------- recovery --

    /// Starts the engine again after a job of `guilty` (None: nobody's)
    /// stopped it, and has an empty job of `kind` run on it. On the GPU
    /// thread.
    pub(super) fn recover(&'static self, guilty: Option<u64>, kind: usize) {
        let Some(engine) = self.engine.as_ref().filter(|_| !self.is_gone()) else { return };
        if let Some(pid) = guilty {
            self.charge_reset(pid);
        }
        if let Err(e) = engine.reset() {
            kwarn!("gpu: adapter {} does not start again: {}", self.id, name(e));
            self.give_up();
            return;
        }
        self.moved(kind);
        let old = self.probe.lock().replace(Probe { kind, job: self.probe_job(kind), begun: None });
        if let Some((queue, _)) = old.and_then(|p| p.job) {
            queue.kill();
        }
    }

    /// Gives an engine of `kind` an empty job; None if there is no room for it.
    fn probe_job(&self, kind: usize) -> Option<(Arc<dyn Queue>, Arc<Told>)> {
        let engine = self.engine.as_ref()?;
        let ended = Arc::new(Told(AtomicBool::new(false)));
        let space = self.empty.clone().or_else(|| engine.space().ok())?;
        let queue = engine.queue(kind as u32, 0, space, ended.clone()).ok()?;
        queue.submit(Job { serial: 1, commands: 0, length: 0 }).ok()?;
        Some((queue, ended))
    }

    fn charge_reset(&self, pid: u64) {
        let now = cpu::rdtsc();
        let shut_out = self.account(pid, |a| {
            a.resets += 1;
            a.recent.retain(|t| now.saturating_sub(*t) < time::us_to_ticks(MINUTE_US));
            a.recent.push(now);
            a.recent.len() >= RESETS && !core::mem::replace(&mut a.barred, true)
        });
        if shut_out {
            kwarn!("gpu: process {pid} stopped adapter {} {RESETS} times in a minute and is shut out", self.id);
            for d in device::all().iter().filter(|d| d.pid == pid && d.is_on(self)) {
                d.lose(abi::DEVICE_HUNG, 0, 0);
            }
        }
    }

    /// The adapter is of no more use. On the GPU thread.
    pub fn give_up(&'static self) {
        if self.gone.swap(true, Ordering::AcqRel) {
            return;
        }
        kwarn!("gpu: adapter {} is given up", self.id);
        // Its queue may be one the engine still looks at.
        let probe = self.probe.lock().take();
        if let Some((queue, _)) = probe.and_then(|p| p.job) {
            self.keep(queue);
        }
        for d in device::all().iter().filter(|d| d.is_on(self)) {
            d.lose(abi::DEVICE_GONE, 0, 0);
        }
    }

    /// Keeps for ever what a given-up engine may still reach.
    pub(super) fn keep(&self, what: impl Any + Send) {
        self.kept.lock().push(Box::new(what));
    }

    /// Whether the empty job after a reset has not ended yet.
    pub(super) fn probing(&self) -> bool {
        self.probe.lock().is_some()
    }

    /// Looks for a probe that ended or never will, and for an engine that
    /// stopped without a job to blame.
    fn watch(&'static self) {
        let now = cpu::rdtsc();
        let late = |since: u64, us: u64| now.saturating_sub(since) > time::us_to_ticks(us);
        let still = |kind: usize| late(self.moved[kind].load(Ordering::Relaxed), STALLED_US);
        let current = self.probe.lock().take();
        if let Some(mut p) = current {
            let kind = p.kind;
            let Some((queue, ended)) = &p.job else {
                p.job = self.probe_job(kind);
                self.moved(kind);
                *self.probe.lock() = Some(p);
                return;
            };
            if ended.0.load(Ordering::Acquire) {
                self.moved(kind);
                queue.kill();
                return;
            }
            let hangs = queue.begun() >= 1 && late(*p.begun.get_or_insert(now), super::HUNG_US);
            *self.probe.lock() = Some(p);
            if hangs || still(kind) {
                self.give_up();
            }
            return;
        }
        let stopped = (0..3).find(|&k| self.out[k].load(Ordering::Acquire) > 0 && still(k));
        if let Some(kind) = stopped {
            kwarn!("gpu: adapter {} began no job for {} s", self.id, STALLED_US / 1_000_000);
            self.recover(None, kind);
        }
    }
}

/// Whether an adapter waits for its probe.
pub(super) fn any_probing() -> bool {
    SLOTS.lock().iter().any(|s| s.engine.is_some() && s.probing())
}

/// Looks after every adapter: jobs that hang, engines that stopped.
pub(super) fn watch_all() {
    let devices: Vec<Arc<Device>> = device::all();
    for s in slots().into_iter().filter(|s| s.engine.is_some() && !s.is_gone()) {
        for d in devices.iter().filter(|d| d.is_on(s)) {
            for q in d.queues() {
                let seen = q.watch();
                if seen.moved {
                    s.moved(q.kind as usize);
                }
                if seen.hung {
                    kwarn!("gpu: a job of process {} has run for {} s: adapter {} starts again", d.pid, super::HUNG_US / 1_000_000, s.id);
                    d.blame(abi::DEVICE_HUNG, q.id(), 0);
                    s.recover(Some(d.pid), q.kind as usize);
                    d.lose(abi::DEVICE_HUNG, q.id(), 0);
                }
            }
        }
        s.watch();
    }
}

/// The software adapter: memory, fences and chains; its jobs run in the
/// program.
fn software() -> abi::Adapter {
    let mut a = abi::Adapter::zeroed();
    a.kind = abi::KIND_SOFTWARE;
    a.flags = abi::ADAPTER_CACHED;
    a.units = percpu::online_count() as u32;
    // QueryPerformanceCounter's.
    a.timer = time::tsc_hz();
    a.address_bits = 47;
    write_name(&mut a.name, "OpOS software adapter");
    a
}

/// Writes `text`, which leaves room for the 0 at the end.
pub(super) fn write_name(name: &mut [u16; 64], text: &str) {
    let room = name.len() - 1;
    for (to, from) in name[..room].iter_mut().zip(text.encode_utf16()) {
        *to = from;
    }
}

/// At most half of the machine's memory.
pub(super) fn half_of_memory() -> u64 {
    pmm::stats().managed / 2
}
