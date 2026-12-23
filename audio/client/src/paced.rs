//! The stand-in for the kernel's audio devices until they exist: a sound
//! card that keeps time and is heard by nobody. Piece 22 deletes it.
//!
//! Each stream has a thread that, while it runs, takes every 10 ms the
//! frames the clock says are due (or puts silence into a loopback ring) and
//! sets the event. If it wakes late it takes them all in one go, so the
//! pace holds over any time. What it takes counts as heard two periods
//! later, which is how far ahead the mixer works.
//!
//! The volumes and sessions are only this process's, and only those of the
//! DLL the library is linked into; they are kept and given back, and change
//! nothing.

use crate::nt::{self, Handle, INFINITE, Locked, status};
use crate::ring::View;
use crate::{ControlSide, StreamSide, is_loopback};
use alloc::alloc::{Layout, alloc_zeroed, dealloc};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};
use opos_winabi::audio as abi;
use opos_winabi::audio::{AHEAD, DEFAULT, Level, Levels, LOOPBACK, MAX_CHANNELS, MAX_RING_BYTES, MAX_SESSIONS, Outputs, RATE, RING_DATA, Session, StreamFormat, StreamInfo};
use opos_winabi::plain::Plain;

/// 10 ms, in units of 100 ns.
const PERIOD: u64 = 100_000;
/// Every SPEAKER_* bit there is.
const SPEAKERS: u32 = 0x3_FFFF;
/// The longest a stream that is dropped waits for its thread, which wakes at
/// once and is only this late if the caller holds the loader's lock.
const PATIENCE: u32 = 2_000;

/// Bytes of a frame, if the format is one the kernel would take.
fn check(f: &StreamFormat) -> Result<usize, i32> {
    let sample = match f.sample {
        abi::SAMPLE_U8 => 1,
        abi::SAMPLE_I16 => 2,
        abi::SAMPLE_I24 => 3,
        abi::SAMPLE_I32 | abi::SAMPLE_F32 => 4,
        _ => return Err(status::INVALID_PARAMETER),
    };
    let frame = u64::from(f.channels) * sample;
    let fits = (1_000..=200_000).contains(&f.rate)
        && (1..=MAX_CHANNELS as u32).contains(&f.channels)
        && f.mask & !SPEAKERS == 0
        && f.ring != 0
        && u64::from(f.ring) * frame <= u64::from(MAX_RING_BYTES)
        && f.flags & !LOOPBACK == 0;
    // Loopback gives the mix as it is.
    let mix = (f.rate, f.channels, f.sample) == (RATE, 2, abi::SAMPLE_F32);
    if fits && (mix || !is_loopback(f)) { Ok(frame as usize) } else { Err(status::INVALID_PARAMETER) }
}

// ------------------------------------------------------------ streams ----

/// Zeroed memory for a ring.
struct Block(*mut u8, Layout);

impl Block {
    fn new(bytes: usize) -> Result<Block, i32> {
        let layout = Layout::from_size_align(bytes, 16).map_err(|_| status::NO_MEMORY)?;
        // SAFETY: at least RING_DATA bytes.
        let p = unsafe { alloc_zeroed(layout) };
        if p.is_null() { Err(status::NO_MEMORY) } else { Ok(Block(p, layout)) }
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: from `new`, with its layout.
        unsafe { dealloc(self.0, self.1) };
    }
}

// SAFETY: plain memory, reached through the `View`.
unsafe impl Send for Block {}
// SAFETY: as above.
unsafe impl Sync for Block {}

/// What the stream and its thread share.
struct Shared {
    view: View,
    _memory: Block,
    rate: u32,
    loopback: bool,
    /// Wakes the thread: started, or to end.
    wake: Handle,
    quit: AtomicBool,
    /// Held by the thread while it touches the ring.
    motion: Locked<Motion>,
}

/// How a stream runs.
struct Motion {
    running: bool,
    event: Option<Handle>,
    /// When it was started, and the periods done since.
    started: u64,
    periods: u64,
    /// As in `StreamInfo`.
    played: u64,
    time: u64,
    starved: u64,
}

pub struct Stream {
    shared: Arc<Shared>,
    thread: Handle,
    session: [u8; 16],
}

impl Stream {
    pub fn open(f: &StreamFormat) -> Result<Stream, i32> {
        let frame = check(f)?;
        let memory = Block::new(RING_DATA + f.ring as usize * frame)?;
        // SAFETY: as long as that, zeroed, and kept beside the view.
        let view = unsafe { View::new(memory.0, f.ring, frame, is_loopback(f)) };
        let motion = Motion { running: false, event: None, started: 0, periods: 0, played: 0, time: nt::now(), starved: 0 };
        let shared = Arc::new(Shared {
            view,
            _memory: memory,
            rate: f.rate,
            loopback: is_loopback(f),
            wake: Handle::new_event()?,
            quit: AtomicBool::new(false),
            motion: Locked::new(motion)?,
        });
        change(|v| v.session(f.session).map(|_| ()))?;
        let own = Arc::into_raw(shared.clone());
        // SAFETY: the thread gets a reference of its own.
        let thread = unsafe { Handle::thread(run, own as *mut c_void) }.inspect_err(|_| {
            // SAFETY: no thread took it.
            drop(unsafe { Arc::from_raw(own) });
        })?;
        Ok(Stream { shared, thread, session: f.session })
    }

