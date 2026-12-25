//! Audio (Phase 7): the devices between programs, the mixer and the sound
//! cards. The interfaces are `opos_winabi::audio`; the design is in
//! ARCHITECTURE.md, "Audio and game input".
//!
//! ```text
//!  program    \Device\Audio\Stream    a stream and its ring     stream.rs
//!             \Device\Audio\Control   volumes and sessions      levels.rs
//!                                     what the registry keeps   kept.rs
//!  audiodg    \Device\Audio\Mixer     every stream, positions   mixer.rs
//!             \Device\Audio\Render    a card's cyclic buffer    render.rs
//!  card       `Card`: drivers/hda.rs, and the null card         null.rs
//! ```
//!
//! No sample passes through the kernel: programs, the mixer and the card
//! share memory, and the kernel hands it out, keeps the state around it
//! and wakes who waits.
//!
//! **Locks.** Streams, sessions, levels and the mixer's state lie under
//! one spinlock ([`state`]), held for short loops only. What is freed is
//! taken out under it and dropped after it. Wait queues look at their
//! condition with their own lock held, and that condition takes the state's
//! lock: so nobody wakes a queue while holding the state.
//!
//! **The serial** moves with every change of an output, a stream or a
//! level. It moves after the change (or in the same hold of the state's
//! lock), and answers read it before they read anything else: an answer
//! may know more than its serial says, never less.

mod kept;
mod levels;
mod mixer;
mod null;
mod render;
mod state;
mod stream;

use crate::arch::cpu;
use crate::fwcfg;
use crate::mm::section::DataSection;
use crate::mm::{PAGE_SIZE, phys_to_virt};
use crate::ntstatus::*;
use crate::proc::handle::Object;
use crate::proc::{self, Process};
use crate::sched::{WaitQueue, WaitResult};
use crate::sync::SpinLock;
use crate::syscall::section::{SectionHandle, SectionObject, map_access};
use crate::time;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
pub use opos_winabi::audio as abi;
use opos_winabi::plain::Plain;

pub use mixer::is_mixer;
pub use kept::{read as read_kept, save as save_kept};
pub use levels::set_output;
pub use mixer::{Program, set_program, started};
pub use state::louder;

/// A sound card: `drivers/hda.rs`, and the null card. One output at a
/// time. Times are `time::now_100ns`'s. `position` and `outputs` may come
/// at any moment; the other calls come one at a time, from threads that may
/// sleep.
pub trait Card: Send + Sync {
    /// The outputs, always in the same order; `audio` makes the ids.
    fn outputs(&self) -> Vec<abi::Output>;
    /// Whether the buffer's frames must lie below 4 GiB.
    fn low_memory(&self) -> bool;
    /// `frames`: the buffer's pages in order, zeroed, kept until `close`.
    /// `how` fits the output it names (here: its number on the card).
    fn open(&self, how: &abi::OpenOutput, frames: &[u64]) -> Result<(), NtStatus>;
    fn start(&self) -> Result<(), NtStatus>;
    fn stop(&self);
    /// Once it returns the card reads the buffer no more.
    fn close(&self);
    /// Frames played since `open` and when that was so; never goes back.
    /// [`period`] asks too, from the interrupt.
    fn position(&self) -> (u64, u64);
    /// Sets the amplifier (hundredths of a dB); what it could give.
    fn amplifier(&self, value: i32) -> i32;
}

/// A registered card, and what its interrupts tell. Never freed.
struct Slot {
    card: Arc<dyn Card>,
    clock: SpinLock<Played>,
    /// Who waits for a period (or for the serial to move).
    waiters: WaitQueue,
    /// One RENDER handle has an output of it open.
    busy: AtomicBool,
}

/// What a card has played since OPEN.
struct Played {
    periods: u64,
    /// When the last one ended.
    time: u64,
    /// Of the periods, how many came late.
    late: u64,
    /// `periods` when WAIT was last answered.
    known: u64,
    /// Up to this one, periods played since were silenced.
    silenced: u64,
    /// Between START and STOP. An interrupt that comes later (or for a card
    /// nobody plays on) tells of nothing.
    playing: bool,
    /// The cyclic buffer, while an output is open.
    buffer: Option<Buffer>,
}

