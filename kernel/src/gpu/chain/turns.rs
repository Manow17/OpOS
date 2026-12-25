//! Whose turn it is: the presents of one chain, from the call to the day
//! their picture may be drawn into again. No locks, no clock and no fence:
//! the caller says which frame it is, so the tests make the time.
//!
//! ```text
//!  accept ─► waiting (4 at most) ─► current ─► left ─► `released`
//!             until its point is     until the next   as far as the
//!             reached and its turn   has its turn     compositor is done
//!             has come
//! ```
//!
//! A picture the screen reads itself is not free before the screen says so,
//! whatever the compositor has released.

use alloc::vec::Vec;
use opos_winabi::gpu::MAX_RECTS;

/// Presents that may wait for their turn.
pub const WAITING: usize = 4;

pub type Rect = [i32; 4];

pub struct Present {
    /// Above the last one's.
    pub serial: u64,
    pub buffer: u32,
    /// Frames it stays at least.
    pub interval: u32,
    /// The screen may show it itself.
    pub flips: bool,
    /// What it changes of the one before; empty: everything.
    pub damage: Vec<Rect>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// Four are waiting.
    Full,
    /// The serial does not grow.
    Serial,
}

/// The picture the compositor is to show.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Picture {
    pub serial: u64,
    pub buffer: u32,
    /// Since what it released last; empty: everything.
    pub damage: Vec<Rect>,
}

struct Waiting {
    present: Present,
    /// The frame in which its point was reached.
    ready: Option<u64>,
}

struct Current {
    serial: u64,
    buffer: u32,
    flips: bool,
    /// The frame from which another may take its place.
    until: u64,
}

#[derive(Default)]
pub struct Turns {
    waiting: Vec<Waiting>,
    current: Option<Current>,
    /// Of the last present accepted.
    last: u64,
    /// Of the last one whose place another took.
    left: u64,
    /// The newest the compositor was told of, and what it was.
    told: u64,
    told_of: Option<(u32, bool)>,
    /// The compositor has none up to it.
    kept: u64,
    /// The newest it released: it has drawn what came before.
    released: u64,
    /// Those the screen reads itself, one for each time it was given them.
    scanned: Vec<u64>,
    /// The newest that changed everything.
    everything: u64,
    /// What those after `everything` and `released` changed.
    damage: Vec<(u64, Rect)>,
}

fn contains(a: &Rect, b: &Rect) -> bool {
    a[0] <= b[0] && a[1] <= b[1] && a[2] >= b[2] && a[3] >= b[3]
}

impl Turns {
    /// Whether it would take a present of that serial now.
    pub fn takes(&self, serial: u64) -> Result<(), Refused> {
        if serial <= self.last {
            Err(Refused::Serial)
        } else if self.waiting.len() >= WAITING {
            Err(Refused::Full)
        } else {
            Ok(())
        }
    }

    pub fn accept(&mut self, present: Present) -> Result<(), Refused> {
        self.takes(present.serial)?;
        self.last = present.serial;
        self.waiting.push(Waiting { present, ready: None });
        Ok(())
    }

    /// Whether a present was ever accepted.
    pub fn used(&self) -> bool {
        self.last != 0
    }

    /// The point of present `serial` was reached, in frame `now`.
    pub fn ready(&mut self, serial: u64, now: u64) {
        if let Some(w) = self.waiting.iter_mut().find(|w| w.present.serial == serial) {
            w.ready.get_or_insert(now);
        }
    }

    /// Gives the presents their turns, in frame `now`; whether there is
    /// another picture to show.
    pub fn advance(&mut self, now: u64) -> bool {
        let mut changed = false;
        while let Some(Waiting { ready: Some(ready), .. }) = self.waiting.first() {
            if self.current.as_ref().is_some_and(|c| now < c.until) {
                break;
            }
            // One drawn in the middle of a frame is seen from the next.
            let from = if *ready >= now { now.saturating_add(1) } else { now };
            let p = self.waiting.remove(0).present;
            self.changes(p.serial, &p.damage);
            // One of interval 0 does not stay: the newest wins.
            let until = if p.interval == 0 { now } else { from.saturating_add(u64::from(p.interval)) };
            if let Some(old) = self.current.replace(Current { serial: p.serial, buffer: p.buffer, flips: p.flips, until }) {
                self.left = old.serial;
            }
            changed = true;
        }
        changed
    }

    /// The frame in which the next one has its turn, if it only waits for
    /// that.
    pub fn next(&self) -> Option<u64> {
        self.waiting.first()?.ready?;
        self.current.as_ref().map(|c| c.until)
    }

    /// Adds what present `serial` changes to what the compositor must hear.
    fn changes(&mut self, serial: u64, damage: &[Rect]) {
        for r in damage {
            self.damage.retain(|(_, old)| !contains(r, old));
            self.damage.push((serial, *r));
        }
        if self.current.is_none() || damage.is_empty() || self.damage.len() > MAX_RECTS {
            self.everything = serial;
            self.damage.clear();
        }
    }

    /// The compositor asks what to show: it has that picture from now on,
    /// until it releases it.
    pub fn look(&mut self) -> Option<Picture> {
        let c = self.current.as_ref()?;
        if !self.held() {
            self.kept = c.serial - 1;
        }
        self.told = c.serial;
        self.told_of = Some((c.buffer, c.flips));
        // (It may have let go of this one before.)
        self.released = self.released.min(c.serial - 1);
        let damage = if self.everything > self.released { Vec::new() } else { self.damage.iter().map(|d| d.1).collect() };
        Some(Picture { serial: c.serial, buffer: c.buffer, damage })
    }

    /// The compositor is done with all up to `serial`; false if it was never
    /// told of that one.
    pub fn release(&mut self, serial: u64) -> bool {
        if serial > self.told {
            return false;
        }
        self.kept = self.kept.max(serial);
        self.released = self.released.max(serial);
        let released = self.released;
        self.damage.retain(|(s, _)| *s > released);
        true
    }

    /// The screen is to read the picture `serial` itself, the one the
    /// compositor was told of last and still has; whether it may.
    pub fn scan(&mut self, serial: u64, buffer: u32) -> bool {
        let may = self.held() && self.told == serial && self.told_of == Some((buffer, true));
        if may {
            self.scanned.push(serial);
        }
        may
    }

    /// The screen has let go of what [`scan`](Self::scan) gave it.
    pub fn scan_over(&mut self, serial: u64) {
        if let Some(i) = self.scanned.iter().position(|s| *s == serial) {
            self.scanned.swap_remove(i);
        }
    }

    /// Whether the screen reads one of its pictures.
    pub fn on_screen(&self) -> bool {
        !self.scanned.is_empty()
    }

    /// Whether the compositor has pictures.
    pub fn held(&self) -> bool {
        self.told > self.kept
    }

    /// The compositor is gone, with all it had; another starts afresh.
    pub fn forget(&mut self) {
        self.told = 0;
        self.kept = 0;
        self.released = 0;
        self.everything = self.last;
        self.damage.clear();
    }

    /// The serial up to which the pictures are the program's again.
    pub fn free(&self) -> u64 {
        let kept = if self.held() { self.left.min(self.kept) } else { self.left };
        self.scanned.iter().fold(kept, |free, s| free.min(s - 1))
    }

    /// Whether the compositor keeps pictures from the program.
    pub fn withheld(&self) -> bool {
        self.held() && self.kept < self.left
    }

    /// The chain is over: none waits or shows any more.
    pub fn end(&mut self) {
        self.waiting.clear();
        self.current = None;
        self.left = self.last;
    }
}
