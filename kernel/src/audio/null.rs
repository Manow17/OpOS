//! The null card: an output that keeps time and is heard by nobody, so
//! that programs play at the right pace on a machine without a sound card
//! (and the self-tests on any). Its interrupts are a thread's wake-ups.

use super::{Card, abi};
use crate::arch::cpu;
use crate::ntstatus::*;
use crate::sched::{self, WaitQueue};
use crate::sync::SpinLock;
use crate::time;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

/// Above the mixer's thread, as an interrupt is.
const PRIORITY: u8 = 28;

pub struct NullCard {
    clock: SpinLock<Clock>,
    /// Held while the thread tells of a period: none is told of once
    /// `stop` or `close` has returned. Taken before `clock`.
    telling: SpinLock<()>,
    /// The thread waits here for the clock to be started or stopped.
    ticks: WaitQueue,
}

#[derive(Default)]
struct Clock {
    /// Frames a second, and of a period; 0 while closed.
    rate: u64,
    period: u64,
    /// The TSC at the last start; None while stopped.
    started: Option<u64>,
    /// Frames played before that.
    before: u64,
    /// Periods the thread has told of.
    told: u64,
}

impl Clock {
    fn frames(&self, tsc: u64) -> u64 {
        let since = self.started.map_or(0, |s| tsc.saturating_sub(s));
        self.before + (u128::from(since) * u128::from(self.rate) / u128::from(time::tsc_hz().max(1))) as u64
    }

    /// The TSC at which the next period ends; None while stopped.
    fn next(&self) -> Option<u64> {
        let frames = ((self.told + 1) * self.period).saturating_sub(self.before);
        let ticks = (u128::from(frames) * u128::from(time::tsc_hz())).div_ceil(u128::from(self.rate.max(1)));
        self.started.map(|s| s.saturating_add(ticks as u64))
    }
}

impl NullCard {
    /// The card, and the thread that is its interrupt.
    pub fn new() -> Arc<NullCard> {
        let card = Arc::new(NullCard { clock: SpinLock::new(Clock::default()), telling: SpinLock::new(()), ticks: WaitQueue::new() });
        let own = card.clone();
        sched::spawn_with("audio-null", PRIORITY, None, move || own.run());
        card
    }

    fn run(&self) {
        loop {
            let next = self.clock.lock().next();
            // Until the period ends, or the clock is started, stopped or
            // opened anew.
            let _ = self.ticks.wait_timeout(|| self.clock.lock().next() != next, next, || false);
            let _telling = self.telling.lock();
            let over = {
                let mut c = self.clock.lock();
                let tsc = cpu::rdtsc();
                let over = c.next().is_some_and(|t| tsc >= t);
                if over {
                    // One call for all that are, as from a card whose
                    // interrupts were held up.
                    c.told = (c.told + 1).max(c.frames(tsc) / c.period.max(1));
                }
                over
            };
            if over {
                super::period(self, time::now_100ns());
            }
        }
    }
}

impl Card for NullCard {
    fn outputs(&self) -> Vec<abi::Output> {
        let mut name = [0u16; 64];
        for (to, c) in name.iter_mut().zip("No sound card".encode_utf16()) {
            *to = c;
        }
        vec![abi::Output {
            id: 0,
            kind: abi::KIND_NULL,
            plugged: 1,
            rates: (1 << abi::RATES.len()) - 1,
            bits: abi::BITS_16 | abi::BITS_24 | abi::BITS_32,
            quietest: 0,
            loudest: 0,
            reserved: 0,
            name,
        }]
    }

    fn low_memory(&self) -> bool {
        false
    }

    fn open(&self, how: &abi::OpenOutput, _frames: &[u64]) -> Result<(), NtStatus> {
        *self.clock.lock() = Clock { rate: u64::from(how.rate), period: u64::from(how.period), ..Clock::default() };
        Ok(())
    }

    fn start(&self) -> Result<(), NtStatus> {
        self.clock.lock().started.get_or_insert_with(cpu::rdtsc);
        self.ticks.wake_all();
        Ok(())
    }

    fn stop(&self) {
        {
            let _telling = self.telling.lock();
            let mut c = self.clock.lock();
            c.before = c.frames(cpu::rdtsc());
            c.started = None;
        }
        self.ticks.wake_all();
    }

    fn close(&self) {
        let _telling = self.telling.lock();
        *self.clock.lock() = Clock::default();
    }

    fn position(&self) -> (u64, u64) {
        let c = self.clock.lock();
        let tsc = cpu::rdtsc();
        (c.frames(tsc), time::ticks_to_ns(tsc) / 100)
    }

    fn amplifier(&self, _value: i32) -> i32 {
        0
    }
}
