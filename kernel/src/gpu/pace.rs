//! Whose jobs go to an engine first.
//!
//! An engine runs what it has in the order it got it, so a job that is out
//! cannot be passed: what decides is which are let out. Every queue has a
//! *standing*: whether its process belongs to the game in Game Mode, then
//! the process's class, then the device's level (PRIORITY). While all queues
//! of an adapter and kind stand alike, which is nearly always, nothing here
//! is asked more than one atomic.
//!
//! Otherwise the highest standing that did something in the last
//! [`RECENT_US`] goes as it likes, and all below it together have one job
//! out at a time, and only while nobody above them has a job out or ready:
//! so a job of the game waits for one of the others at most, not for two of
//! each. Of those below, the higher goes first, then whoever waits longest.
//!
//! Nobody starves: who has waited for [`LATE_US`], and longest of all, puts
//! one job out over all others, one every [`LATE_US`].
//!
//! The queues of the display's owner are not held back and hold nobody back:
//! the desktop goes on whatever plays.

use super::queue::Queue;
use super::{adapter, worker};
use crate::arch::cpu;
use crate::gui::gamemode;
use crate::ntstatus::*;
use crate::sync::SpinLock;
use crate::time;
use alloc::collections::BTreeMap;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

const RECENT_US: u64 = 50_000;
const LATE_US: u64 = 30_000;
/// How soon a late one that has to let another go first is looked at again.
const AGAIN_US: u64 = 1_000;

/// D3DKMT_SCHEDULINGPRIORITYCLASS_NORMAL and _HIGH.
const NORMAL: u32 = 2;
const HIGH: u32 = 4;
/// Highest and (negative) lowest level of a device, as DXGI has them.
const MOST: i32 = 7;

/// The classes of processes that have another than NORMAL.
static CLASSES: SpinLock<BTreeMap<u64, u32>> = SpinLock::new(BTreeMap::new());

/// Gives a process its class (D3DKMT's numbers). REALTIME takes a privilege
/// no program has here.
pub fn set_class(pid: u64, class: i32) -> Result<(), NtStatus> {
    let class = u32::try_from(class).ok().filter(|c| *c <= HIGH + 1).ok_or(INVALID_PARAMETER)?;
    if class > HIGH {
        return Err(PRIVILEGE_NOT_HELD);
    }
    CLASSES.lock().insert(pid, class);
    refresh();
    Ok(())
}

pub fn forget_process(pid: u64) {
    CLASSES.lock().remove(&pid);
}

/// Whether a device may have this level.
pub fn is_level(level: i32) -> bool {
    (-MOST..=MOST).contains(&level)
}

/// Comparable: the game, the class, the level.
fn standing(pid: u64, level: i32) -> u32 {
    let class = CLASSES.lock().get(&pid).copied().unwrap_or(NORMAL);
    u32::from(gamemode::plays(pid)) << 16 | class << 8 | (level + MOST) as u32
}

/// The classes, a level or the game have changed: every queue's standing
/// again, and a look at those that were held back.
pub fn refresh() {
    adapter::gates(|g| g.refresh());
}

/// A queue's place in its gate.
pub struct Pace {
    queue: Weak<Queue>,
    pid: u64,
    /// The desktop's.
    exempt: bool,
    /// The device's.
    level: AtomicU32,
    standing: AtomicU32,
    /// Jobs the engine has of it.
    out: AtomicU32,
    /// Since when (TSC) a job has been ready and held back; 0: none.
    waits: AtomicU64,
    /// When a job of it went out or came back last (TSC).
    active: AtomicU64,
    /// Its job is out because it was late.
    late: AtomicBool,
}

impl Pace {
    pub fn new(queue: Weak<Queue>, pid: u64, exempt: bool, level: i32) -> Arc<Pace> {
        Arc::new(Pace {
            queue,
            pid,
            exempt,
            level: AtomicU32::new(level as u32),
            standing: AtomicU32::new(standing(pid, level)),
            out: AtomicU32::new(0),
            waits: AtomicU64::new(0),
            active: AtomicU64::new(0),
            late: AtomicBool::new(false),
        })
    }

    pub fn set_level(&self, level: i32) {
        self.level.store(level as u32, Ordering::Relaxed);
    }

    fn standing(&self) -> u32 {
        self.standing.load(Ordering::Relaxed)
    }

    fn waits(&self) -> u64 {
        self.waits.load(Ordering::Relaxed)
    }

    /// It has a job out, or one ready.
    fn busy(&self) -> bool {
        self.out.load(Ordering::Relaxed) > 0 || self.waits() != 0
    }

