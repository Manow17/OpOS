//! `src/wave/output.rs` on the host, over a stream and a clock of this
//! file's own: a mixer that is not there and comes back, what is heard
//! after a pause, and playback rates, sample for sample.

// `output.rs` finds the stand-ins below under the names it uses in winmm.
extern crate self as opos_audioclient;

#[allow(dead_code)] // PlaySound's half is not used here
#[path = "../src/wave/output.rs"]
mod output;

use opos_winabi::audio::{LOST, RUNNING, SAMPLE_I16, STOPPED, StreamFormat, StreamInfo};
use output::{Output, UNIT};
use std::cell::RefCell;

const RATE: usize = 48_000;
const FRAME: usize = 4;
/// Frames and time of one turn of the mixer: 10 ms.
const PERIOD: usize = RATE / 100;
const PERIOD_TIME: u64 = 100_000;

/// The machine: its clock, its mixer and the one stream.
#[derive(Default)]
struct World {
    now: u64,
    mixer: bool,
    /// How often the stream was started, or should have been.
    starts: usize,
    running: bool,
    ring: Vec<u8>,
    written: usize,
    read: usize,
    /// Everything the mixer took.
    heard: Vec<u8>,
}

thread_local! {
    static WORLD: RefCell<World> = RefCell::default(); // one for each test
}

fn world<R>(f: impl FnOnce(&mut World) -> R) -> R {
    WORLD.with(|w| f(&mut w.borrow_mut()))
}

/// Lets 10 ms go by.
fn period() {
    world(|w| {
        w.now += PERIOD_TIME;
        if w.running && w.mixer {
            for _ in 0..PERIOD.min(w.written - w.read) {
                let at = w.read * FRAME % w.ring.len();
                w.heard.extend_from_slice(&w.ring[at..at + FRAME]);
                w.read += 1;
            }
        }
    });
}

#[allow(non_snake_case)]
mod sys {
    //! What `output.rs` calls of `sys.rs`. No test waits for an event.
    pub const INFINITE: u32 = u32::MAX;
    pub const WAIT_OBJECT_0: u32 = 0;
    pub const WAIT_TIMEOUT: u32 = 258;

    pub fn now() -> u64 {
        super::world(|w| w.now)
    }
    pub unsafe fn CreateEventW(_: usize, _: i32, _: i32, _: *const u16) -> usize {
        1
    }
    pub unsafe fn SetEvent(_: usize) -> i32 {
        1
    }
    pub unsafe fn ResetEvent(_: usize) -> i32 {
        1
    }
    pub unsafe fn CloseHandle(_: usize) -> i32 {
        1
    }
    pub unsafe fn Sleep(_: u32) {}
    pub unsafe fn WaitForSingleObject(_: usize, _: u32) -> u32 {
        WAIT_TIMEOUT
    }
    pub unsafe fn WaitForMultipleObjects(_: u32, _: *const usize, _: i32, _: u32) -> u32 {
        WAIT_TIMEOUT
    }
}

/// The stand-in for `opos_audioclient::Stream`.
pub struct Stream;

pub struct Position {
    pub frames: u64,
}

impl Stream {
    pub fn open(format: &StreamFormat) -> Result<Stream, i32> {
        world(|w| w.ring = vec![0; format.ring as usize * FRAME]);
        Ok(Stream)
    }
    pub fn set_event(&self, _: usize) -> Result<(), i32> {
        Ok(())
    }
    pub fn set_volume(&self, _: &[f32]) -> Result<(), i32> {
        Ok(())
    }
    /// Without a mixer: STATUS_DEVICE_NOT_READY.
    pub fn start(&self) -> Result<(), i32> {
        world(|w| {
            w.starts += 1;
            w.running |= w.mixer;
            if w.mixer { Ok(()) } else { Err(0xC000_00A3u32 as i32) }
        })
    }
    pub fn stop(&self) -> Result<(), i32> {
        world(|w| w.running = false);
        Ok(())
    }
    /// While it runs: STATUS_INVALID_DEVICE_STATE.
    pub fn reset(&self) -> Result<(), i32> {
        world(|w| {
            if w.running {
                return Err(0xC000_0184u32 as i32);
            }
            (w.written, w.read) = (0, 0);
            Ok(())
        })
    }
    pub fn info(&self) -> Result<StreamInfo, i32> {
        world(|w| {
            let state = match (w.running, w.mixer) {
                (false, _) => STOPPED,
                (true, true) => RUNNING,
                (true, false) => LOST,
            };
            Ok(StreamInfo { played: w.read as u64, time: w.now, starved: 0, state, reserved: 0 })
        })
    }
    pub fn position(&self) -> Position {
        Position { frames: world(|w| w.read as u64) }
    }
    pub fn padding(&self) -> u32 {
        world(|w| (w.written - w.read) as u32)
    }
    pub fn space(&self, frames: u32) -> (*mut [u8], *mut [u8]) {
        world(|w| {
            let (all, start) = (w.ring.len(), w.written * FRAME % w.ring.len());
            let bytes = frames as usize * FRAME;
            let (head, tail) = w.ring.split_at_mut(start);
            let first = bytes.min(all - start);
            (&mut tail[..first] as *mut [u8], &mut head[..bytes - first] as *mut [u8])
        })
    }
    pub fn commit(&self, frames: u32) {
        world(|w| w.written += frames as usize);
    }
}

