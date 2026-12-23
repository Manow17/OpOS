//! A stream of `opos-audioclient` as winmm uses it: a ring of 100 ms that
//! is filled from one thread, an event that says when there is more to do,
//! and a clock of its own while the stream is lost, so that what is played
//! still comes to its end (`tests/output.rs`).

use crate::sys;
use opos_audioclient::Stream;
use opos_winabi::audio::{LOST, MAX_RING_BYTES, SAMPLE_I16, SAMPLE_I24, SAMPLE_U8, StreamFormat};

/// A playback rate of one (16.16 fixed point).
pub const UNIT: u32 = 0x1_0000;

/// The stream's event comes every 10 ms; after this long without one it is
/// time to ask whether the stream is lost.
const PATIENCE_MS: u32 = 30;
const LOST_PERIOD_MS: u32 = 10;

/// How long a lost stream waits before it is started again, in units of
/// 100 ns; twice as long after each try that failed, up to 64 s, as a try
/// without a mixer can take 2 s.
const RETRY: u64 = 10_000_000;
const MOST_DOUBLINGS: u32 = 6;

/// An unnamed event, closed with its owner.
pub struct Event(usize);

impl Event {
    pub fn new(manual: bool) -> Option<Event> {
        // SAFETY: no name, no security attributes.
        match unsafe { sys::CreateEventW(0, i32::from(manual), 0, core::ptr::null()) } {
            0 => None,
            h => Some(Event(h)),
        }
    }
    pub fn set(&self) {
        // SAFETY: this event's own handle.
        unsafe { sys::SetEvent(self.0) };
    }
    pub fn handle(&self) -> usize {
        self.0
    }
    pub fn clear(&self) {
        // SAFETY: this event's own handle.
        unsafe { sys::ResetEvent(self.0) };
    }
    /// Waits at most `ms`; the wait's result.
    pub fn wait(&self, ms: u32) -> u32 {
        // SAFETY: this event's own handle.
        unsafe { sys::WaitForSingleObject(self.0, ms) }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: this event's own handle.
        unsafe { sys::CloseHandle(self.0) };
    }
}

pub struct Output {
    stream: Stream, // dropped before the event it sets
    pub event: Event,
    rate: u32,
    pub frame: usize, // bytes
    ring: u32,        // frames
    running: bool,
    /// Frames put into the ring since the last reset.
    pub written: u64,
    /// Frames heard when it last stopped. The device still plays a few
    /// milliseconds after that; a position that stands still is worth more
    /// to a program than one that counts them.
    held: u64,
    /// The value of `written` at which the stream's own count began.
    base: u64,
    /// While the stream is lost: when the frames after `held` began to play.
    lost: Option<u64>,
    /// While it is lost: when to try it again, and how often that failed.
    retry: u64,
    failed: u32,
}

impl Output {
    /// `Err`: an NTSTATUS.
    pub fn open(format: &StreamFormat) -> Result<Output, i32> {
        const STATUS_NO_MEMORY: i32 = 0xC000_0017u32 as i32;
        let sample = match format.sample {
            SAMPLE_U8 => 1,
            SAMPLE_I16 => 2,
            SAMPLE_I24 => 3,
            _ => 4,
        };
        let frame = sample * format.channels.max(1);
        let ring = (format.rate / 10).clamp(1, MAX_RING_BYTES / frame);
        let event = Event::new(false).ok_or(STATUS_NO_MEMORY)?;
        let stream = Stream::open(&StreamFormat { ring, ..*format })?;
        stream.set_event(event.0)?;
        Ok(Output { stream, event, rate: format.rate, frame: frame as usize, ring, running: false, written: 0, held: 0, base: 0, lost: None, retry: 0, failed: 0 })
    }

    pub fn running(&self) -> bool {
        self.running
    }

    pub fn start(&mut self) {
        if self.running {
            return;
        }
        self.running = true;
        if self.lost.is_some() {
            self.lost = Some(sys::now());
        } else if self.stream.start().is_err() {
            self.lose();
        }
    }

    pub fn stop(&mut self) {
        if !self.running {
            return;
        }
        if self.lost.is_none() {
            // (One that cannot be stopped is lost, which `check` finds when
            // it runs again.)
            _ = self.stream.stop();
        }
        self.held = self.heard();
        self.running = false;
    }

    /// Stops and forgets what was not heard yet; positions begin at 0.
    pub fn reset(&mut self) {
        self.stop();
        self.written = 0;
        self.held = 0;
        self.base = 0;
        if self.lost.is_none() && self.stream.reset().is_err() {
            self.lose();
        }
    }

    pub fn set_volume(&self, channels: &[f32]) {
        // A lost stream has no volume to set.
        _ = self.stream.set_volume(channels);
    }

    /// Goes on by the clock from what was heard so far.
    fn lose(&mut self) {
        self.held = self.heard();
        let now = sys::now();
        self.lost = Some(now);
        self.retry = now + RETRY;
        self.failed = 0;
        // Or a mixer that comes back would play what is left in the ring.
        _ = self.stream.stop();
    }

    /// Tries a lost stream again. What the clock had not played yet counts
    /// as heard: the samples are gone.
    fn recover(&mut self) {
        if self.stream.reset().is_ok() && self.stream.start().is_ok() {
            self.base = self.written;
            self.held = self.written;
            self.lost = None;
        } else {
            self.failed = (self.failed + 1).min(MOST_DOUBLINGS);
            self.retry = sys::now() + (RETRY << self.failed);
        }
    }

