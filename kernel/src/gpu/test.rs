//! The test engine: a GPU made up in software, there only with `opos.fakes`,
//! so that submission, fences, addresses and recovery run in QEMU as they
//! would over a card.
//!
//! It has three engines (graphics, compute, copies), a thread each, which
//! run small programs through page tables of their own: four levels, 48
//! bits, like a processor's. Each engine keeps translations in an address
//! cache that only a flush empties, so a forgotten flush is seen as an
//! access to memory that was given back. A fault stops an engine until
//! [`Engine::reset`], as on a card.
//!
//! A program is a run of commands of four words (64 bits each):
//!
//! | Word 0 | 1 | 2 | 3 | |
//! | --- | --- | --- | --- | --- |
//! | `END` | | | | ends the job (so does the last command) |
//! | `FILL` | address | bytes | value | writes the value's low byte |
//! | `COPY` | to | from | bytes | upwards |
//! | `WRITE` | address | value | | a word |
//! | `WAIT` | address | value | | until the word there is at least the value |
//! | `HANG` | | | | never ends |
//! | `SPIN` | microseconds | | | works that long |
//! | `TURN` | address | | | writes which turn of the engine's this is |
//! | `NOW` | address | | | writes the time (TSC) |
//!
//! Anything else is a fault at the command's own address.

use super::{Done, Engine, Job, Outcome, Queue, Space, abi, adapter, memory};
use crate::arch::cpu;
use crate::mm::{PAGE_SIZE, phys_to_virt};
use crate::ntstatus::*;
use crate::sched::{self, Mutex, WaitQueue};
use crate::sync::SpinLock;
use crate::time;
use alloc::collections::VecDeque;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use opos_winabi::plain::Plain;

pub const END: u64 = 0;
pub const FILL: u64 = 1;
pub const COPY: u64 = 2;
pub const WRITE: u64 = 3;
pub const WAIT: u64 = 4;
pub const HANG: u64 = 5;
pub const SPIN: u64 = 6;
pub const TURN: u64 = 7;
pub const NOW: u64 = 8;
/// Bytes of a command.
const COMMAND: u64 = 32;

const ADDRESS_BITS: u32 = 48;
const KINDS: usize = 3;
/// Jobs a queue takes: one runs, one is ready.
const ROOM: usize = 2;
/// Translations an engine keeps.
const CACHE: usize = 64;
/// Above most programs: a real engine takes no processor from them, and
/// they none from it.
const PRIORITY: u8 = 12;

// ---------------------------------------------------------- addresses ----

const PRESENT: u64 = 1;
const WRITABLE: u64 = 2;
const FRAME: u64 = 0x000F_FFFF_FFFF_F000;

/// Page tables, and the engines that may keep parts of them.
pub struct TestSpace {
    /// Never given again.
    id: u64,
    root: u64,
    /// Held while an entry is changed.
    tables: Mutex<()>,
    shared: Arc<Shared>,
}

/// Those there are: how the engine knows its own behind a `dyn Space`.
static SPACES: SpinLock<Vec<Weak<TestSpace>>> = SpinLock::new(Vec::new());

fn table(frame: u64) -> &'static [AtomicU64; 512] {
    // SAFETY: a frame that holds a page table of this module (or is given
    // back only once no engine reads it), in the direct map; atomics only.
    unsafe { &*(phys_to_virt(frame) as *const [AtomicU64; 512]) }
}

fn index(address: u64, level: u32) -> usize {
    (address >> (12 + 9 * level) & 511) as usize
}

impl TestSpace {
    fn new(shared: Arc<Shared>) -> Result<Arc<TestSpace>, NtStatus> {
        static LAST: AtomicU64 = AtomicU64::new(0);
        let root = memory::map_table()?;
        let space = Arc::new(TestSpace { id: LAST.fetch_add(1, Ordering::Relaxed) + 1, root, tables: Mutex::new(()), shared });
        SPACES.lock().push(Arc::downgrade(&space));
        Ok(space)
    }