fn open(mixer: bool) -> Output {
    world(|w| w.mixer = mixer);
    let format = StreamFormat { rate: RATE as u32, channels: 2, mask: 0, sample: SAMPLE_I16, ring: 0, flags: 0, session: [0; 16] };
    Output::open(&format).expect("a stream")
}

/// `ms` milliseconds in which every frame has another value.
fn samples(ms: usize) -> Vec<u8> {
    (1..=(RATE / 1000 * ms) as u32).flat_map(u32::to_le_bytes).collect()
}

/// Something that is played: what waveOut's thread does with a header.
struct Tape {
    data: Vec<u8>,
    at: u64,
    rate: u32,
    /// The last position, which must not go back.
    heard: u64,
}

impl Tape {
    fn new(data: Vec<u8>, rate: u32) -> Tape {
        Tape { data, at: 0, rate, heard: 0 }
    }

    /// Plays on for `periods` times 10 ms.
    fn play(&mut self, out: &mut Output, periods: usize) {
        for _ in 0..periods {
            // SAFETY: the whole frames of `data`.
            unsafe { out.put(self.data.as_ptr(), (self.data.len() / FRAME) as u64, &mut self.at, self.rate) };
            out.start();
            period();
            out.check();
            let heard = out.heard();
            assert!(heard >= self.heard && heard <= out.written, "the position went from {} to {heard} of {}", self.heard, out.written);
            self.heard = heard;
        }
    }
}

#[test]
fn a_mixer_that_is_late_is_heard_all_the_same() {
    let mut out = open(false);
    let mut tape = Tape::new(samples(5000), UNIT);
    tape.play(&mut out, 50);
    // Without a mixer the clock goes on.
    assert!((RATE as u64 * 4 / 10..=RATE as u64 / 2).contains(&tape.heard), "{} frames in 500 ms", tape.heard);
    world(|w| w.mixer = true);
    tape.play(&mut out, 500);
    assert_eq!(tape.heard, 5 * RATE as u64);
    let heard = world(|w| std::mem::take(&mut w.heard));
    assert!(heard.len() >= 3 * RATE * FRAME, "only {} frames were heard", heard.len() / FRAME);
    assert!(tape.data.ends_with(&heard), "what was heard is not the rest of the sound");
}

#[test]
fn a_reset_does_not_keep_a_lost_stream_silent() {
    let mut out = open(true);
    Tape::new(samples(1000), UNIT).play(&mut out, 20);
    world(|w| w.mixer = false);
    Tape::new(samples(1000), UNIT).play(&mut out, 20);
    world(|w| w.mixer = true);
    out.reset();
    assert_eq!(out.heard(), 0);
    world(|w| w.heard.clear());
    let mut tape = Tape::new(samples(3000), UNIT);
    tape.play(&mut out, 320);
    let heard = world(|w| std::mem::take(&mut w.heard));
    assert!(heard.len() >= RATE * FRAME, "only {} frames were heard", heard.len() / FRAME);
    assert!(tape.data.ends_with(&heard), "what was heard is not the rest of the sound");
    // And another reset begins at 0 again.
    out.reset();
    assert_eq!((out.heard(), out.written), (0, 0));
}

#[test]
fn a_mixer_that_comes_back_does_not_play_what_was_left() {
    let mut out = open(true);
    let mut tape = Tape::new(samples(1000), UNIT);
    tape.play(&mut out, 20);
    world(|w| w.mixer = false);
    tape.play(&mut out, 5);
    out.stop();
    let before = world(|w| {
        w.mixer = true;
        w.heard.len()
    });
    for _ in 0..20 {
        period();
    }
    assert_eq!(world(|w| w.heard.len()), before, "a paused device was heard");
}

#[test]
fn without_a_mixer_the_tries_become_rare() {
    let mut out = open(false);
    Tape::new(samples(100), UNIT).play(&mut out, 1000);
    // At once, and after 1, 3 and 7 seconds.
    assert_eq!(world(|w| w.starts), 4);
}

#[test]
fn rates_and_pauses_lose_and_repeat_nothing() {
    for rate in [UNIT, 2 * UNIT, UNIT / 2, UNIT / 2 * 3] {
        world(|w| *w = World::default());
        let mut out = open(true);
        let mut tape = Tape::new(samples(1000), rate);
        for _ in 0..30 {
            tape.play(&mut out, 7);
            out.stop();
            period();
        }
        let frames = tape.data.len() / FRAME;
        let wanted: Vec<u8> = (0u64..).map(|i| ((i * u64::from(rate)) >> 16) as usize).take_while(|&n| n < frames).flat_map(|n| tape.data[n * FRAME..][..FRAME].to_vec()).collect();
        assert!(world(|w| w.heard == wanted), "at rate {rate:#x}");
    }
}
