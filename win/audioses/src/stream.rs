//! What a client has once it is initialized, shared with its services: the
//! stream, how it runs, its event, its volumes and its position. The stream
//! ends when the last of them lets go of it, and with it whatever has not
//! been played, as on Windows.
//!
//! Three locks, never one inside another but for `run` around the side's:
//!
//! * `run`: starting, stopping, emptying and the event;
//! * the side's (`render.rs`, `capture.rs`): who fills or reads the ring;
//!   the program holds none between GetBuffer and ReleaseBuffer;
//! * `volume`.

use crate::adjust::SLOWEST;
use crate::capture::{MIX_FRAME, Packets};
use crate::format::{Format, RATEADJUST};
use crate::hr;
use crate::os::{self, Event, Lock};
use crate::render::Filling;
use crate::{hresult, session, ticker, volume};
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use opos_audioclient::{Position, Stream};
use opos_com::{E_HANDLE, E_INVALIDARG, E_OUTOFMEMORY, E_UNEXPECTED, S_FALSE, S_OK};
use opos_winabi::audio::{LOST, MAX_CHANNELS, MAX_RING_BYTES, PERIOD, RATE, SAMPLE_F32, StreamFormat};

/// AUDCLNT_STREAMFLAGS_*.
pub const LOOPBACK: u32 = 0x0002_0000;
pub const EVENTCALLBACK: u32 = 0x0004_0000;

/// The smallest buffer in frames of the mix, as measured: 22 ms, whatever
/// is asked for.
const SMALLEST: u32 = 1056;
/// Room in the ring for what the resampler rounds up.
const SPARE: u32 = 16;

pub type Shared = Arc<Inner>;

enum Side {
    Render(Filling),
    Capture(Packets),
}

pub struct Inner {
    stream: Stream,
    side: Side,
    format: Format,
    session: [u8; 16],
    /// Frames of the buffer.
    size: u32,
    flags: u32,
    run: Lock<Run>,
    running: AtomicBool,
    /// The position when the stream was last stopped, in frames.
    stopped_at: AtomicU64,
    /// When it was first started; 0: never.
    started: AtomicU64,
    /// IAudioStreamVolume's.
    volume: Lock<[f32; MAX_CHANNELS]>,
}

struct Run {
    event: Option<Arc<Event>>,
}

/// `duration` (100 ns) in frames, rounded to the nearest, but never less
/// than Windows's smallest nor more than `most`.
fn frames(duration: u64, rate: u32, most: u32) -> u32 {
    let asked = (u128::from(duration) * u128::from(rate) + 5_000_000) / 10_000_000;
    let least = (u64::from(SMALLEST) * u64::from(rate)).div_ceil(u64::from(RATE));
    asked.max(u128::from(least)).min(u128::from(most)) as u32
}

impl Inner {
    /// Opens a stopped stream with a buffer of `duration` (100 ns).
    pub fn open(format: Format, flags: u32, duration: u64, session: [u8; 16]) -> Result<Shared, i32> {
        let mut to = StreamFormat { rate: format.rate, channels: format.channels, mask: format.speakers(), sample: format.kind(), ring: 0, flags: 0, session };
        let (size, side) = if flags & LOOPBACK != 0 {
            // Whole periods, so that a full ring breaks off between two.
            let most = MAX_RING_BYTES / MIX_FRAME as u32 / PERIOD * PERIOD;
            let size = frames(duration, format.rate, (u64::from(most) * u64::from(format.rate) / u64::from(RATE)) as u32);
            let mixed = (u64::from(size) * u64::from(RATE)).div_ceil(u64::from(format.rate)) as u32;
            let ring = mixed.next_multiple_of(PERIOD).min(most);
            to = StreamFormat { rate: RATE, channels: 2, mask: 0, sample: SAMPLE_F32, ring, flags: opos_winabi::audio::LOOPBACK, session };
            (size, Packets::new(format, ring).map(Side::Capture))
        } else if flags & RATEADJUST != 0 {
            to.sample = SAMPLE_F32;
            let size = frames(duration, format.rate, (MAX_RING_BYTES / (4 * format.channels) - SPARE) / SLOWEST);
            to.ring = size * SLOWEST + SPARE;
            (size, Filling::new(format, size, true).map(Side::Render))
        } else {
            let size = frames(duration, format.rate, MAX_RING_BYTES / format.block);
            to.ring = size;
            (size, Filling::new(format, size, false).map(Side::Render))
        };
        let side = side.ok_or(E_OUTOFMEMORY)?;
        Ok(Arc::new(Inner {
            stream: Stream::open(&to).map_err(hresult)?,
            side,
            format,
            session,
            size,
            flags,
            run: Lock::new(Run { event: None }),
            running: AtomicBool::new(false),
            stopped_at: AtomicU64::new(0),
            started: AtomicU64::new(0),
            volume: Lock::new([1.0; MAX_CHANNELS]),
        }))
    }

