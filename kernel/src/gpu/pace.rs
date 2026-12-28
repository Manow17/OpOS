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
//! each. Of those below, the higher goes first, then the process whose turn
//! was longest ago, then whoever waits longest: many queues help no program.
//!
//! Nobody starves: of those that have waited for [`LATE_US`] one, whatever its
//! standing, puts one job out over all others, one every [`LATE_US`].
//!
//! However many are held back, one look goes through them once and names those
//! that may go ([`Inner::next`]); only they are looked at.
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

pub const RECENT_US: u64 = 50_000;
pub const LATE_US: u64 = 30_000;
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
    /// When a job of its process that was held back went out last (TSC).
    served: AtomicU64,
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
            served: AtomicU64::new(0),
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

    /// The place of one that waits in the line: the least goes first.
    fn place(&self) -> (u64, u64) {
        (self.served.load(Ordering::Relaxed).max(self.waits()), self.waits())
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

/// Who may go.
struct Next<'a> {
    /// All of this standing or above.
    top: u32,
    /// One of those has a job out or ready.
    busy: bool,
    /// None of the others has a job out.
    alone: bool,
    /// The first of the others that wait, and of those that are late.
    turn: Option<&'a Arc<Pace>>,
    late: Option<&'a Arc<Pace>>,
    /// Since when the longest has waited (`u64::MAX`: none does).
    since: u64,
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
        if pace.waits() == 0 {
            pace.waits.store(now, Ordering::Relaxed);
        }
        let n = g.next(now);
        if pace.standing() >= n.top {
            return pace.goes(now);
        }
        let is = |p: Option<&Arc<Pace>>| p.is_some_and(|p| core::ptr::eq(Arc::as_ptr(p), pace));
        let turn = !n.busy && is(n.turn);
        if n.alone && (turn || now >= g.spare && is(n.late)) {
            g.all.iter().filter(|p| p.pid == pace.pid).for_each(|p| p.served.store(now, Ordering::Relaxed));
            pace.late.store(!turn, Ordering::Relaxed);
            return pace.goes(now);
        }
        // (While one is out, `back` has all looked at again. Else somebody
        // may have to go first.)
        if n.alone {
            let ticks = time::us_to_ticks;
            worker::look_late((n.since + ticks(LATE_US)).max(g.spare).max(now + ticks(AGAIN_US)));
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
    fn next(&self, now: u64) -> Next<'_> {
        let ours = || self.all.iter().filter(|p| !p.exempt);
        let recent = |p: &&Arc<Pace>| p.busy() || now.saturating_sub(p.active.load(Ordering::Relaxed)) < time::us_to_ticks(RECENT_US);
        let top = ours().filter(recent).map(|p| p.standing()).max().unwrap_or(0);
        let mut n = Next { top, busy: false, alone: true, turn: None, late: None, since: u64::MAX };
        for p in ours() {
            if p.standing() >= top {
                n.busy |= p.busy();
                continue;
            }
            n.alone &= p.out.load(Ordering::Relaxed) == 0;
            if p.waits() == 0 {
                continue;
            }
            n.since = n.since.min(p.waits());
            if n.turn.is_none_or(|t| p.standing() > t.standing() || p.standing() == t.standing() && p.place() < t.place()) {
                n.turn = Some(p);
            }
            if now.saturating_sub(p.waits()) >= time::us_to_ticks(LATE_US) && n.late.is_none_or(|l| p.place() < l.place()) {
                n.late = Some(p);
            }
        }
        n
    }

    /// The queues held back that may go now, or have the GPU thread look
    /// again in time: to be looked at (and let go of) without the lock.
    fn held(&self) -> Vec<Arc<Queue>> {
        let n = self.next(cpu::rdtsc());
        let free = self.all.iter().filter(|p| p.waits() != 0 && (p.exempt || p.standing() >= n.top));
        // (With one of the others out, its return is the next look.)
        let first = [n.late, n.turn].into_iter().flatten().filter(|_| n.alone);
        free.chain(first).filter_map(|p| p.queue.upgrade()).collect()
    }
}
