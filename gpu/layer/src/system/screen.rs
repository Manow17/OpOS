//! The host's screen, which nobody sees: chains whose presents have their
//! turn as the kernel's have on a hidden window. A frame is a sixtieth of a
//! second; what has an interval stays that many, and what has none gives its
//! place to the next as soon as that one is drawn.

use super::host::{is_open, is_reached, raise};
use alloc::vec::Vec;
use opos_gputypes::Error;
use opos_gputypes::backend::Point;
use opos_winabi::gpu as abi;
use std::collections::VecDeque;
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Presents of a chain that may wait for their turn.
const WAITING: usize = 4;
const FRAME: Duration = Duration::from_nanos(1_000_000_000 / 60);

struct Waiting {
    present: abi::Present,
    /// The frame in which it was found drawn.
    ready: Option<u64>,
}

struct Chain {
    id: u32,
    window: u64,
    /// Its fence, which counts what left the screen.
    released: u64,
    waiting: VecDeque<Waiting>,
    /// The serial on the screen, and the frame from which another may follow.
    current: Option<(u64, u64)>,
}

#[derive(Default)]
struct Screen {
    last: u32,
    chains: Vec<Chain>,
    /// The clock's thread runs.
    runs: bool,
}

static SCREEN: Mutex<Screen> = Mutex::new(Screen { last: 0, chains: Vec::new(), runs: false });
static START: LazyLock<Instant> = LazyLock::new(Instant::now);
/// A present had its turn, or there is one again.
static CHANGED: Condvar = Condvar::new();

fn screen() -> MutexGuard<'static, Screen> {
    SCREEN.lock().unwrap_or_else(PoisonError::into_inner)
}

fn frame() -> u64 {
    (START.elapsed().as_nanos() / FRAME.as_nanos()) as u64
}

pub fn chain(new: &abi::NewChain) -> u32 {
    let mut screen = screen();
    screen.last += 1;
    let id = screen.last;
    screen.chains.push(Chain { id, window: new.window, released: new.released, waiting: VecDeque::new(), current: None });
    if !screen.runs {
        screen.runs = true;
        std::thread::spawn(clock);
    }
    id
}

/// Waits while four of the chain's presents do.
pub fn present(p: &abi::Present) -> Result<(), Error> {
    let mut screen = screen();
    loop {
        let chain = screen.chains.iter_mut().find(|c| c.id == p.chain).ok_or(Error::Invalid("the chain is over"))?;
        if chain.waiting.len() < WAITING {
            chain.waiting.push_back(Waiting { present: *p, ready: None });
            screen.advance();
            CHANGED.notify_all();
            return Ok(());
        }
        screen = CHANGED.wait(screen).unwrap_or_else(PoisonError::into_inner);
    }
}

/// A fence was raised: what waited for it may be drawn.
pub(super) fn look() {
    let mut screen = screen();
    if screen.chains.iter().any(|c| !c.waiting.is_empty()) {
        screen.advance();
        CHANGED.notify_all();
    }
}

/// Looks at every frame's start, while anything waits.
fn clock() {
    let mut screen = screen();
    loop {
        // Chains whose fence is closed are gone.
        screen.chains.retain(|c| is_open(c.released));
        if screen.chains.iter().all(|c| c.waiting.is_empty()) {
            screen = CHANGED.wait_timeout(screen, FRAME * 30).unwrap_or_else(PoisonError::into_inner).0;
            continue;
        }
        drop(screen);
        std::thread::sleep((FRAME * (frame() + 1) as u32).saturating_sub(START.elapsed()));
        screen = self::screen();
        screen.advance();
        CHANGED.notify_all();
    }
}

impl Screen {
    fn advance(&mut self) {
        let now = frame();
        let mut shown = Vec::new();
        for c in &mut self.chains {
            for w in c.waiting.iter_mut().filter(|w| is_reached(&Point { fence: w.present.ready.fence, value: w.present.ready.value })) {
                w.ready.get_or_insert(now);
            }
            while let Some((p, ready)) = c.waiting.front().and_then(|w| Some((w.present, w.ready?))).filter(|_| c.current.is_none_or(|(_, until)| now >= until)) {
                // One drawn in the middle of a frame is seen from the next.
                let from = if ready >= now { now + 1 } else { now };
                let until = if p.interval == 0 { now } else { from + u64::from(p.interval) };
                if let Some((old, _)) = c.current.replace((p.serial, until)) {
                    let _ = raise(Point { fence: c.released, value: old });
                }
                c.waiting.pop_front();
                shown.push((c.id, c.window));
            }
        }
        // A window shows one chain: the older ones are over.
        let over = |c: &Chain| shown.iter().any(|&(id, window)| c.window == window && c.id < id);
        for c in self.chains.iter().filter(|c| over(c)) {
            let last = c.waiting.back().map(|w| w.present.serial).or(c.current.map(|c| c.0));
            // (A fence that was closed meanwhile has nobody who waits.)
            let _ = last.map(|value| raise(Point { fence: c.released, value }));
        }
        self.chains.retain(|c| !over(c));
    }
}

#[cfg(test)]
mod tests {
    use crate::system::host::null_device;
    use opos_gputypes::Format;
    use std::time::{Duration, Instant};

    #[test]
    fn without_an_interval_nothing_waits_for_a_frame() {
        let device = null_device();
        let done = device.fence(0).unwrap();
        let mut chain = device.chain(0x78, 8, 8, Format::Bgra8Unorm, 2).unwrap();
        for serial in 1..=200 {
            let picture = chain.next().unwrap();
            chain.present(picture, (&done, 0), 0).unwrap();
            assert_eq!(chain.released().value(), serial - 1);
        }
        // Nor for more than its drawing.
        let picture = chain.next().unwrap();
        chain.present(picture, (&done, 1), 0).unwrap();
        assert_eq!(chain.released().value(), 199);
        done.signal(1).unwrap();
        assert_eq!(chain.released().value(), 200);
    }

    #[test]
    fn presents_have_their_turn_without_a_screen() {
        const SECOND: i64 = 10_000_000;
        let device = null_device();
        let done = device.fence(0).unwrap();
        let mut chain = device.chain(0x77, 8, 8, Format::Bgra8Unorm, 3).unwrap();
        let from = Instant::now();
        for _ in 0..12 {
            let picture = chain.next().unwrap();
            chain.present(picture, (&done, 0), 2).unwrap();
        }
        assert!(chain.released().wait(11, SECOND).unwrap());
        // Two frames each; a busy PC only makes it longer.
        assert!(from.elapsed() >= Duration::from_millis(300), "{:?}", from.elapsed());
        assert_eq!(chain.released().value(), 11);

        // One that is not drawn yet waits, and a newer chain ends this one.
        let picture = chain.next().unwrap();
        chain.present(picture, (&done, 1), 0).unwrap();
        assert!(!chain.released().wait(12, SECOND / 20).unwrap());
        let mut newer = device.chain(0x77, 8, 8, Format::Bgra8Unorm, 2).unwrap();
        let picture = newer.next().unwrap();
        newer.present(picture, (&done, 0), 0).unwrap();
        assert!(chain.released().wait(13, SECOND).unwrap());
    }
}
