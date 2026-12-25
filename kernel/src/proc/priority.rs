//! A process's part in its threads' priorities (see `sched::class`): its
//! class and base priority, and whether its threads are boosted.
//!
//! All of it changes under the process's threads lock, together with the
//! threads it concerns, and a new thread takes its share under the same
//! lock: none is missed.

use super::{Process, Thread};
use crate::gui::gamemode;
use crate::sched::{self, class};
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// `UserThread::foreground_level` of a thread not in background mode.
pub(super) const NO_LEVEL: i8 = i8::MIN;

pub(super) struct Priority {
    class: AtomicU8,
    /// The class's, unless ProcessBasePriority lowered it.
    base: AtomicU8,
    no_boost: AtomicBool,
}

impl Priority {
    pub(super) fn new(class: u8) -> Self {
        Self { class: AtomicU8::new(class), base: AtomicU8::new(class::base_priority(class, 0)), no_boost: AtomicBool::new(false) }
    }
}

impl Process {
    pub fn priority_class(&self) -> u8 {
        self.priority.class.load(Ordering::Relaxed)
    }

    /// The priority of its threads at level NORMAL.
    pub fn base_priority(&self) -> u8 {
        self.priority.base.load(Ordering::Relaxed)
    }

    /// The boost flag new threads get (true: no boost).
    pub fn no_boost(&self) -> bool {
        self.priority.no_boost.load(Ordering::Relaxed)
    }

    pub fn set_priority_class(&self, class: u8) {
        self.rebase(Some(class), class::base_priority(class, 0));
    }

    /// Another base priority within the same class.
    pub fn set_base_priority(&self, base: u8) {
        self.rebase(None, base);
    }

    fn rebase(&self, class: Option<u8>, base: u8) {
        let threads = self.threads.lock();
        if let Some(class) = class {
            self.priority.class.store(class, Ordering::Relaxed);
        }
        self.priority.base.store(base, Ordering::Relaxed);
        for t in threads.iter() {
            self.apply(t, i32::from(t.level.load(Ordering::Relaxed)));
        }
    }

    /// Puts `t` at `level`. Where the priority stops at 1 or 15, the level
    /// becomes the distance that is left, as on Windows (prioclass.c).
    fn apply(&self, t: &Thread, level: i32) {
        let priority = class::at_level(self.base_priority(), level);
        let level = if level.abs() == class::SATURATED { level } else { i32::from(priority) - i32::from(self.base_priority()) };
        t.level.store(level as i8, Ordering::Relaxed);
        sched::set_base_priority(t, priority);
    }

    /// SetThreadPriority. In a multimedia task it ends the task's priority
    /// (AvSetMmThreadPriority brings it back), as on Windows.
    pub fn set_level(&self, t: &Thread, level: i32) {
        let _threads = self.threads.lock();
        self.apply(t, level);
        sched::set_multimedia(t, None);
    }

    /// Out of a multimedia task: `t` is back where class and level put it.
    pub fn leave_multimedia(&self, t: &Thread) {
        self.set_level(t, i32::from(t.level.load(Ordering::Relaxed)));
    }

    /// SetProcessPriorityBoost: every thread's flag, and new threads'.
    pub fn set_no_boost(&self, off: bool) {
        let threads = self.threads.lock();
        self.priority.no_boost.store(off, Ordering::Relaxed);
        for t in threads.iter() {
            t.no_boost.store(off, Ordering::Relaxed);
        }
    }

    /// THREAD_MODE_BACKGROUND_BEGIN (`on`) and _END: priority 4, and the
    /// level from before. False if `t` is in that mode already, or is not.
    pub fn set_background(&self, t: &Thread, on: bool) -> bool {
        let Some(u) = t.user.as_ref() else { return false };
        let before = u.foreground_level.load(Ordering::Relaxed);
        if on == (before != NO_LEVEL) {
            return false;
        }
        if on {
            u.foreground_level.store(t.level.load(Ordering::Relaxed), Ordering::Relaxed);
            self.set_level(t, 4 - i32::from(self.base_priority()));
        } else {
            u.foreground_level.store(NO_LEVEL, Ordering::Relaxed);
            self.set_level(t, i32::from(before));
        }
        true
    }

    /// A thread about to join the process (the caller holds the threads
    /// lock): the process's base priority, level NORMAL, held back if the
    /// process is.
    pub(super) fn adopt(&self, t: &Thread) {
        self.apply(t, 0);
        t.no_boost.store(self.no_boost(), Ordering::Relaxed);
        gamemode::newcomer(self, t);
    }
}