    /// Runs or stops the stream. The motion's lock is free again before the
    /// session is told: `change` takes one of its own.
    fn set_running(&self, on: bool) -> Result<(), i32> {
        let changed = self.shared.motion.with(|m| {
            let changed = m.running != on;
            if changed && on {
                (m.started, m.periods) = (nt::now(), 0);
            }
            m.running = on;
            changed
        });
        if !changed {
            return Ok(());
        }
        self.shared.wake.set();
        change(|v| {
            let s = v.session(self.session)?;
            s.active = if on { s.active + 1 } else { s.active.saturating_sub(1) };
            Ok(())
        })
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.set_running(false);
        self.shared.quit.store(true, Ordering::Release);
        self.shared.wake.set();
        // At the process's end the thread is dead already, and its handle
        // signalled. A thread that is late keeps what it uses alive.
        self.thread.wait(PATIENCE);
    }
}

/// A stream's thread.
unsafe extern "system" fn run(shared: *mut c_void) -> u32 {
    // SAFETY: the reference `open` made for this thread.
    let s = unsafe { Arc::from_raw(shared as *const Shared) };
    while !s.quit.load(Ordering::Acquire) {
        let ms = s.motion.with(|m| s.tick(m, nt::now()));
        s.wake.wait(ms);
    }
    0
}

impl Shared {
    /// Does the periods that are over; ms until the next one is.
    fn tick(&self, m: &mut Motion, now: u64) -> u32 {
        if !m.running {
            return INFINITE;
        }
        let over = now.saturating_sub(m.started) / PERIOD;
        if over > m.periods {
            // Counted from the start, so that 110.25 frames a period add up.
            let due = |periods: u64| periods * u64::from(self.rate) / 100;
            let frames = (due(over) - due(m.periods)).min(u64::from(u32::MAX)) as u32;
            m.periods = over;
            let heard = m.started + (over + u64::from(AHEAD)) * PERIOD;
            if self.loopback {
                // What did not fit is lost, but was played.
                m.starved += u64::from(frames - self.view.give_silence(frames));
                (m.played, m.time) = (m.played + u64::from(frames), heard);
            } else {
                let taken = self.view.take(frames);
                m.starved += u64::from(frames - taken) * u64::from(RATE) / u64::from(self.rate);
                if taken > 0 {
                    (m.played, m.time) = (m.played + u64::from(taken), heard);
                }
            }
            if let Some(e) = &m.event {
                e.set();
            }
        }
        let next = m.started + (m.periods + 1) * PERIOD;
        next.saturating_sub(now).div_ceil(10_000).max(1) as u32
    }
}

impl StreamSide for Stream {
    fn view(&self) -> &View {
        &self.shared.view
    }

    fn set_event(&self, event: usize) -> Result<(), i32> {
        let new = if event == 0 { None } else { Some(Handle::to_event(event)?) };
        let old = self.shared.motion.with(|m| core::mem::replace(&mut m.event, new));
        drop(old);
        Ok(())
    }

    fn start(&self) -> Result<(), i32> {
        self.set_running(true)
    }

    fn stop(&self) -> Result<(), i32> {
        self.set_running(false)
    }

    fn reset(&self) -> Result<(), i32> {
        self.shared.motion.with(|m| {
            if m.running {
                return Err(status::INVALID_DEVICE_STATE);
            }
            (m.played, m.starved, m.time) = (0, 0, nt::now());
            Ok(())
        })
    }

    fn set_volume(&self, _channels: &[f32; MAX_CHANNELS]) -> Result<(), i32> {
        Ok(()) // nobody hears it
    }

    fn info(&self) -> Result<StreamInfo, i32> {
        let state = |m: &Motion| if m.running { abi::RUNNING } else { abi::STOPPED };
        Ok(self.shared.motion.with(|m| StreamInfo { played: m.played, time: m.time, starved: m.starved, state: state(m), reserved: 0 }))
    }
}

// ------------------------------------------------------------ volumes ----

/// The only output's id.
const OUTPUT: u32 = 0;
const NAME: &str = "No sound card";

/// Moves with every change; what `Control::wait` waits on.
static SERIAL: AtomicU32 = AtomicU32::new(1);
/// Made by the first who asks, kept while the DLL is loaded.
static VOLUMES: AtomicPtr<Locked<Volumes>> = AtomicPtr::new(core::ptr::null_mut());

