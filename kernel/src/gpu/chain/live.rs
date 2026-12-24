//! The chains there are: their table, their windows' links to them, and the
//! thread that gives presents their turn on the frame clock.
//!
//! Whoever changes a chain calls [`Chain::settle`] afterwards, with no lock
//! held: it gives the presents their turn, tells the compositor, signals
//! `released`, wakes who waits for room, and takes a chain that is over out
//! of the table once the compositor is done with its pictures.

use super::turns::{Picture, Present, Refused, Turns};
use crate::arch::cpu;
use crate::gpu::abi::{Look, NewChain, Shown};
use crate::gpu::device::Device;
use crate::gpu::fence::{Fence, Waits};
use crate::gpu::share::Share;
use crate::gui::paint;
use crate::gui::wm::{WM, WS_VISIBLE};
use crate::gui::display;
use crate::mm::section::DataSection;
use crate::ntstatus::*;
use crate::sched::{self, WaitQueue, WaitResult};
use crate::sync::SpinLock;
use crate::{proc, time};
use alloc::boxed::Box;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// Most chains a process may have.
pub const MAX_CHAINS: usize = 64;
const PRIORITY: u8 = 16;
/// How often the compositor's life is looked at while it alone keeps a
/// program from its pictures.
const LIFE_US: u64 = 100_000;

pub struct Chain {
    pub id: u32,
    pub pid: u64,
    /// The device it was made on (compared, never followed).
    device: Weak<Device>,
    pub window: u64,
    /// As the program asked for it (its handles are not used again).
    pub how: NewChain,
    /// The pictures' sections.
    memory: Vec<Arc<DataSection>>,
    released: Arc<Fence>,
    /// Where a present waits for room: with all that waits on the device's
    /// handle, so that CANCEL ends it.
    sleepers: Arc<WaitQueue>,
    state: SpinLock<State>,
}

struct State {
    turns: Turns,
    /// The window or the device is gone, or a newer chain has the window.
    over: bool,
    /// The process that has the pictures it was told of.
    looker: u64,
}

static CHAINS: SpinLock<Vec<Arc<Chain>>> = SpinLock::new(Vec::new());
static LAST: AtomicU32 = AtomicU32::new(0);

/// The chain of that number.
pub fn find(id: u32) -> Option<Arc<Chain>> {
    CHAINS.lock().iter().find(|c| c.id == id).cloned()
}

/// How many there are (for the self-tests).
pub fn count() -> usize {
    CHAINS.lock().len()
}

/// The chain whose picture window `window` shows.
pub fn of_window(window: u64) -> Option<Arc<Chain>> {
    let id = WM.lock().get(window)?.chains.shown;
    find(id)
}

/// The chains of a device that ends are over.
pub fn device_ending(device: &Arc<Device>) {
    let all: Vec<_> = CHAINS.lock().iter().filter(|c| c.is_on(device)).cloned().collect();
    all.iter().for_each(|c| c.end());
}

// --------------------------------------------------------- the owner ----

/// Stands in for the display's owner in the self-tests; 0: nobody does.
pub static STAND_IN: AtomicU64 = AtomicU64::new(0);

/// Whether the process shows the desktop.
pub fn looks(pid: u64) -> bool {
    display::owner().unwrap_or_else(|| STAND_IN.load(Ordering::Acquire)) == pid
}

// ------------------------------------------------------- frames ----------

/// The frame under way.
fn frame() -> u64 {
    display::get().map_or_else(|| cpu::rdtsc() / period(), |d| d.current_frame())
}

/// When (TSC) frame `n` begins.
fn frame_start(n: u64) -> u64 {
    display::get().map_or_else(|| n.saturating_mul(period()), |d| d.frame_start(n))
}

/// Ticks per frame without a screen.
fn period() -> u64 {
    (time::tsc_hz() / display::REFRESH_HZ).max(1)
}

// ------------------------------------------------------- a chain --------

