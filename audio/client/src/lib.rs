//! `opos-audioclient`: how a program's audio reaches the mixer. Every audio
//! DLL (WASAPI, winmm, DirectSound, XAudio2) and OpOS's own programs open
//! their [`Stream`]s and turn the volume ([`Control`]) through it.
//! ARCHITECTURE.md, "Audio devices" and "The audio client", has the rules.
//!
//! * `ring.rs`: the ring a stream's samples go through, and who may touch
//!   which part of it.
//! * `device.rs`: the kernel's `\Device\Audio\Stream` and `Control`.
//! * `paced.rs`: a stand-in where the kernel has no such devices: samples
//!   are taken at the pace of the clock and heard by nobody. Piece 22
//!   deletes it.
//! * `nt.rs`: the calls to ntdll, the only DLL it imports from.
//!
//! Errors are NTSTATUS values. The library brings no allocator and no panic
//! handler: the DLL it is linked into has them.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

mod device;
pub mod nt;
mod paced;
mod ring;
#[cfg(test)]
mod tests;

use alloc::boxed::Box;
use core::arch::x86_64::{_mm_cvtss_f32, _mm_set_ss, _mm_sqrt_ss};
use core::sync::atomic::{AtomicU64, Ordering};
use nt::status;
use opos_winabi::audio::{Level, Levels, LOOPBACK, MAX_CHANNELS, Outputs, Session, StreamFormat, StreamInfo};
use ring::View;

/// A program's stream to the mixer, or from it (loopback).
///
/// Threads may share it: one at a time fills it (`space`, `commit`) or reads
/// it (`ready`, `consume`), while any others ask, start and stop. `reset` is
/// the exception: nobody may be filling or reading the ring meanwhile.
pub struct Stream {
    side: Box<dyn StreamSide>,
    /// Frames a second.
    rate: u32,
    /// The furthest position given so far, in [`FRAMES`]; above that, how
    /// often the stream was reset (which may go round).
    furthest: AtomicU64,
}

/// The bits of `Stream::furthest` for frames: enough for 44 years at 200 kHz.
const FRAMES: u64 = (1 << 48) - 1;

/// How far a stream has been heard, and when that was so: now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    /// Frames of the stream.
    pub frames: u64,
    /// When that was so: QueryPerformanceCounter's time in units of 100 ns.
    pub time: u64,
}

/// What is behind a [`Stream`]: the kernel's device or the stand-in.
trait StreamSide: Send + Sync {
    fn view(&self) -> &View;
    fn set_event(&self, event: usize) -> Result<(), i32>;
    fn start(&self) -> Result<(), i32>;
    fn stop(&self) -> Result<(), i32>;
    /// All but the ring's counters.
    fn reset(&self) -> Result<(), i32>;
    fn set_volume(&self, channels: &[f32; MAX_CHANNELS]) -> Result<(), i32>;
    fn info(&self) -> Result<StreamInfo, i32>;
}

impl Stream {
    /// Opens a stream, stopped, with an empty ring of `format.ring` frames.
    pub fn open(format: &StreamFormat) -> Result<Stream, i32> {
        let side: Box<dyn StreamSide> = match device::Stream::open(format) {
            Err(e) if status::no_device(e) => Box::new(paced::Stream::open(format)?),
            r => Box::new(r?),
        };
        Ok(Stream { side, rate: format.rate, furthest: AtomicU64::new(0) })
    }

    /// An event to set after every period in which the stream runs, whether
    /// or not it had samples; 0 for none.
    pub fn set_event(&self, event: usize) -> Result<(), i32> {
        self.side.set_event(event)
    }

    /// Lets the mixer take what is in the ring. Of a stream that runs:
    /// nothing changes.
    pub fn start(&self) -> Result<(), i32> {
        self.side.start()
    }

    /// Once this returns, the mixer leaves the ring alone; what is in it
    /// stays, for the next `start`.
    pub fn stop(&self) -> Result<(), i32> {
        self.side.stop()
    }

    /// Empties a stopped stream and sets its position to 0; one that runs
    /// gives STATUS_INVALID_DEVICE_STATE.
    pub fn reset(&self) -> Result<(), i32> {
        self.side.reset()?;
        self.side.view().clear();
        let resets = self.furthest.load(Ordering::Relaxed) & !FRAMES;
        self.furthest.store(resets.wrapping_add(FRAMES + 1), Ordering::Release);
        Ok(())
    }

    /// A factor for each channel, 0 to 1 (what is not a number counts as 0,
    /// the rest is clamped); channels not named get 1.
    pub fn set_volume(&self, channels: &[f32]) -> Result<(), i32> {
        let mut all = [1.0; MAX_CHANNELS];
        let named = all.get_mut(..channels.len()).ok_or(status::INVALID_PARAMETER)?;
        for (to, from) in named.iter_mut().zip(channels) {
            *to = unit(*from);
        }
        self.side.set_volume(&all)
    }

    /// Frames written and not yet read by the mixer (loopback: ready).
    pub fn padding(&self) -> u32 {
        self.side.view().padding()
    }

    /// Room for up to `frames` frames, in two parts where the ring wraps.
    /// Nothing is played until `commit`. A loopback stream has none.
    ///
    /// The mixer does not touch the room before `commit`, so until then (and
    /// while the stream lives) the one thread that fills may write there.
    pub fn space(&self, frames: u32) -> (*mut [u8], *mut [u8]) {
        self.side.view().free(frames)
    }

