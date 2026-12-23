//! The frame clock: frame `n` begins one period after frame `n - 1`, on the
//! TSC. On a screen that reports its vertical blank, each report sets the
//! clock right, so that frames begin with it; without, the clock runs by
//! itself. Who waits for a frame cannot tell.

use crate::sync::SpinLock;
use crate::time;

pub struct Clock {
    state: SpinLock<State>,
}

#[derive(Clone, Copy)]
struct State {
    /// This frame began at `start`.
    frame: u64,
    start: u64,
    /// TSC ticks per frame.
    period: u64,
}

impl State {
    fn at(&self, tsc: u64) -> u64 {
        if tsc >= self.start {
            self.frame.saturating_add((tsc - self.start) / self.period)
        } else {
            self.frame.saturating_sub((self.start - tsc).div_ceil(self.period))
        }
    }

    fn start(&self, n: u64) -> u64 {
        if n >= self.frame {
            self.start.saturating_add((n - self.frame).saturating_mul(self.period))
        } else {
            self.start.saturating_sub((self.frame - n).saturating_mul(self.period))
        }
    }
}

/// Ticks per frame at `refresh_mhz` frames per 1000 seconds.
fn period(refresh_mhz: u32) -> u64 {
    (time::tsc_hz() * 1000 / u64::from(refresh_mhz.max(1000))).max(1)
}

impl Clock {
    /// Frame 0 begins at `now`.
    pub fn new(now: u64, refresh_mhz: u32) -> Clock {
        Clock { state: SpinLock::new(State { frame: 0, start: now, period: period(refresh_mhz) }) }
    }

    /// Another screen: the frame under way at `now` keeps its number and
    /// its start.
    pub fn set_refresh(&self, now: u64, refresh_mhz: u32) {
        let mut s = self.state.lock();
        let frame = s.at(now);
        *s = State { frame, start: s.start(frame), period: period(refresh_mhz) };
    }

    /// The screen's vertical blank was at `time`: the frame that should
    /// have begun nearest to it began then.
    pub fn vblank(&self, time: u64) {
        let mut s = self.state.lock();
        // The same one again, or one from the past, says nothing new.
        if time > s.start.saturating_add(s.period / 2) {
            let frame = s.at(time.saturating_add(s.period / 2));
            (s.frame, s.start) = (frame, time);
        }
    }

    /// The frame under way at TSC value `tsc`.
    pub fn at(&self, tsc: u64) -> u64 {
        self.state.lock().at(tsc)
    }

    /// TSC value at which frame `n` begins.
    pub fn start(&self, n: u64) -> u64 {
        self.state.lock().start(n)
    }

    pub fn period(&self) -> u64 {
        self.state.lock().period
    }
}