/// The cyclic buffer as the kernel sees it.
struct Buffer {
    frames: Vec<u64>,
    /// Bytes of a period, its frames, and how many there are.
    period: usize,
    length: u64,
    periods: u64,
}

impl Played {
    const fn new(buffer: Option<Buffer>) -> Played {
        Played { periods: 0, time: 0, late: 0, known: 0, silenced: 0, playing: false, buffer }
    }

    /// The card's interrupt came at `time`, with the card at frame
    /// `position`. If whoever fills the buffer has not looked for two
    /// periods, it is stuck, and what was played since would be heard
    /// again: that becomes silence.
    fn period(&mut self, time: u64, position: u64) {
        let Some(b) = self.buffer.as_ref().filter(|_| self.playing) else { return };
        let (periods, late) = reached(self.periods, position, b.length);
        if periods == self.periods {
            return;
        }
        (self.periods, self.time) = (periods, time);
        self.late += late;
        if periods - self.known >= 2 {
            for n in self.silenced.max(periods.saturating_sub(b.periods))..periods {
                b.clear(n);
            }
            self.silenced = periods;
        }
    }
}

/// How many periods of `length` frames are over when an interrupt comes at
/// frame `position` after `count` of them, and how many of the new ones came
/// late. A host that stalls makes one interrupt of several; late is one that
/// comes more than half a period after it was due, and so are those it hides.
/// One that was counted already with an earlier interrupt adds none.
pub fn reached(count: u64, position: u64, length: u64) -> (u64, u64) {
    let due = (count + 1) * length;
    if position + length / 2 < due {
        return (count, 0);
    }
    let now = (position / length).max(count + 1);
    (now, if position > due + length / 2 { now - count } else { 0 })
}

impl Buffer {
    /// Silences period `n`, counted from OPEN.
    fn clear(&self, n: u64) {
        let page = PAGE_SIZE as usize;
        let (mut at, end) = ((n % self.periods) as usize * self.period, ((n % self.periods) as usize + 1) * self.period);
        while at < end {
            let len = (page - at % page).min(end - at);
            // SAFETY: a page of the buffer (`render` checked that the
            // periods fit it), in the direct map; it is there as long as
            // the card has it. The mixer writes it too, atomically enough
            // for samples.
            unsafe { core::ptr::write_bytes((phys_to_virt(self.frames[at / page]) + (at % page) as u64) as *mut u8, 0, len) };
            at += len;
        }
    }
}

static CARDS: SpinLock<Vec<&'static Slot>> = SpinLock::new(Vec::new());

static SERIAL: AtomicU32 = AtomicU32::new(1);
/// Waiting for the serial to move (CONTROL's WAIT_CHANGE).
static CHANGED: WaitQueue = WaitQueue::new();

/// Adds a sound card, at start-up; the first is card 0.
pub fn register(card: Arc<dyn Card>) {
    let slot: &'static Slot = Box::leak(Box::new(Slot { card, clock: SpinLock::new(Played::new(None)), waiters: WaitQueue::new(), busy: AtomicBool::new(false) }));
    CARDS.lock().push(slot);
    changed();
}

/// After the sound cards' drivers: the null card, which plays when nothing
/// else can, and the thread that starts the mixer.
pub fn init() {
    register(null::NullCard::new());
    mixer::init();
    kept::init();
    kprintln!("  Audio     {} output(s)", outputs().len());
}

fn slot_of(card: &dyn Card) -> Option<&'static Slot> {
    let at = |c: &dyn Card| core::ptr::from_ref(c).cast::<()>();
    CARDS.lock().iter().find(|s| core::ptr::eq(at(&*s.card), at(card))).copied()
}

/// A period was played, or several, at `time`: from the card's interrupt,
/// while the card holds none of its locks that `position` takes.
pub fn period(card: &dyn Card, time: u64) {
    if let Some(s) = slot_of(card) {
        let position = s.card.position().0;
        s.clock.lock().period(time, position);
        s.waiters.wake_all();
    }
}

/// An output of the card was plugged in or out: from any context.
#[allow(dead_code)] // the null card has no jack
pub fn plugged(_card: &dyn Card) {
    changed();
}

/// Moves the serial and wakes who waits for that. Not while holding the
/// state's lock.
fn changed() {
    bump();
    wake_changed();
}

/// Moves the serial; [`wake_changed`] must follow, without the state's
/// lock.
fn bump() -> u32 {
    SERIAL.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
}