struct Volumes {
    master: Level,
    chosen: u32,
    /// Kept after their streams have gone, as Windows keeps their levels.
    sessions: Vec<Session>,
}

impl Volumes {
    /// This process's session `id`, made if there is none.
    fn session(&mut self, id: [u8; 16]) -> Result<&mut Session, i32> {
        let k = match self.sessions.iter().position(|s| s.id == id) {
            Some(k) => k,
            None if self.sessions.len() == MAX_SESSIONS => return Err(status::INSUFFICIENT_RESOURCES),
            None => {
                let level = Level { volume: 1.0, muted: 0 };
                self.sessions.push(Session { id, process: nt::process_id(), active: 0, level, peak: [0.0; 2], name: [0; 64], program: nt::program() });
                self.sessions.len() - 1
            }
        };
        Ok(&mut self.sessions[k])
    }
}

fn volumes() -> Result<&'static Locked<Volumes>, i32> {
    let mut at = VOLUMES.load(Ordering::Acquire);
    if at.is_null() {
        let first = Volumes { master: Level { volume: 1.0, muted: 0 }, chosen: DEFAULT, sessions: Vec::new() };
        let new = Box::into_raw(Box::new(Locked::new(first)?));
        at = match VOLUMES.compare_exchange(core::ptr::null_mut(), new, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => new,
            Err(other) => {
                // SAFETY: ours alone; another thread was first.
                drop(unsafe { Box::from_raw(new) });
                other
            }
        };
    }
    // SAFETY: from `Box::into_raw`, never freed.
    Ok(unsafe { &*at })
}

/// Changes the volumes, and if that worked moves the serial.
fn change(f: impl FnOnce(&mut Volumes) -> Result<(), i32>) -> Result<(), i32> {
    volumes()?.with(f)?;
    moved();
    Ok(())
}

fn moved() {
    SERIAL.fetch_add(1, Ordering::AcqRel);
    nt::wake_all(&SERIAL);
}

#[derive(Default)]
pub struct Control {
    cancelled: AtomicBool,
}

impl ControlSide for Control {
    fn outputs(&self) -> Result<Outputs, i32> {
        let mut o = Outputs::zeroed();
        (o.serial, o.count) = (SERIAL.load(Ordering::Acquire), 1);
        let first = &mut o.outputs[0];
        (first.id, first.kind, first.plugged) = (OUTPUT, abi::KIND_NULL, 1);
        (first.rates, first.bits) = (1 << 2, abi::BITS_16); // 48 kHz
        for (to, from) in first.name.iter_mut().zip(NAME.encode_utf16()) {
            *to = from;
        }
        Ok(o)
    }

    fn levels(&self, sessions: &mut [Session]) -> Result<Levels, i32> {
        // The serial first: a change after it makes the next `wait` return.
        let serial = SERIAL.load(Ordering::Acquire);
        Ok(volumes()?.with(|v| {
            for (to, from) in sessions.iter_mut().zip(&v.sessions) {
                *to = *from;
            }
            Levels { serial, count: v.sessions.len() as u32, master: v.master, chosen: v.chosen, output: OUTPUT, peak: [0.0; 2] }
        }))
    }

    fn set_master(&self, level: Level) -> Result<(), i32> {
        change(|v| {
            v.master = level;
            Ok(())
        })
    }

    fn set_session(&self, id: [u8; 16], process: u32, level: Level) -> Result<(), i32> {
        if process != nt::process_id() {
            return Err(status::NOT_FOUND);
        }
        change(|v| {
            v.session(id)?.level = level;
            Ok(())
        })
    }

    fn name_session(&self, id: [u8; 16], name: &[u16; 64]) -> Result<(), i32> {
        change(|v| {
            v.session(id)?.name = *name;
            Ok(())
        })
    }

    fn set_output(&self, id: u32) -> Result<(), i32> {
        if id != OUTPUT && id != DEFAULT {
            return Err(status::INVALID_PARAMETER);
        }
        change(|v| {
            v.chosen = id;
            Ok(())
        })
    }

    fn wait(&self, serial: u32, timeout_ms: u32) -> Result<u32, i32> {
        let end = (timeout_ms != u32::MAX).then(|| nt::now() + u64::from(timeout_ms) * 10_000);
        loop {
            let is = SERIAL.load(Ordering::Acquire);
            if self.cancelled.load(Ordering::Acquire) {
                return Err(status::CANCELLED);
            }
            let left = end.map(|e| e.saturating_sub(nt::now()));
            if is != serial || left == Some(0) {
                return Ok(is);
            }
            nt::wait_on(&SERIAL, serial, left);
        }
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        // The serial moves, as a wait that has just read it would sleep on.
        moved();
    }
}
