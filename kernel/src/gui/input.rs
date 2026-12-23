//! The raw input queue: every keyboard and pointer event the drivers see,
//! in the order they saw them, each with its TSC time stamp.
//!
//! * **Events.** Keys are set 1 scan codes with make and break and their
//!   E0/E1 prefixes; pointer events carry relative motion, button
//!   transitions, the buttons held and the wheel (as Windows's raw input
//!   reports them). The layout is `opos_winabi::gui::InputEvent`.
//! * **The ring.** Drivers push from their interrupt handlers into a ring
//!   of [`CAPACITY`] events under a spinlock; pushing never allocates and
//!   never waits. Each reader has its own cursor (a sequence number), so
//!   several readers see the same events; a reader that falls more than
//!   the ring behind loses the oldest ones, which shows as a gap in the
//!   sequence numbers.
//! * **Readers.** A reader starts at the events that arrive after it is
//!   made. The raw input thread (`super::router`) reads them all and
//!   routes them to the windows; the self-tests read with their own.

use crate::arch::cpu;
use crate::sched::{WaitQueue, WaitResult};
use crate::sync::SpinLock;
use core::sync::atomic::{AtomicU64, Ordering};
use opos_winabi::gui::{self as abi, InputEvent};

/// Events the queue holds; a reader further behind loses the oldest.
pub const CAPACITY: usize = 1024;

/// An event with every field zero.
pub const EMPTY: InputEvent =
    InputEvent { time: 0, sequence: 0, kind: 0, device: 0, flags: 0, code: 0, wheel: 0, buttons: 0, x: 0, y: 0, instance: 0, extra: 0 };

/// A ring of the last `N` events and the count of all events pushed.
pub struct Ring<const N: usize> {
    events: [InputEvent; N],
    /// Events pushed so far (the sequence number of the next one).
    next: u64,
}

impl<const N: usize> Ring<N> {
    pub const fn new() -> Self {
        Self { events: [EMPTY; N], next: 0 }
    }

    /// Adds `e`, numbering it; overwrites the oldest event when full.
    pub fn push(&mut self, mut e: InputEvent) {
        e.sequence = self.next as u32;
        self.events[(self.next % N as u64) as usize] = e;
        self.next += 1;
    }

    /// Sequence number the next event will get.
    pub fn head(&self) -> u64 {
        self.next
    }

    /// Copies the events from sequence number `*from` on into `out`
    /// (as many as fit) and moves `*from` past them. Returns how many it
    /// copied and how many were lost (overwritten before being read).
    pub fn read(&self, from: &mut u64, out: &mut [InputEvent]) -> (usize, u64) {
        let oldest = self.next.saturating_sub(N as u64);
        let lost = oldest.saturating_sub(*from);
        *from = (*from).max(oldest).min(self.next);
        let n = ((self.next - *from) as usize).min(out.len());
        for (i, slot) in out.iter_mut().enumerate().take(n) {
            *slot = self.events[((*from + i as u64) % N as u64) as usize];
        }
        *from += n as u64;
        (n, lost)
    }
}

impl<const N: usize> Default for Ring<N> {
    fn default() -> Self {
        Self::new()
    }
}

static RING: SpinLock<Ring<CAPACITY>> = SpinLock::new(Ring::new());
/// The ring's head, readable without its lock (for wait conditions).
static HEAD: AtomicU64 = AtomicU64::new(0);
/// Threads waiting for an event.
static WAITERS: WaitQueue = WaitQueue::new();
static KEYS: AtomicU64 = AtomicU64::new(0);
static POINTER: AtomicU64 = AtomicU64::new(0);

/// Adds an event (from an interrupt handler or a thread) and wakes the
/// readers waiting for one.
pub fn push(e: InputEvent) {
    {
        let mut r = RING.lock();
        r.push(e);
        HEAD.store(r.head(), Ordering::Release);
    }
    WAITERS.wake_all();
}