impl Chain {
    /// Makes a chain of what was checked, and links it to its window.
    pub(super) fn new(pid: u64, device: &Arc<Device>, waits: &Waits, how: NewChain, memory: Vec<Arc<DataSection>>, released: Arc<Fence>) -> Result<u32, NtStatus> {
        start_clock();
        let id = LAST.try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1)).map_err(|_| INSUFFICIENT_RESOURCES)? + 1;
        let state = SpinLock::new(State { turns: Turns::default(), over: false, looker: 0 });
        let chain = Arc::new(Chain { id, pid, device: Arc::downgrade(device), window: how.window, how, memory, released, sleepers: waits.sleepers.clone(), state });
        {
            let mut all = CHAINS.lock();
            if all.iter().filter(|c| c.pid == pid).count() >= MAX_CHAINS {
                return Err(INSUFFICIENT_RESOURCES);
            }
            all.push(chain.clone());
        }
        let unused = {
            let mut wm = WM.lock();
            wm.get_mut(chain.window).map(|w| w.chains.add(&chain))
        };
        match unused {
            Some(unused) => unused.iter().for_each(|c| c.end()),
            None => {
                chain.end();
                return Err(INVALID_PARAMETER);
            }
        }
        // (The device may have ended before the chain was in the table.)
        if !crate::gpu::device::all().iter().any(|d| Arc::ptr_eq(d, device)) {
            chain.end();
            return Err(DEVICE_REMOVED);
        }
        Ok(id)
    }

    pub fn is_on(&self, device: &Arc<Device>) -> bool {
        core::ptr::eq(self.device.as_ptr(), Arc::as_ptr(device))
    }

    /// Takes a present, once there is room for it. `share` is what the
    /// process pays for the wait for `ready`.
    pub(super) fn present(self: &Arc<Self>, waits: &Waits, present: Present, ready: Option<(Arc<Fence>, u64)>, share: Share) -> Result<(), NtStatus> {
        let serial = present.serial;
        self.enter(waits, present)?;
        match ready {
            Some((fence, value)) if fence.value() < value => {
                let chain = Arc::downgrade(self);
                let then = move || {
                    drop(share);
                    if let Some(c) = chain.upgrade() {
                        c.ready(serial);
                    }
                };
                fence.when(value, Box::new(then));
            }
            _ => self.ready(serial),
        }
        Ok(())
    }

    /// Puts the present in the line, which has four places.
    fn enter(&self, waits: &Waits, present: Present) -> Result<(), NtStatus> {
        let serial = present.serial;
        // None: it is full.
        let place = |s: &State| match s.turns.takes(serial) {
            _ if s.over => Some(Err(INVALID_PARAMETER)),
            Err(Refused::Serial) => Some(Err(INVALID_PARAMETER)),
            Err(Refused::Full) => None,
            Ok(()) => Some(Ok(())),
        };
        let cancelled = || waits.cancelled.load(Ordering::Acquire);
        loop {
            {
                let mut s = self.state.lock();
                if let Some(answer) = place(&s) {
                    answer?;
                    return s.turns.accept(present).map_err(|_| INVALID_PARAMETER);
                }
            }
            if cancelled() {
                return Err(CANCELLED);
            }
            let room = || cancelled() || place(&self.state.lock()).is_some();
            if self.sleepers.wait_timeout(room, None, proc::current_killed) == WaitResult::Interrupted {
                return Err(THREAD_IS_TERMINATING);
            }
        }
    }

    fn ready(self: &Arc<Self>, serial: u64) {
        self.state.lock().turns.ready(serial, frame());
        self.settle();
    }

    /// What the compositor `pid` is to show of it.
    pub fn look(self: &Arc<Self>, pid: u64) -> Option<Shown> {
        self.settle(); // the clock's thread may be late
        let picture = {
            let mut s = self.state.lock();
            if s.looker != pid {
                s.looker = pid;
                s.turns.forget();
            }
            s.turns.look()
        }?;
        self.settle();
        Some(self.shown(&picture))
    }

    fn shown(&self, p: &Picture) -> Shown {
        let how = &self.how;
        let mut s = Shown {
            chain: self.id,
            buffer: p.buffer,
            serial: p.serial,
            width: how.width,
            height: how.height,
            stride: how.stride,
            format: how.format,
            offset: how.offset[p.buffer as usize],
            count: p.damage.len() as u32,
            reserved: 0,
            damage: Default::default(),
        };
        s.damage[..p.damage.len()].copy_from_slice(&p.damage);
        s
    }

    /// The compositor `pid` is done with all up to `serial`.
    pub fn release(self: &Arc<Self>, pid: u64, serial: u64) -> Result<(), NtStatus> {
        {
            let mut s = self.state.lock();
            if s.looker != pid || !s.turns.release(serial) {
                return Err(INVALID_PARAMETER);
            }
        }
        self.settle();
        Ok(())
    }

    /// The section of one of its pictures.
    pub fn section(&self, how: &Look) -> Result<Arc<DataSection>, NtStatus> {
        self.memory.get(how.buffer as usize).cloned().ok_or(INVALID_PARAMETER)
    }

    /// No present is taken or waits any more. (With the window manager's
    /// lock held or not; `settle` follows.)
    fn close(&self) {
        let mut s = self.state.lock();
        s.over = true;
        s.turns.end();
    }

    /// The chain is over, and its window shows what GDI drew.
    pub fn end(self: &Arc<Self>) {
        self.close();
        {
            let mut wm = WM.lock();
            if let Some(w) = wm.get_mut(self.window) {
                if w.chains.remove(self) {
                    if let Some(s) = w.surface.as_mut() {
                        s.damage = alloc::vec![[0, 0, s.width, s.height]];
                    }
                    paint::changed();
                }
            }
        }
        self.settle();
    }

    /// Does what follows from a change.
    fn settle(self: &Arc<Self>) {
        if let Some(at) = self.turn() {
            look_at(at);
        }
    }

    /// Does what follows from a change, or from time passing; when (TSC) to
    /// look again.
    fn turn(self: &Arc<Self>) -> Option<u64> {
        let (changed, over, gone, free, next) = {
            let mut s = self.state.lock();
            let changed = s.turns.advance(frame());
            if s.looker != 0 && !looks(s.looker) {
                s.looker = 0;
                s.turns.forget();
            }
            let turn = s.turns.next().map(frame_start);
            let life = s.turns.withheld().then(|| cpu::rdtsc() + time::us_to_ticks(LIFE_US));
            let next = turn.into_iter().chain(life).min();
            (changed, s.over, s.over && !s.turns.held(), s.turns.free(), next)
        };
        if changed {
            self.show();
        }
        if changed || over {
            self.sleepers.wake_all();
        }
        // (The program may have signalled it further: its own affair.)
        let _ = self.released.signal(free);
        if gone {
            let mut all = CHAINS.lock();
            let gone = all.iter().position(|c| c.id == self.id).map(|i| all.swap_remove(i));
            drop(all);
            drop(gone);
        }
        next
    }

    /// Another of its pictures shows: the window is this chain's from now
    /// on, and the compositor hears of it if the window is seen.
    fn show(self: &Arc<Self>) {
        let old = {
            let mut wm = WM.lock();
            let Some(w) = wm.get_mut(self.window) else { return };
            let Some(old) = w.chains.show(self) else { return };
            if w.style & WS_VISIBLE != 0 {
                paint::changed();
            }
            old
        };
        old.iter().for_each(|c| c.end());
    }
}