    /// The one behind an engine's `dyn Space`.
    pub fn of(space: &Arc<dyn Space>) -> Option<Arc<TestSpace>> {
        let same = |s: &&Weak<TestSpace>| core::ptr::addr_eq(s.as_ptr(), Arc::as_ptr(space));
        SPACES.lock().iter().find(same).and_then(Weak::upgrade)
    }

    /// The entry of the page at `address`; with `make`, tables on the way
    /// that are missing are made.
    fn entry(&self, address: u64, make: bool) -> Result<Option<&'static AtomicU64>, NtStatus> {
        let mut at = self.root;
        for level in (1..=3).rev() {
            let e = &table(at)[index(address, level)];
            let mut v = e.load(Ordering::Acquire);
            if v & PRESENT == 0 {
                if !make {
                    return Ok(None);
                }
                v = memory::map_table()? | PRESENT;
                e.store(v, Ordering::Release);
            }
            at = v & FRAME;
        }
        Ok(Some(&table(at)[index(address, 0)]))
    }

    fn clear(&self, address: u64, pages: u64) {
        let _tables = self.tables.lock();
        for i in 0..pages {
            if let Ok(Some(e)) = self.entry(address + i * PAGE_SIZE, false) {
                e.store(0, Ordering::Release);
            }
        }
    }

    /// Every page bound, with its frame (for the self-tests).
    pub fn frames(&self) -> Vec<(u64, u64)> {
        let _tables = self.tables.lock();
        let mut all = Vec::new();
        walk(self.root, 3, 0, &mut |address, frame| all.push((address, frame)), &mut |_| {});
        all
    }
}

/// Calls `page` for each page under a table, and `done` for each table
/// under it once its pages were seen.
fn walk(frame: u64, level: u32, base: u64, page: &mut dyn FnMut(u64, u64), done: &mut dyn FnMut(u64)) {
    for (i, e) in table(frame).iter().enumerate() {
        let v = e.load(Ordering::Acquire);
        if v & PRESENT == 0 {
            continue;
        }
        let address = base | (i as u64) << (12 + 9 * level);
        if level == 0 {
            page(address, v & FRAME);
        } else {
            walk(v & FRAME, level - 1, address, page, done);
            done(v & FRAME);
        }
    }
}