    /// Hands the first `frames` frames of the space to the mixer (no more
    /// than there was room for).
    pub fn commit(&self, frames: u32) {
        self.side.view().commit(frames);
    }

    /// Loopback: what can be read, in two parts where the ring wraps; good
    /// until `consume`, as `space` is until `commit`.
    pub fn ready(&self) -> (*const [u8], *const [u8]) {
        let (a, b) = self.side.view().filled();
        (a, b)
    }

    /// Loopback: the first `frames` frames of `ready` have been read.
    pub fn consume(&self, frames: u32) {
        self.side.view().consume(frames);
    }

    /// How much of the stream has been heard by now. It moves smoothly
    /// between the mixer's passes and never goes back but for `reset`.
    pub fn position(&self) -> Position {
        // Looked at before `info`: another thread may reset the stream from
        // here on, and what was heard before that must not come back.
        let resets = self.furthest.load(Ordering::Acquire) & !FRAMES;
        let info = self.info();
        let time = nt::now();
        let frames = info.map_or(0, |i| heard(&i, self.rate, time)).min(FRAMES);
        let furthest = self.furthest.try_update(Ordering::AcqRel, Ordering::Acquire, |f| (f & !FRAMES == resets).then(|| f.max(resets | frames)));
        let frames = match furthest {
            Ok(before) => (before & FRAMES).max(frames),
            Err(since) => since & FRAMES,
        };
        Position { frames, time }
    }

    pub fn info(&self) -> Result<StreamInfo, i32> {
        self.side.info()
    }
}

/// The volumes, the sessions and the outputs.
pub struct Control {
    side: Box<dyn ControlSide>,
}

/// What is behind a [`Control`].
trait ControlSide: Send + Sync {
    fn outputs(&self) -> Result<Outputs, i32>;
    fn levels(&self, sessions: &mut [Session]) -> Result<Levels, i32>;
    fn set_master(&self, level: Level) -> Result<(), i32>;
    fn set_session(&self, id: [u8; 16], process: u32, level: Level) -> Result<(), i32>;
    fn name_session(&self, id: [u8; 16], name: &[u16; 64]) -> Result<(), i32>;
    fn set_output(&self, id: u32) -> Result<(), i32>;
    fn wait(&self, serial: u32, timeout_ms: u32) -> Result<u32, i32>;
    fn cancel(&self);
}

impl Control {
    pub fn open() -> Result<Control, i32> {
        let side: Box<dyn ControlSide> = match device::Control::open() {
            Err(e) if status::no_device(e) => Box::new(paced::Control::default()),
            r => Box::new(r?),
        };
        Ok(Control { side })
    }

    pub fn outputs(&self) -> Result<Outputs, i32> {
        self.side.outputs()
    }

    /// The levels, and as many sessions as `sessions` has room for; `count`
    /// says how many there are, which may be more.
    pub fn levels(&self, sessions: &mut [Session]) -> Result<Levels, i32> {
        self.side.levels(sessions)
    }

    pub fn set_master(&self, level: Level) -> Result<(), i32> {
        self.side.set_master(clean(level))
    }

    pub fn set_session(&self, id: [u8; 16], process: u32, level: Level) -> Result<(), i32> {
        self.side.set_session(id, process, clean(level))
    }

    /// Names a session of this process: up to 63 units, or up to a zero.
    pub fn name_session(&self, id: [u8; 16], name: &[u16]) -> Result<(), i32> {
        let mut all = [0; 64];
        for (to, from) in all[..63].iter_mut().zip(name.iter().take_while(|c| **c != 0)) {
            *to = *from;
        }
        self.side.name_session(id, &all)
    }

    /// The output to play on: one of `outputs`' ids, or DEFAULT.
    pub fn set_output(&self, id: u32) -> Result<(), i32> {
        self.side.set_output(id)
    }

    /// Waits until the serial is not `serial`, at most `timeout_ms`
    /// (`u32::MAX`: no limit); the serial now, the same one if the time was
    /// up.
    pub fn wait(&self, serial: u32, timeout_ms: u32) -> Result<u32, i32> {
        self.side.wait(serial, timeout_ms)
    }

    /// Ends every `wait`, now and later, with STATUS_CANCELLED: to be called
    /// before joining a thread that waits.
    pub fn cancel(&self) {
        self.side.cancel();
    }
}

/// The master volume's factor for a slider's place, both 0 to 1. The ear
/// hears ratios, so the factor falls faster than the slider.
pub fn factor(slider: f32) -> f32 {
    let s = unit(slider);
    s * s
}

/// The slider's place for a factor: `factor` undone.
pub fn slider(factor: f32) -> f32 {
    // SAFETY: SSE is part of x86-64. (`core` has no square root of its own.)
    unsafe { _mm_cvtss_f32(_mm_sqrt_ss(_mm_set_ss(unit(factor)))) }
}

/// The frames heard at `now`: those mixed, less what is still to come.
fn heard(i: &StreamInfo, rate: u32, now: u64) -> u64 {
    let ahead = u128::from(i.time.saturating_sub(now)) * u128::from(rate);
    i.played.saturating_sub(u64::try_from(ahead.div_ceil(10_000_000)).unwrap_or(u64::MAX))
}

/// A volume between 0 and 1; what is not a number is 0.
fn unit(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
}

fn clean(l: Level) -> Level {
    Level { volume: unit(l.volume), muted: u32::from(l.muted != 0) }
}

/// Whether a stream of this format is read by the program.
fn is_loopback(f: &StreamFormat) -> bool {
    f.flags & LOOPBACK != 0
}