/// Adds events one after the other, with nothing in between (SendInput).
pub fn push_all(list: &[InputEvent]) {
    {
        let mut r = RING.lock();
        for e in list {
            r.push(*e);
        }
        HEAD.store(r.head(), Ordering::Release);
    }
    WAITERS.wake_all();
}

/// A key went down or up: scan code `code` (set 1, without the break
/// bit) with `KEY_*` flags.
pub fn key(code: u8, flags: u16, device: u8) {
    key_from(0, code, flags, device);
}

/// [`key`], from the USB keyboard with raw input handle `handle`.
pub fn key_from(handle: u32, code: u8, flags: u16, device: u8) {
    KEYS.fetch_add(1, Ordering::Relaxed);
    push(InputEvent { time: cpu::rdtsc(), kind: abi::INPUT_KEYBOARD, device, flags, code: u16::from(code), instance: handle, ..EMPTY });
}

/// A relative pointer device moved by (`dx`, `dy`) (positive to the right
/// and down), changed buttons (`MOUSE_*` transitions in `code`), now holds
/// `buttons`, and turned its wheel by `wheel` (WHEEL_DELTA per notch).
pub fn pointer(dx: i32, dy: i32, code: u16, wheel: i16, buttons: u32, device: u8) {
    pointer_from(0, device, abi::MOUSE_MOVE_RELATIVE, dx, dy, code, wheel, buttons);
}

/// [`pointer`] from the USB device with raw input handle `handle`. `flags`:
/// `MOUSE_HWHEEL` when `wheel` is the horizontal one's; with
/// `MOUSE_MOVE_ABSOLUTE` (the USB tablet) it is at (`x`, `y`), each scaled
/// to 0-65535 across the screen.
#[allow(clippy::too_many_arguments)]
pub fn pointer_from(handle: u32, device: u8, flags: u16, x: i32, y: i32, code: u16, wheel: i16, buttons: u32) {
    POINTER.fetch_add(1, Ordering::Relaxed);
    push(InputEvent { time: cpu::rdtsc(), kind: abi::INPUT_MOUSE, device, flags, code, wheel, buttons, x, y, instance: handle, ..EMPTY });
}

/// Sequence number the next event will get (= events pushed since boot).
pub fn head() -> u64 {
    HEAD.load(Ordering::Acquire)
}

/// Keyboard and pointer events pushed since boot.
pub fn counts() -> (u64, u64) {
    (KEYS.load(Ordering::Relaxed), POINTER.load(Ordering::Relaxed))
}

/// Waits until an event after sequence number `after - 1` exists (that
/// is, until the head passes `after`), `deadline` (TSC; None = never)
/// passes, or `interrupted()`.
pub fn wait_beyond(after: u64, deadline: Option<u64>, interrupted: impl Fn() -> bool) -> WaitResult {
    WAITERS.wait_timeout(|| head() > after, deadline, interrupted)
}

/// One reader's place in the queue.
pub struct Reader {
    /// Sequence number of the next event to read.
    pub next: u64,
    /// Events lost so far (overwritten before this reader read them).
    pub lost: u64,
}

impl Reader {
    /// A reader that sees the events that arrive from now on.
    pub fn new() -> Reader {
        Reader { next: RING.lock().head(), lost: 0 }
    }

    /// Takes the waiting events (as many as fit in `out`); never waits.
    pub fn read(&mut self, out: &mut [InputEvent]) -> usize {
        let (n, lost) = RING.lock().read(&mut self.next, out);
        self.lost += lost;
        n
    }

    /// Takes the waiting events, waiting for at least one until
    /// `deadline` (TSC; None = never) or `interrupted()`. Returns how many
    /// it took (0: none came).
    pub fn wait_read(&mut self, out: &mut [InputEvent], deadline: Option<u64>, interrupted: impl Fn() -> bool) -> usize {
        loop {
            let n = self.read(out);
            if n > 0 || out.is_empty() {
                return n;
            }
            if wait_beyond(self.next, deadline, &interrupted) != WaitResult::Satisfied {
                return self.read(out);
            }
        }
    }
}

impl Default for Reader {
    fn default() -> Self {
        Self::new()
    }
}