impl Space for TestSpace {
    fn bind(&self, address: u64, frames: &[u64], flags: u32) -> Result<(), NtStatus> {
        let _tables = self.tables.lock();
        let writable = if flags & abi::BIND_WRITE != 0 { WRITABLE } else { 0 };
        for (i, frame) in frames.iter().enumerate() {
            let at = address + i as u64 * PAGE_SIZE;
            match self.entry(at, true) {
                Ok(Some(e)) => {
                    debug_assert!(e.load(Ordering::Acquire) == 0, "bound twice");
                    e.store(frame | writable | PRESENT, Ordering::Release);
                }
                Ok(None) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn unbind(&self, address: u64, pages: u64) -> Result<(), NtStatus> {
        self.clear(address, pages);
        self.shared.units.flush(self.id);
        if self.shared.is_broken(Break::Hold) { Err(IO_DEVICE_ERROR) } else { Ok(()) }
    }
}

impl Drop for TestSpace {
    fn drop(&mut self) {
        SPACES.lock().retain(|s| !core::ptr::eq(s.as_ptr(), self));
        // No queue is left that runs in it.
        self.shared.units.flush(self.id);
        walk(self.root, 3, 0, &mut |_, _| {}, &mut |t| memory::unmap_table(t));
        memory::unmap_table(self.root);
    }
}

// ------------------------------------------------------------ engines ----

/// The three engines' address caches. An engine holds its own while it
/// reads or writes a page, so that who has flushed it knows that no access
/// through an old translation goes on.
struct Units {
    caches: [Mutex<Cache>; KINDS],
}

/// Translations: the space, the page's address, the entry.
type Cache = VecDeque<(u64, u64, u64)>;

impl Units {
    fn flush(&self, space: u64) {
        for c in &self.caches {
            c.lock().retain(|(s, _, _)| *s != space);
        }
    }
}

/// One of the three.
struct Unit {
    kind: usize,
    /// Queues with jobs, in turn.
    ready: SpinLock<VecDeque<Arc<TestQueue>>>,
    wake: WaitQueue,
    /// Taken before `ready`.
    current: SpinLock<Option<Running>>,
    /// Told when `current` changes.
    changed: WaitQueue,
    /// A fault stopped it (or a [`Break`]): it begins nothing.
    stopped: AtomicBool,
    /// The run that is to end as `Hung`.
    strike: AtomicU64,
    busy: AtomicU64,
}

/// A job's turn on an engine.
struct Running {
    queue: Arc<TestQueue>,
    /// Counted from 1.
    run: u64,
    since: u64,
}

struct Shared {
    kinds: [Unit; KINDS],
    units: Units,
    /// See [`TestEngine::break_down`].
    broken: AtomicU32,
}

pub struct TestEngine(Arc<Shared>);

/// How a test breaks an engine for good.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Break {
    /// It cannot be started again.
    Reset = 1,
    /// After a reset it never ends a job of nothing.
    Empty = 2,
    /// After a reset it begins no job.
    Silent = 3,
    /// Its engine for compute stops at once, and tells nobody. A reset
    /// starts it.
    Stall = 4,
    /// The same, and no reset starts it.
    Dead = 5,
    /// It does not say that it has let go of pages.
    Hold = 6,
}

struct TestQueue {
    me: Weak<TestQueue>,
    shared: Arc<Shared>,
    kind: usize,
    space: Arc<TestSpace>,
    done: Arc<dyn Done>,
    jobs: SpinLock<VecDeque<Job>>,
    begun: AtomicU64,
    killed: AtomicBool,
    /// Its engine has it in `ready`, or runs it.
    listed: AtomicBool,
}

impl TestEngine {
    pub fn new() -> Arc<TestEngine> {
        let unit = |kind| Unit {
            kind,
            ready: SpinLock::new(VecDeque::new()),
            wake: WaitQueue::new(),
            current: SpinLock::new(None),
            changed: WaitQueue::new(),
            stopped: AtomicBool::new(false),
            strike: AtomicU64::new(0),
            busy: AtomicU64::new(0),
        };
        let units = Units { caches: [const { Mutex::new(VecDeque::new()) }; KINDS] };
        let shared = Arc::new(Shared { kinds: [unit(0), unit(1), unit(2)], units, broken: AtomicU32::new(0) });
        for kind in 0..KINDS {
            let shared = shared.clone();
            sched::spawn_with("gpu-test", PRIORITY, None, move || shared.run(&shared.kinds[kind]));
        }
        Arc::new(TestEngine(shared))
    }

    /// From the next reset on, but for `Stall`, `Dead` and `Hold`.
    pub fn break_down(&self, how: Break) {
        self.0.broken.store(how as u32, Ordering::Release);
        if matches!(how, Break::Stall | Break::Dead) {
            self.0.kinds[abi::QUEUE_COMPUTE as usize].stopped.store(true, Ordering::Release);
        }
    }

    /// Lets its threads rest (what was given up stays so).
    pub fn mend(&self) {
        self.0.broken.store(0, Ordering::Release);
    }
}

impl Engine for TestEngine {
    fn adapter(&self) -> abi::Adapter {
        let mut a = abi::Adapter::zeroed();
        a.kind = abi::KIND_TEST;
        a.flags = abi::ADAPTER_CACHED;
        a.queues = [1; KINDS];
        a.units = 1;
        a.address_bits = ADDRESS_BITS;
        adapter::write_name(&mut a.name, "OpOS test engine");
        a
    }

    fn space(&self) -> Result<Arc<dyn Space>, NtStatus> {
        Ok(TestSpace::new(self.0.clone())?)
    }

    fn queue(&self, kind: u32, _priority: u32, space: Arc<dyn Space>, done: Arc<dyn Done>) -> Result<Arc<dyn Queue>, NtStatus> {
        let space = TestSpace::of(&space).ok_or(INVALID_PARAMETER)?;
        Ok(Arc::new_cyclic(|me| TestQueue {
            me: me.clone(),
            shared: self.0.clone(),
            kind: kind as usize,
            space,
            done,
            jobs: SpinLock::new(VecDeque::with_capacity(ROOM)),
            begun: AtomicU64::new(0),
            killed: AtomicBool::new(false),
            listed: AtomicBool::new(false),
        }))
    }

    fn busy(&self) -> [u64; 3] {
        core::array::from_fn(|k| time::ticks_to_ns(self.0.kinds[k].busy.load(Ordering::Relaxed)) / 100)
    }

    fn reset(&self) -> Result<(), NtStatus> {
        if self.0.is_broken(Break::Reset) {
            return Err(IO_DEVICE_ERROR);
        }
        for u in &self.0.kinds {
            let dead = self.0.is_broken(Break::Dead) && u.kind == abi::QUEUE_COMPUTE as usize;
            u.reset(dead || self.0.is_broken(Break::Silent));
        }
        Ok(())
    }
}

impl Queue for TestQueue {
    fn room(&self) -> u32 {
        (ROOM - self.jobs.lock().len()) as u32
    }

    fn submit(&self, job: Job) -> Result<(), NtStatus> {
        {
            let mut jobs = self.jobs.lock();
            if self.killed.load(Ordering::Acquire) {
                return Err(DEVICE_REMOVED);
            }
            if jobs.len() >= ROOM {
                return Err(DEVICE_NOT_READY);
            }
            jobs.push_back(job);
        }
        self.list();
        Ok(())
    }

    fn kill(&self) {
        {
            // With the jobs' lock, so that none is taken after this.
            let _jobs = self.jobs.lock();
            self.killed.store(true, Ordering::Release);
        }
        let unit = self.unit();
        unit.changed.wait_until(|| !unit.current.lock().as_ref().is_some_and(|r| core::ptr::eq(&*r.queue, self)));
        loop {
            let job = self.jobs.lock().pop_front();
            let Some(job) = job else { break };
            self.done.done(job.serial, Outcome::Killed);
        }
    }

    fn begun(&self) -> u64 {
        self.begun.load(Ordering::Acquire)
    }
}

impl TestQueue {
    fn unit(&self) -> &Unit {
        &self.shared.kinds[self.kind]
    }

    /// Puts it in its engine's list, unless it is there.
    fn list(&self) {
        let Some(me) = self.me.upgrade().filter(|_| !self.listed.swap(true, Ordering::AcqRel)) else { return };
        let unit = self.unit();
        unit.ready.lock().push_back(me);
        unit.wake.wake_all();
    }
}

impl Unit {
    /// Starts it again if it stands still or its job is one that hangs.
    fn reset(&self, silent: bool) {
        let run = {
            let current = self.current.lock();
            let limit = time::us_to_ticks(super::HUNG_US / 20 * 19);
            current.as_ref().filter(|r| cpu::rdtsc().saturating_sub(r.since) >= limit).map(|r| r.run)
        };
        if let Some(run) = run {
            self.strike.store(run, Ordering::Release);
            self.changed.wait_until(|| self.current.lock().as_ref().is_none_or(|r| r.run != run));
        }
        self.stopped.store(silent, Ordering::Release);
        self.wake.wake_all();
    }
}

impl Shared {
    fn is_broken(&self, how: Break) -> bool {
        self.broken.load(Ordering::Acquire) == how as u32
    }

    /// An engine's thread.
    fn run(&self, unit: &Unit) {
        let mut run = 0;
        loop {
            unit.wake.wait_until(|| !unit.stopped.load(Ordering::Acquire) && !unit.ready.lock().is_empty());
            run += 1;
            let since = cpu::rdtsc();
            let queue = {
                let mut current = unit.current.lock();
                let Some(queue) = unit.ready.lock().pop_front() else { continue };
                *current = Some(Running { queue: queue.clone(), run, since });
                queue
            };
            let job = if queue.killed.load(Ordering::Acquire) { None } else { queue.jobs.lock().front().copied() };
            let mut outcome = None;
            if let Some(job) = job {
                queue.begun.store(job.serial, Ordering::Release);
                let o = Turn { shared: self, unit, queue: &queue, run }.execute(&job);
                if matches!(o, Outcome::Fault { .. }) {
                    unit.stopped.store(true, Ordering::Release);
                }
                queue.jobs.lock().pop_front();
                outcome = Some((job.serial, o));
            }
            unit.busy.fetch_add(cpu::rdtsc().saturating_sub(since), Ordering::Relaxed);
            // Told before `kill`, which waits for this turn, tells of the
            // jobs behind.
            if let Some((serial, o)) = outcome {
                queue.done.done(serial, o);
            }
            let over = unit.current.lock().take();
            drop(over);
            unit.changed.wake_all();
            queue.listed.store(false, Ordering::Release);
            if !queue.killed.load(Ordering::Acquire) && !queue.jobs.lock().is_empty() {
                queue.list();
            }
        }
    }
}

/// A job's turn on an engine, as the job's commands see it.
struct Turn<'a> {
    shared: &'a Shared,
    unit: &'a Unit,
    queue: &'a TestQueue,
    run: u64,
}

impl Turn<'_> {
    fn execute(&self, job: &Job) -> Outcome {
        if job.length == 0 {
            while self.shared.is_broken(Break::Empty) {
                if let Err(e) = self.rest(500) {
                    return e;
                }
            }
            return Outcome::Done;
        }
        self.commands(job).err().unwrap_or(Outcome::Done)
    }