    fn goes(&self, now: u64) -> bool {
        self.out.fetch_add(1, Ordering::Relaxed);
        self.active.store(now, Ordering::Relaxed);
        self.waits.store(0, Ordering::Relaxed);
        true
    }
}

/// The queues of one adapter and kind.
pub struct Gate {
    /// They do not all stand alike.
    mixed: AtomicBool,
    inner: SpinLock<Inner>,
}

struct Inner {
    all: Vec<Arc<Pace>>,
    /// From when (TSC) on a late job may go again.
    spare: u64,
}

impl Gate {
    pub const fn new() -> Gate {
        Gate { mixed: AtomicBool::new(false), inner: SpinLock::new(Inner { all: Vec::new(), spare: 0 }) }
    }

    pub fn add(&self, pace: &Arc<Pace>) {
        self.inner.lock().all.push(pace.clone());
        self.refresh();
    }

    /// The queue has ended, and none of its jobs is out.
    pub fn remove(&self, pace: &Arc<Pace>) {
        {
            let mut g = self.inner.lock();
            let at = g.all.iter().position(|p| Arc::ptr_eq(p, pace));
            at.map(|i| g.all.swap_remove(i)); // (not the last reference)
        }
        self.refresh();
    }

    fn refresh(&self) {
        let held = {
            let g = self.inner.lock();
            for p in &g.all {
                p.standing.store(standing(p.pid, p.level.load(Ordering::Relaxed) as i32), Ordering::Relaxed);
            }
            let mut ours = g.all.iter().filter(|p| !p.exempt).map(|p| p.standing());
            let first = ours.next();
            self.mixed.store(ours.any(|s| Some(s) != first), Ordering::SeqCst);
            g.held()
        };
        held.into_iter().for_each(worker::look);
    }

    /// Whether a job of `pace`, which is ready and has room, goes out now. If
    /// not, the GPU thread looks at its queue when that may have changed.
    pub fn goes(&self, pace: &Pace, now: u64) -> bool {
        if pace.exempt || !self.mixed.load(Ordering::SeqCst) {
            return pace.goes(now);
        }
        let g = self.inner.lock();
        let ticks = time::us_to_ticks;
        let others = || g.all.iter().filter(|p| !p.exempt && !core::ptr::eq(Arc::as_ptr(p), pace));
        let recent = |p: &&Arc<Pace>| p.busy() || now.saturating_sub(p.active.load(Ordering::Relaxed)) < ticks(RECENT_US);
        let mine = pace.standing();
        let top = others().filter(recent).map(|p| p.standing()).max().unwrap_or(0);
        if mine >= top {
            return pace.goes(now);
        }
        if pace.waits() == 0 {
            pace.waits.store(now, Ordering::Relaxed);
        }
        let since = pace.waits();
        let alone = pace.out.load(Ordering::Relaxed) == 0 && others().all(|p| p.standing() >= top || p.out.load(Ordering::Relaxed) == 0);
        let waits_longer = |p: &Pace| p.waits() != 0 && p.waits() < since;
        let turn = others().all(|p| if p.standing() == mine { !waits_longer(p) } else { p.standing() < mine || !p.busy() });
        let from = (since + ticks(LATE_US)).max(g.spare);
        let late = now >= from && others().all(|p| p.standing() >= top || !waits_longer(p));
        if alone && (turn || late) {
            pace.late.store(!turn, Ordering::Relaxed);
            return pace.goes(now);
        }
        // (While one is out, `back` has all looked at again. Else somebody
        // who waits longer may have to go first.)
        if alone {
            worker::look_late(from.max(now + ticks(AGAIN_US)));
        }
        false
    }

    /// A job of `pace` came back.
    pub fn back(&self, pace: &Pace) {
        let now = cpu::rdtsc();
        pace.active.store(now, Ordering::Relaxed);
        pace.out.fetch_sub(1, Ordering::Relaxed);
        if !self.mixed.load(Ordering::SeqCst) {
            return;
        }
        let held = {
            let mut g = self.inner.lock();
            if pace.late.swap(false, Ordering::Relaxed) {
                g.spare = now + time::us_to_ticks(LATE_US);
            }
            g.held()
        };
        held.into_iter().for_each(worker::look);
    }

    /// Has the GPU thread look at the queues that are held back.
    pub fn look(&self) {
        let held = self.inner.lock().held();
        held.into_iter().for_each(worker::look);
    }
}

impl Inner {
    /// The queues that are held back, to be looked at (and let go of)
    /// without the lock.
    fn held(&self) -> Vec<Arc<Queue>> {
        self.all.iter().filter(|p| p.waits() != 0).filter_map(|p| p.queue.upgrade()).collect()
    }
}