fn wake_changed() {
    CHANGED.wake_all();
    let cards = CARDS.lock().clone();
    for s in cards {
        s.waiters.wake_all();
    }
}

fn serial() -> u32 {
    SERIAL.load(Ordering::Acquire)
}

/// Every output there is to choose, with its id. The null card beside a real
/// one is only for machines that run tests.
pub fn outputs() -> Vec<abi::Output> {
    offered(every_output(), fwcfg::has_flag("opos.fakes"))
}

/// Every output, the null card always: the mixer plays on it when a real one
/// fails.
fn every_output() -> Vec<abi::Output> {
    let cards = CARDS.lock().clone();
    let mut all = Vec::new();
    for (c, s) in cards.iter().enumerate() {
        for (i, mut o) in s.card.outputs().into_iter().enumerate() {
            o.id = (c as u32) << 8 | i as u32;
            o.reserved = 0;
            all.push(o);
        }
    }
    shortened(all)
}

/// `all` without the null card, unless it is the only one or `fakes`.
pub fn offered(mut all: Vec<abi::Output>, fakes: bool) -> Vec<abi::Output> {
    if !fakes && all.iter().any(|o| o.kind != abi::KIND_NULL) {
        all.retain(|o| o.kind != abi::KIND_NULL);
    }
    all
}

/// As many outputs as an answer has room for; the null card stays.
pub fn shortened(mut all: Vec<abi::Output>) -> Vec<abi::Output> {
    while all.len() > abi::MAX_OUTPUTS {
        let last = all.iter().rposition(|o| o.kind != abi::KIND_NULL).unwrap_or(0);
        all.remove(last);
    }
    all
}

/// Streams there are, and sessions.
pub fn counts() -> (usize, usize) {
    state::prune();
    let st = state::lock();
    (st.streams.len(), st.sessions.len())
}

/// The processes whose streams play.
pub fn sounding() -> Vec<u32> {
    state::lock().playable().filter(|(s, _)| s.running).map(|(_, m)| m.session.process).collect()
}

/// The output that plays when `chosen` was chosen: that one if it is there
/// and plugged in; else headphones that are, else the first that is, else
/// the first (a jack may be wrong). The null card only if it was chosen or
/// there is nothing else.
pub fn resolve(outputs: &[abi::Output], chosen: u32) -> u32 {
    let real = || outputs.iter().filter(|o| o.kind != abi::KIND_NULL);
    let plugged = || real().filter(|o| o.plugged != 0);
    outputs
        .iter()
        .find(|o| o.id == chosen && o.plugged != 0)
        .or_else(|| plugged().find(|o| o.kind == abi::KIND_HEADPHONES))
        .or_else(|| plugged().next())
        .or_else(|| real().next())
        .or_else(|| outputs.first())
        .map_or(0, |o| o.id)
}

/// An open handle to one of the audio devices.
pub enum Handle {
    Render(render::Render),
    Mixer(mixer::Mixer),
    Stream(stream::Stream),
    Control(levels::Control),
}

/// Opens the audio device `name` for `p`; None if it is not one.
pub fn open(p: &Arc<Process>, name: &str) -> Option<Result<Arc<Handle>, NtStatus>> {
    let is = |device: &str| name.eq_ignore_ascii_case(device);
    if [abi::RENDER, abi::MIXER, abi::STREAM, abi::CONTROL].into_iter().any(is) {
        kept::first_use();
    }
    let handle = if is(abi::RENDER) {
        render::Render::new(p).map(Handle::Render)
    } else if is(abi::MIXER) {
        mixer::Mixer::attach(p).map(Handle::Mixer)
    } else if is(abi::STREAM) {
        stream::Stream::new().map(Handle::Stream)
    } else if is(abi::CONTROL) {
        Ok(Handle::Control(levels::Control::new()))
    } else {
        return None;
    };
    Some(handle.map(Arc::new))
}

/// One NtDeviceIoControlFile: `data` in, `reply` out; the bytes of `reply`
/// that count.
pub fn ioctl(h: &Handle, p: &Arc<Process>, code: u32, data: &[u8], reply: &mut [u8]) -> Result<usize, NtStatus> {
    match h {
        Handle::Render(r) => r.ioctl(p, code, data, reply),
        Handle::Mixer(m) => m.ioctl(p, code, data, reply),
        Handle::Stream(s) => s.ioctl(p, code, data, reply),
        Handle::Control(c) => c.ioctl(p, code, data, reply),
    }
}