    /// To be called when the event did not come in time.
    pub fn check(&mut self) {
        if !self.running {
            return;
        }
        if self.lost.is_some() {
            if sys::now() >= self.retry {
                self.recover();
            }
        } else if self.stream.info().map_or(true, |info| info.state == LOST) {
            self.lose();
        }
    }

    /// How long to wait for the event before calling `check`.
    pub fn patience(&self) -> u32 {
        match (self.running, self.lost) {
            (false, _) => sys::INFINITE,
            (true, None) => PATIENCE_MS,
            (true, Some(_)) => LOST_PERIOD_MS,
        }
    }

    /// Frames of `written` that have been heard.
    pub fn heard(&mut self) -> u64 {
        if !self.running {
            return self.held;
        }
        let Some(since) = self.lost else {
            return (self.base + self.stream.position().frames).min(self.written).max(self.held);
        };
        let now = sys::now();
        let heard = self.held + (u128::from(now.saturating_sub(since)) * u128::from(self.rate) / 10_000_000) as u64;
        if heard < self.written {
            return heard;
        }
        // It ran dry: time that passes from here on plays nothing.
        self.held = self.written;
        self.lost = Some(now);
        self.written
    }

    /// Frames for which the ring has room.
    fn room(&mut self) -> u32 {
        let waiting = match self.lost {
            None => self.stream.padding(),
            Some(_) => (self.written - self.heard()) as u32,
        };
        self.ring.saturating_sub(waiting)
    }

    /// Puts as much of `frames` frames at `data` into the ring as it has
    /// room for, from frame `at` on and `rate` frames for each one heard
    /// (both 16.16 fixed point); moves `at`, past the end when all is in.
    ///
    /// # Safety
    /// `data` points to `frames` whole frames.
    pub unsafe fn put(&mut self, data: *const u8, frames: u64, at: &mut u64, rate: u32) {
        let left = (frames << 16).saturating_sub(*at).div_ceil(u64::from(rate));
        let count = left.min(u64::from(self.room())) as u32;
        if count == 0 {
            return;
        }
        if self.lost.is_some() {
            *at += u64::from(count) * u64::from(rate);
            self.written += u64::from(count);
            return;
        }
        let (first, second) = self.stream.space(count);
        let mut put = 0;
        for part in [first as *mut [u8], second as *mut [u8]] {
            let (to, n) = (part.cast::<u8>(), part.len() / self.frame);
            if rate == UNIT {
                // SAFETY: `at` and the `n` frames from there are inside the
                // data (`left`), and the part has room for them.
                unsafe { core::ptr::copy_nonoverlapping(data.add((*at >> 16) as usize * self.frame), to, n * self.frame) };
                *at += (n as u64) << 16;
            } else {
                for i in 0..n {
                    // SAFETY: as above, frame by frame.
                    unsafe { core::ptr::copy_nonoverlapping(data.add((*at >> 16) as usize * self.frame), to.add(i * self.frame), self.frame) };
                    *at += u64::from(rate);
                }
            }
            put += n as u32;
        }
        self.stream.commit(put);
        self.written += u64::from(put);
    }
}

/// Plays PCM or float samples and waits; for PlaySound.
pub struct Playing {
    output: Output,
}

impl Playing {
    /// (`ring` is chosen here.)
    pub fn open(format: &StreamFormat) -> Option<Playing> {
        Output::open(format).ok().map(|output| Playing { output })
    }

    /// Plays `data` (whole frames) once, returning false as soon as `stop`
    /// (an event handle) is set. It returns once the last frame is in the
    /// ring, so that the next call goes on without a gap.
    pub fn play(&mut self, data: &[u8], stop: usize) -> bool {
        let frames = (data.len() / self.output.frame) as u64;
        let mut at = 0;
        // SAFETY: the caller's event; asking takes no time.
        if unsafe { sys::WaitForSingleObject(stop, 0) } == sys::WAIT_OBJECT_0 {
            self.output.stop();
            return false;
        }
        loop {
            // SAFETY: `frames` whole frames of the slice.
            unsafe { self.output.put(data.as_ptr(), frames, &mut at, UNIT) };
            self.output.start();
            if at >> 16 >= frames {
                return true;
            }
            if !self.wait(stop) {
                return false;
            }
        }
    }

    /// Waits until everything given has been heard, or `stop` is set
    /// (false).
    pub fn finish(&mut self, stop: usize) -> bool {
        while self.output.heard() < self.output.written {
            if !self.wait(stop) {
                return false;
            }
        }
        self.output.stop();
        true
    }

    /// Waits for the stream's event; false, and silence, if `stop` is set.
    fn wait(&mut self, stop: usize) -> bool {
        let handles = [stop, self.output.event.0];
        // SAFETY: two handles, open during the call.
        match unsafe { sys::WaitForMultipleObjects(2, handles.as_ptr(), 0, self.output.patience()) } {
            sys::WAIT_OBJECT_0 => {
                self.output.stop();
                return false;
            }
            sys::WAIT_TIMEOUT => self.output.check(),
            // `stop` is no event: the clock paces the loop.
            // SAFETY: only waits.
            u32::MAX => unsafe { sys::Sleep(LOST_PERIOD_MS) },
            _ => {}
        }
        true
    }
}