    fn commands(&self, job: &Job) -> Result<(), Outcome> {
        let (mut at, end) = (job.commands, job.commands + job.length);
        while at < end {
            self.go_on()?;
            let wrong = Outcome::Fault { address: at };
            if end - at < COMMAND {
                return Err(wrong);
            }
            let mut bytes = [0; COMMAND as usize];
            self.read(at, &mut bytes)?;
            let word = |i: usize| u64::from_le_bytes(core::array::from_fn(|b| bytes[i * 8 + b]));
            let (a, b, c) = (word(1), word(2), word(3));
            match word(0) {
                END => return Ok(()),
                FILL => self.pieces(a, b, |to, n| self.access(to, n, true, |p| {
                    // SAFETY: `access` gives a place for n bytes.
                    unsafe { core::ptr::write_bytes(p, c as u8, n) };
                }))?,
                COPY => self.copy(a, b, c)?,
                WRITE => self.word(a, true, |w| w.store(b, Ordering::Release))?,
                WAIT => {
                    while self.word(a, false, |w| w.load(Ordering::Acquire))? < b {
                        self.rest(50)?;
                    }
                }
                HANG => self.rest(u64::MAX)?,
                SPIN => self.rest(a)?,
                TURN => self.word(a, true, |w| w.store(self.run, Ordering::Release))?,
                NOW => self.word(a, true, |w| w.store(cpu::rdtsc(), Ordering::Release))?,
                _ => return Err(wrong),
            }
            at += COMMAND;
        }
        Ok(())
    }

