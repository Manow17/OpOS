//! Endless shaders. The kernel ends a job of a real GPU after two seconds; a
//! software GPU may need longer for an honest one. So what counts is whether
//! shaders end: if one runs and none has ended for two seconds, that one never
//! will. The loops of every shader look at [`Watch::stop`].

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use opos_shader::run::{Call, Program};

/// How often a queue is looked at while it has work, in units of 100 ns.
pub const LOOK: i64 = 2_500_000;
/// Looks at which nothing had ended. Not a time: a PC that sleeps or a virtual
/// machine that waits for its turn makes no shader endless.
const PATIENCE: u32 = 8;

/// What a queue's shaders and the thread that watches them share. Shaders only
/// read it but once a look, so that it costs their threads nothing.
#[repr(align(64))]
pub struct Watch {
    /// Not 0: every shader ends at its next turn of a loop, and nothing new
    /// begins. It stays so.
    pub stop: AtomicU32,
    /// Set by each look, unset by the next shader that ends.
    asked: AtomicBool,
    shading: Shading,
}

/// Changes with every draw: not beside what every shader reads.
#[repr(align(64))]
struct Shading(AtomicBool);

impl Watch {
    pub const fn new() -> Watch {
        Watch { stop: AtomicU32::new(0), asked: AtomicBool::new(false), shading: Shading(AtomicBool::new(false)) }
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire) != 0
    }

    pub fn stop(&self) {
        self.stop.store(1, Ordering::Release);
    }

    /// Does what runs shaders and nothing else that takes long.
    pub fn shade<T>(&self, work: impl FnOnce() -> T) -> T {
        self.shading.0.store(true, Ordering::Relaxed);
        let made = work();
        self.shading.0.store(false, Ordering::Relaxed);
        made
    }

    /// A shader has ended.
    pub fn beat(&self) {
        if self.asked.load(Ordering::Relaxed) {
            self.asked.store(false, Ordering::Relaxed);
        }
    }
}

/// How many looks in a row have seen a shader run and none end.
#[derive(Default)]
pub struct Looks(u32);

impl Looks {
    /// Whether a shader never ends.
    pub fn endless(&mut self, watch: &Watch) -> bool {
        let silent = watch.asked.swap(true, Ordering::Relaxed);
        self.0 = if silent && watch.shading.0.load(Ordering::Relaxed) { self.0 + 1 } else { 0 };
        self.0 == PATIENCE
    }
}

/// A shader that says when it ends.
pub struct Watched<'a> {
    pub program: &'a dyn Program,
    pub watch: &'a Watch,
}

impl Program for Watched<'_> {
    unsafe fn run(&self, call: &mut Call) {
        // SAFETY: the caller's promise.
        unsafe { self.program.run(call) };
        self.watch.beat();
    }
}