    pub fn stream(&self) -> &Stream {
        &self.stream
    }

    pub fn format(&self) -> &Format {
        &self.format
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    /// As in `StreamFormat`: zeros are the process's own.
    pub fn session(&self) -> [u8; 16] {
        self.session
    }

    pub fn is_loopback(&self) -> bool {
        self.flags & LOOPBACK != 0
    }

    pub fn is_adjustable(&self) -> bool {
        self.flags & RATEADJUST != 0 && !self.is_loopback()
    }

    /// Fails once the stream has lost its output or the mixer.
    fn alive(&self) -> Result<(), i32> {
        let info = self.stream.info().map_err(hresult)?;
        if info.state == LOST { Err(hr::DEVICE_INVALIDATED) } else { Ok(()) }
    }

    /// The side of a stream that plays, while it lives.
    pub fn filling(&self) -> Result<&Filling, i32> {
        let Side::Render(f) = &self.side else { return Err(hr::WRONG_ENDPOINT_TYPE) };
        self.alive()?;
        Ok(f)
    }

    /// The side of a loopback stream, which keeps what it has when lost.
    pub fn packets(&self) -> Result<&Packets, i32> {
        match &self.side {
            Side::Capture(p) => Ok(p),
            Side::Render(_) => Err(hr::WRONG_ENDPOINT_TYPE),
        }
    }

    pub fn padding(&self) -> Result<u32, i32> {
        self.alive()?;
        Ok(match &self.side {
            Side::Render(f) => f.padding(&self.stream),
            Side::Capture(p) => p.padding(&self.stream).min(self.size),
        })
    }

    // ----------------------------------------------- how it runs ----

    pub fn start(&self) -> i32 {
        let run = self.run.lock();
        if self.running.load(Ordering::Acquire) {
            return hr::NOT_STOPPED;
        }
        if self.flags & EVENTCALLBACK != 0 && run.event.is_none() {
            return hr::EVENTHANDLE_NOT_SET;
        }
        if let Err(e) = self.alive() {
            return e;
        }
        if let Side::Capture(p) = &self.side {
            p.starts(&self.stream);
        }
        // Set before: what the mixer takes while START returns is not heard
        // yet, and `position` on another thread must not say that it is. It
        // does not take `run`, as the first START waits for the mixer.
        self.running.store(true, Ordering::Release);
        if let Err(e) = self.stream.start() {
            self.running.store(false, Ordering::Release);
            return hresult(e);
        }
        if let Some(e) = &run.event {
            ticker::leave(e);
        }
        let _ = self.started.compare_exchange(0, os::now().max(1), Ordering::AcqRel, Ordering::Acquire);
        drop(run);
        session::changed();
        S_OK
    }

    pub fn stop(&self) -> i32 {
        let run = self.run.lock();
        if !self.running.load(Ordering::Acquire) {
            return S_FALSE;
        }
        if let Err(e) = self.stream.stop() {
            return hresult(e);
        }
        if let Side::Render(f) = &self.side {
            self.stopped_at.store(f.taken(&self.stream), Ordering::Release);
        }
        self.running.store(false, Ordering::Release);
        if let Some(e) = &run.event {
            ticker::join(e);
        }
        drop(run);
        session::changed();
        S_OK
    }

    pub fn reset(&self) -> i32 {
        let _run = self.run.lock();
        if self.running.load(Ordering::Acquire) {
            return hr::NOT_STOPPED;
        }
        let done = match &self.side {
            Side::Render(f) => f.reset(&self.stream),
            Side::Capture(p) => p.reset(&self.stream),
        };
        if let Err(e) = done {
            return e;
        }
        self.stopped_at.store(0, Ordering::Release);
        S_OK
    }

    /// The program's event, once and for all.
    pub fn set_event(&self, theirs: usize) -> i32 {
        const OBJECT_TYPE_MISMATCH: i32 = 0xC000_0024_u32 as i32;
        if self.flags & EVENTCALLBACK == 0 {
            return hr::EVENTHANDLE_NOT_EXPECTED;
        }
        let mut run = self.run.lock();
        if run.event.is_some() {
            return E_UNEXPECTED;
        }
        let Some(event) = Event::of(theirs) else { return E_HANDLE };
        match self.stream.set_event(event.raw()) {
            Ok(()) => run.event = Some(Arc::new(event)),
            Err(OBJECT_TYPE_MISMATCH) => return E_INVALIDARG,
            Err(e) => return hresult(e),
        }
        S_OK
    }

    // ----------------------------------------------- where it is ----

    /// How much has been heard, in frames, and when: now. While the stream
    /// is stopped it is what the mixer has taken, and it never goes back
    /// behind that when the stream runs again. 0 for loopback.
    pub fn position(&self) -> Result<Position, i32> {
        self.alive()?;
        let mut p = self.stream.position();
        p.frames = match &self.side {
            Side::Capture(_) => 0,
            Side::Render(f) if self.running.load(Ordering::Acquire) => f.program(p.frames).max(self.stopped_at.load(Ordering::Acquire)),
            Side::Render(f) => f.taken(&self.stream),
        };
        Ok(p)
    }

    /// The frames the mix has moved on since the first Start.
    pub fn device_position(&self) -> Position {
        let time = os::now();
        let since = match self.started.load(Ordering::Acquire) {
            0 => 0,
            started => time.saturating_sub(started),
        };
        Position { frames: (u128::from(since) * u128::from(RATE) / 10_000_000) as u64, time }
    }

    // --------------------------------------------- how loud it is ----

    /// The volumes of the mix's channels, 0 to 1.
    pub fn stream_volume(&self) -> &Lock<[f32; MAX_CHANNELS]> {
        &self.volume
    }

    /// Tells the mixer the stream's volumes times its session's channels'.
    /// Both are for the mix's two channels: a stream's only channel, which
    /// goes to both, and those after the front pair get the mean.
    pub fn apply_volumes(&self) -> i32 {
        if self.is_loopback() {
            return S_OK; // it is the mix, before any volume
        }
        // Held until the kernel knows, so that the last change is the one
        // that stays.
        let own = self.volume.lock();
        let session = volume::channel_volumes(self.session);
        let (left, right) = (own[0] * session[0], own[1] * session[1]);
        let mut all = [(left + right) / 2.0; MAX_CHANNELS];
        if self.format.channels > 1 {
            (all[0], all[1]) = (left, right);
        }
        match self.stream.set_volume(&all[..self.format.channels as usize]) {
            Ok(()) => S_OK,
            Err(e) => hresult(e),
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if *self.running.get_mut() {
            // It ends here either way.
            let _ = self.stream.stop();
            session::changed();
        }
    }
}