    /// Whether the job may go on.
    fn go_on(&self) -> Result<(), Outcome> {
        if self.queue.killed.load(Ordering::Acquire) {
            Err(Outcome::Killed)
        } else if self.unit.strike.load(Ordering::Acquire) == self.run {
            Err(Outcome::Hung)
        } else {
            Ok(())
        }
    }

    /// Lets `us` microseconds pass.
    fn rest(&self, us: u64) -> Result<(), Outcome> {
        let end = cpu::rdtsc().saturating_add(time::us_to_ticks(us));
        loop {
            self.go_on()?;
            let left = time::ticks_to_us(end.saturating_sub(cpu::rdtsc()));
            if left == 0 {
                return Ok(());
            }
            sched::sleep_us(left.min(500));
        }
    }

    /// Calls `f` for each part of a range that lies in one page (and is not
    /// long, so that the job can be stopped between two).
    fn pieces(&self, at: u64, bytes: u64, mut f: impl FnMut(u64, usize) -> Result<(), Outcome>) -> Result<(), Outcome> {
        let mut done = 0;
        while done < bytes {
            self.go_on()?;
            let from = at.checked_add(done).ok_or(Outcome::Fault { address: at })?;
            let n = (PAGE_SIZE - from % PAGE_SIZE).min(bytes - done);
            f(from, n as usize)?;
            done += n;
        }
        Ok(())
    }

