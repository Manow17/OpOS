//! Who gets less of the processors while a game runs (Game Mode's part in
//! the scheduler; `gui::gamemode` says who is what).
//!
//! [`Favour::look`] is called ten times a second. It sorts the threads of
//! programs in the background by what they used since the last look:
//!
//! * a thread that hardly runs is *light* and keeps its priority: it
//!   answers a message, keeps a connection. It becomes heavy in the look
//!   that sees it use more of a processor than [`Role::light`] says, or that
//!   sees the light threads of its process use more together;
//! * a *heavy* one is lowered below every ordinary priority. It becomes
//!   light after [`QUIET_LOOKS`] looks that all found it calm: of the time
//!   in which it did not wait for a processor it ran as little as a light
//!   one. One that only got little because others ran is not calm, and a look
//!   in which it did nothing but wait does not count, for or against it.
//!
//! A program that plays sound may use more, and its light threads count as
//! multimedia threads: above every program, for a bounded share.
//!
//! Less is not nothing: of the threads held back, those that have been ready
//! for [`WAIT_US`] get a time slice above every program, as many as fit into
//! [`BOOSTED_PERCENT`] of the processors' time, the longest wait first. So
//! with n of them waiting on c processors, each runs within
//! `WAIT_US * (1 + n / (3 * c))` or so.
//!
//! A multimedia thread (`set_multimedia`: programs ask for it through avrt,
//! for their sound) is left alone: it has a share of its own, and no more.
//!
//! The game itself gets nothing it did not have: a program that only claims
//! to be one gains no power over the rest.

use super::priority::{boost_held_back, set_standing};
use super::{QUANTUM_US, Standing, State, Thread, threads};
use crate::arch::cpu;
use crate::{percpu, time};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::mem::replace;

/// How often [`Favour::look`] is to be called.
pub const LOOK_US: u64 = 100_000;
/// How long a thread held back may be ready without running.
const WAIT_US: u64 = 100_000;
/// The part of all processors' time those get who waited too long.
const BOOSTED_PERCENT: u64 = 10;
const QUIET_LOOKS: u8 = 3;
/// A thread that waited for a processor all but this part of the time (one
/// in so many) showed nothing of what it would do.
const SHOWN: u64 = 20;

/// What a thread is to the game.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    /// Untouched: the game's own, and the kernel's.
    Apart,
    /// What the game or the user waits for: above every program.
    Served,
    /// The user just started it: level with the busiest program.
    Opening,
    /// Held back, by what it uses.
    Background,
    /// As `Background`, but it plays sound.
    Sounding,
}

impl Role {
    /// The percent of one processor a light thread, and all those of a
    /// process, may use.
    fn light(self) -> (u64, u64) {
        if self == Role::Sounding { (25, 25) } else { (5, 10) }
    }
}

struct Known {
    /// Its run time at the last look, and its wait time.
    ran: u64,
    waited: u64,
    /// Looks that found it calm since the last that found it busy.
    quiet: u8,
    /// The number of the last look that saw it.
    seen: u64,
}

/// The threads that stand differently because a game runs. Dropped, they
/// are all back at their own.
pub struct Favour {
    known: BTreeMap<u64, Known>,
    looks: u64,
    /// When the last look was (TSC); 0: never.
    last: u64,
}

impl Favour {
    pub const fn new() -> Self {
        Self { known: BTreeMap::new(), looks: 0, last: 0 }
    }

    /// Sorts the threads again. `role` gives a thread's role and its process.
    pub fn look(&mut self, role: impl Fn(&Thread) -> (Role, u64)) {
        let now = cpu::rdtsc();
        let window = now - self.last;
        let first = self.last == 0;
        if !first && window < time::us_to_ticks(LOOK_US / 2) {
            return; // too short to tell anything
        }
        (self.last, self.looks) = (now, self.looks + 1);
        // Threads in the background: process, use, the thread, whether light.
        let mut judged: Vec<(u64, u64, Arc<Thread>, Role)> = Vec::new();
        for t in threads().into_iter().filter(|t| !t.is_idle() && t.state() != State::Dead) {
            let (role, process) = role(&t);
            // (Of all: whoever comes to the background is judged by what it
            // does then, not by all it ever did.)
            let (ran, waited) = (t.run_time(), t.wait_time());
            let new = if first { (ran, waited) } else { (0, 0) };
            let k = self.known.entry(t.id).or_insert(Known { ran: new.0, waited: new.1, quiet: 0, seen: 0 });
            let used = ran.saturating_sub(replace(&mut k.ran, ran));
            let waited = waited.saturating_sub(replace(&mut k.waited, waited));
            k.seen = self.looks;
            match role {
                Role::Background | Role::Sounding if t.multimedia().is_some() => set_standing(&t, Standing::Own),
                Role::Apart => set_standing(&t, Standing::Own),
                Role::Served => set_standing(&t, Standing::Lifted),
                Role::Opening => set_standing(&t, Standing::Opening),
                Role::Background | Role::Sounding => {
                    let most = role.light().0;
                    let free = window.saturating_sub(waited);
                    if free >= window / SHOWN {
                        let calm = used * 100 < free * most;
                        k.quiet = if calm { (k.quiet + 1).min(QUIET_LOOKS) } else { 0 };
                    }
                    let light = used * 100 < window * most && (first || t.standing() != Standing::Lowered || k.quiet == QUIET_LOOKS);
                    if light {
                        judged.push((process, used, t, role));
                    } else {
                        set_standing(&t, Standing::Lowered);
                    }
                }
            }
        }
        // Of each process's light threads, the lightest up to its share.
        judged.sort_unstable_by_key(|j| (j.0, j.1));
        let (mut process, mut sum) = (u64::MAX, 0);
        for (pid, used, t, role) in &judged {
            sum = if *pid == process { sum + used } else { *used };
            process = *pid;
            let light = sum * 100 <= window * role.light().1;
            set_standing(t, match role {
                _ if !light => Standing::Lowered,
                Role::Sounding => Standing::Sounds,
                _ => Standing::Light,
            });
        }
        let seen = self.looks;
        self.known.retain(|_, k| k.seen == seen);
        let time = LOOK_US * percpu::online().count() as u64;
        boost_held_back(WAIT_US, (time * BOOSTED_PERCENT / 100 / QUANTUM_US).max(1) as usize);
    }

    /// Everybody stands as before.
    pub fn end(&mut self) {
        if self.last != 0 {
            threads().iter().for_each(|t| set_standing(t, Standing::Own));
            // (Not a new one in its place: the old one's end would be this.)
            (self.looks, self.last) = (0, 0);
            self.known.clear();
        }
    }
}

impl Drop for Favour {
    fn drop(&mut self) {
        self.end();
    }
}