// ----------------------------------------------- a window's chains ------

/// The chains of a window, oldest first. They end with it.
#[derive(Default)]
pub struct Links {
    all: Vec<Arc<Chain>>,
    /// The one that shows; 0: none.
    pub shown: u32,
}

impl Links {
    /// Adds a new one; those before it that were never presented to are
    /// taken out: nobody will.
    fn add(&mut self, chain: &Arc<Chain>) -> Vec<Arc<Chain>> {
        let unused = self.all.extract_if(.., |c| !c.state.lock().turns.used()).collect();
        self.all.push(chain.clone());
        unused
    }

    /// Whether the chain was the one that shows.
    fn remove(&mut self, chain: &Arc<Chain>) -> bool {
        self.all.retain(|c| !Arc::ptr_eq(c, chain));
        let shown = self.shown == chain.id;
        if shown {
            self.shown = 0;
        }
        shown
    }

    /// The chain shows from now on; the older ones, taken out. None if it is
    /// not among them any more.
    fn show(&mut self, chain: &Arc<Chain>) -> Option<Vec<Arc<Chain>>> {
        let at = self.all.iter().position(|c| Arc::ptr_eq(c, chain))?;
        self.shown = chain.id;
        Some(self.all.drain(..at).collect())
    }
}

impl Drop for Links {
    /// The window goes, under the window manager's lock: the clock's thread
    /// does the rest.
    fn drop(&mut self) {
        if !self.all.is_empty() {
            self.all.iter().for_each(|c| c.close());
            look_at(0);
        }
    }
}

// -------------------------------------------------------- the clock ------

static LOOK: AtomicBool = AtomicBool::new(false);
static SLEEPS: WaitQueue = WaitQueue::new();
/// Until when (TSC) its thread sleeps; it looks around while this is MAX.
static UNTIL: AtomicU64 = AtomicU64::new(u64::MAX);
static STARTED: AtomicBool = AtomicBool::new(false);

/// Has the clock's thread look at the chains at `at` (TSC), if not before.
fn look_at(at: u64) {
    if at < UNTIL.load(Ordering::SeqCst) {
        LOOK.store(true, Ordering::SeqCst);
        SLEEPS.wake_all();
    }
}

/// Starts the clock's thread, with the first chain.
fn start_clock() {
    if !STARTED.swap(true, Ordering::AcqRel) {
        sched::spawn_with("gpu-chains", PRIORITY, None, clock);
    }
}

fn clock() {
    loop {
        UNTIL.store(u64::MAX, Ordering::SeqCst);
        LOOK.store(false, Ordering::SeqCst);
        let all = CHAINS.lock().clone();
        let next = all.iter().filter_map(Chain::turn).min();
        drop(all);
        UNTIL.store(next.unwrap_or(u64::MAX), Ordering::SeqCst);
        SLEEPS.wait_timeout(|| LOOK.load(Ordering::SeqCst), next, || false);
    }
}