    fn copy(&self, to: u64, from: u64, bytes: u64) -> Result<(), Outcome> {
        let mut buffer = [0; 512];
        let mut done = 0;
        while done < bytes {
            self.go_on()?;
            let n = (bytes - done).min(buffer.len() as u64) as usize;
            let part = |at: u64| at.checked_add(done).ok_or(Outcome::Fault { address: at });
            self.read(part(from)?, &mut buffer[..n])?;
            let to = part(to)?;
            self.pieces(to, n as u64, |at, len| {
                let piece = &buffer[(at - to) as usize..][..len];
                // SAFETY: `access` gives a place for `len` bytes.
                self.access(at, len, true, |p| unsafe { core::ptr::copy_nonoverlapping(piece.as_ptr(), p, len) })
            })?;
            done += n as u64;
        }
        Ok(())
    }

    fn read(&self, from: u64, buffer: &mut [u8]) -> Result<(), Outcome> {
        let bytes = buffer.len() as u64;
        self.pieces(from, bytes, |at, len| {
            let piece = &mut buffer[(at - from) as usize..][..len];
            // SAFETY: `access` gives a place of `len` bytes.
            self.access(at, len, false, |p| unsafe { core::ptr::copy_nonoverlapping(p, piece.as_mut_ptr(), len) })
        })
    }

    /// `f` on the word at `address`, which must be aligned.
    fn word<R>(&self, address: u64, write: bool, f: impl FnOnce(&AtomicU64) -> R) -> Result<R, Outcome> {
        if address % 8 != 0 {
            return Err(Outcome::Fault { address });
        }
        // SAFETY: an aligned word in a page that stays while `f` runs.
        self.access(address, 8, write, |p| f(unsafe { &*p.cast::<AtomicU64>() }))
    }

    /// `f` on the `bytes` at `address`, which lie in one page: through the
    /// address cache, which is held meanwhile.
    fn access<R>(&self, address: u64, bytes: usize, write: bool, f: impl FnOnce(*mut u8) -> R) -> Result<R, Outcome> {
        debug_assert!(address % PAGE_SIZE + bytes as u64 <= PAGE_SIZE);
        let fault = Outcome::Fault { address };
        if address >> ADDRESS_BITS != 0 {
            return Err(fault);
        }
        let space = &self.queue.space;
        let page = address & !(PAGE_SIZE - 1);
        let mut cache = self.shared.units.caches[self.unit.kind].lock();
        let known = cache.iter().find(|(s, p, _)| (*s, *p) == (space.id, page)).map(|(_, _, e)| *e);
        let entry = match known {
            Some(e) => e,
            None => {
                let e = space.entry(page, false).ok().flatten().map_or(0, |e| e.load(Ordering::Acquire));
                if e & PRESENT == 0 {
                    return Err(fault);
                }
                if cache.len() >= CACHE {
                    cache.pop_front();
                }
                cache.push_back((space.id, page, e));
                e
            }
        };
        if write && entry & WRITABLE == 0 {
            return Err(fault);
        }
        Ok(f((phys_to_virt(entry & FRAME) + address % PAGE_SIZE) as *mut u8))
    }
}