/// The answer to OUTPUTS: `outputs`' of RENDER or CONTROL.
fn answer_outputs(outputs: fn() -> Vec<abi::Output>, data: &[u8], reply: &mut [u8]) -> Result<usize, NtStatus> {
    nothing(data)?;
    fits::<abi::Outputs>(reply)?;
    let serial = serial();
    let all = outputs();
    let mut o = abi::Outputs::zeroed();
    (o.serial, o.count) = (serial, all.len() as u32);
    o.outputs[..all.len()].copy_from_slice(&all);
    put(reply, &o)
}

/// A handle of `p` to `section`, for views to read and write.
fn give(p: &Arc<Process>, section: Arc<DataSection>) -> Result<u64, NtStatus> {
    const GENERIC_READ_WRITE: u32 = 0xC000_0000;
    let object = Object::Section(Arc::new(SectionHandle { object: Arc::new(SectionObject::Data(section)), access: map_access(GENERIC_READ_WRITE) }));
    let r = p.handles.lock().insert(object);
    r.map_err(|(e, _)| e)
}

/// Closes a handle of `p` that it was not told of.
fn take_back(p: &Arc<Process>, handle: u64) {
    let object = p.handles.lock().remove(handle);
    drop(object);
}

/// CANCEL: once it was called, no wait on the handle lasts any more.
#[derive(Default)]
struct Cancel(AtomicBool);

impl Cancel {
    /// Ends the handle's waits, once the queue they are on is woken.
    fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// [`wait`], unless and until it is cancelled.
    fn wait(&self, queue: &WaitQueue, timeout: u32, mut done: impl FnMut() -> bool) -> Result<(), NtStatus> {
        let cancelled = || self.0.load(Ordering::Acquire);
        wait(queue, timeout, || cancelled() || done())?;
        if cancelled() { Err(CANCELLED) } else { Ok(()) }
    }
}

/// Waits until `done()`, for `timeout` ms at most (u32::MAX: for ever).
fn wait(queue: &WaitQueue, timeout: u32, done: impl FnMut() -> bool) -> Result<(), NtStatus> {
    let deadline = (timeout != u32::MAX).then(|| cpu::rdtsc().saturating_add(time::us_to_ticks(u64::from(timeout) * 1000)));
    match queue.wait_timeout(done, deadline, proc::current_killed) {
        WaitResult::Interrupted => Err(THREAD_IS_TERMINATING),
        WaitResult::Satisfied | WaitResult::TimedOut => Ok(()),
    }
}

// ------------------------------------------------------ what is passed ----

/// The one structure a call was given.
fn get<T: Plain>(data: &[u8]) -> Result<T, NtStatus> {
    T::from_bytes(data).ok_or(INFO_LENGTH_MISMATCH)
}

/// The call takes nothing (or gives nothing).
fn nothing(buffer: &[u8]) -> Result<(), NtStatus> {
    if buffer.is_empty() { Ok(()) } else { Err(INFO_LENGTH_MISMATCH) }
}

/// The reply is one T.
fn fits<T: Plain>(reply: &[u8]) -> Result<(), NtStatus> {
    if reply.len() == size_of::<T>() { Ok(()) } else { Err(INFO_LENGTH_MISMATCH) }
}

/// Writes `v` at the start of `reply`, which has room for it; its size.
fn put<T: Plain>(reply: &mut [u8], v: &T) -> Result<usize, NtStatus> {
    let bytes = v.as_bytes();
    reply.get_mut(..bytes.len()).ok_or(INFO_LENGTH_MISMATCH)?.copy_from_slice(bytes);
    Ok(bytes.len())
}

/// `head`, then as many whole records of `all` as fit behind it.
fn put_list<H: Plain, R: Plain>(reply: &mut [u8], head: &H, all: &[R]) -> Result<usize, NtStatus> {
    let mut n = put(reply, head)?;
    for r in all {
        match reply.get_mut(n..) {
            Some(rest) if rest.len() >= size_of::<R>() => n += put(rest, r)?,
            _ => break,
        }
    }
    Ok(n)
}
