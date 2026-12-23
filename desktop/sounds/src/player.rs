//! The thread that plays: at most one in a process, and the latest sound
//! wins.
//!
//! [`STATE`] is all the two sides share: 0 while no thread runs, else
//! [`RUNNING`] with the sound wanted next (its number plus 1, or 0). The
//! thread ends only by exchanging "running, nothing wanted" for 0, so a
//! request either reaches it or starts a new one.
//!
//! Every wait has a limit, and a sound as a whole has its length and a
//! second, so a mixer that stops cannot hold the thread.

use crate::settings::{self, Source, User};
use crate::{SOUNDS, Sound, built_in, sys};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use opos_audio::{Sample, WavFormat};
use opos_audioclient::{Control, Stream};
use opos_winabi::audio::{LOST, MAX_CHANNELS, SAMPLE_F32, SAMPLE_I16, SAMPLE_I24, SAMPLE_I32, SAMPLE_U8, StreamFormat};

const RUNNING: u32 = 1 << 31;
static STATE: AtomicU32 = AtomicU32::new(0);

/// The volume panel's entry for the sounds, the same in every process
/// (95E337A4-2E2B-4D84-B0C0-36361CAF0804).
const SESSION: [u8; 16] = [0xA4, 0x37, 0xE3, 0x95, 0x2B, 0x2E, 0x84, 0x4D, 0xB0, 0xC0, 0x36, 0x36, 0x1C, 0xAF, 0x08, 0x04];
const SESSION_NAME: &str = "System sounds";

/// Largest file played: a longer one is not a system sound.
const MAX_FILE: usize = 16 << 20;
/// The rates a stream can have.
const RATES: core::ops::RangeInclusive<u32> = 1_000..=200_000;
/// Longest wait for the stream's event, which comes every 10 ms (ms).
const WAIT_MS: u32 = 50;
/// How much longer than its length a sound may take (ms).
const GRACE_MS: u64 = 1_000;

/// Asks for the sound: from the thread that runs, else from a new one.
pub fn request(sound: Sound) -> bool {
    let before = STATE.swap(RUNNING | (sound as u32 + 1), Ordering::AcqRel);
    if before & RUNNING != 0 || sys::start_thread(worker) {
        return true;
    }
    STATE.store(0, Ordering::Release);
    false
}

/// Whether another sound is asked for.
fn wanted() -> bool {
    STATE.load(Ordering::Acquire) & !RUNNING != 0
}

extern "system" fn worker(_: usize) -> u32 {
    loop {
        // Takes the request and stays running.
        match STATE.fetch_and(RUNNING, Ordering::AcqRel) & !RUNNING {
            0 => {
                if STATE.compare_exchange(RUNNING, 0, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                    return 0;
                }
            }
            n => {
                if let Some(sound) = SOUNDS.get(n as usize - 1) {
                    perform(sound);
                }
            }
        }
    }
}

/// Finds the sound's file and plays it to its end, or until another sound
/// is wanted.
fn perform(sound: &Sound) {
    let file = match settings::source(&User, sound) {
        Source::Nothing => return,
        Source::BuiltIn => None,
        Source::File(path) => sys::read(&path, MAX_FILE),
    };
    let clip = file.as_deref().and_then(Clip::new).or_else(|| Clip::new(built_in(sound)));
    if let Some(clip) = clip {
        name_session();
        // A sound that cannot be heard is no error for anyone.
        let _ = play(&clip);
    }
}

/// Names the sounds' session for the volume panel, once in a process.
fn name_session() {
    static NAMED: AtomicBool = AtomicBool::new(false);
    if NAMED.load(Ordering::Relaxed) {
        return;
    }
    let name: alloc::vec::Vec<u16> = SESSION_NAME.encode_utf16().collect();
    let named = Control::open().and_then(|c| c.name_session(SESSION, &name)).is_ok();
    NAMED.store(named, Ordering::Relaxed);
}

/// Plays the clip; None if the stream refused.
fn play(clip: &Clip) -> Option<()> {
    // Declared before the stream, so it goes after it.
    let event = sys::Handle::event()?;
    let mut stream = Stream::open(&clip.format()).ok()?;
    stream.set_event(event.raw()).ok()?;
    let mut tape = Tape::new(clip);
    fill(&mut stream, &mut tape);
    stream.start().ok()?;
    let until = sys::ticks() + clip.millis() + GRACE_MS;
    while sys::ticks() < until {
        event.wait(WAIT_MS);
        if wanted() {
            tape.cut();
        }
        fill(&mut stream, &mut tape);
        match stream.info() {
            Ok(i) if i.state != LOST && (tape.next < tape.end || i.played < tape.next as u64) => {}
            _ => break,
        }
    }
    // One more period, down to silence: it brings out the last samples in
    // the mixer's resampler, and one that ran out of time ends softly.
    let _ = stream.set_volume(&[0.0; MAX_CHANNELS][..clip.channels]);
    event.wait(WAIT_MS);
    stream.stop().ok()
}

/// Gives the stream as much of the tape as it has room for.
fn fill(stream: &mut Stream, tape: &mut Tape) {
    let (first, second) = stream.space((tape.end - tape.next) as u32);
    let mut frames = 0;
    for room in [first, second] {
        let room: *mut [u8] = room;
        if room.len() != 0 {
            // SAFETY: the ring's free part, mapped while the stream is
            // open; the mixer reads none of it before `commit`, and this
            // is the only thread that writes to it.
            frames += tape.put(unsafe { &mut *room });
        }
    }
    if frames != 0 {
        stream.commit(frames as u32);
    }
}

/// A WAV file's samples, in a format a stream takes.
pub struct Clip<'a> {
    rate: u32,
    channels: usize,
    kind: Sample,
    /// Bytes of a frame.
    frame: usize,
    /// Whole frames.
    data: &'a [u8],
}

impl<'a> Clip<'a> {
    /// None if it is no WAV file, not PCM, or outside a stream's limits.
    pub fn new(file: &'a [u8]) -> Option<Clip<'a>> {
        let wav = opos_audio::wav(file).ok()?;
        let WavFormat::Pcm(kind) = wav.format else { return None };
        let channels = usize::from(wav.channels);
        if !(1..=MAX_CHANNELS).contains(&channels) || !RATES.contains(&wav.rate) {
            return None;
        }
        let frame = channels * shape(kind).1;
        let data = &wav.data[..wav.data.len() / frame * frame];
        Some(Clip { rate: wav.rate, channels, kind, frame, data })
    }

    pub fn frames(&self) -> usize {
        self.data.len() / self.frame
    }

    fn millis(&self) -> u64 {
        self.frames() as u64 * 1000 / u64::from(self.rate)
    }

    /// Frames of 5 ms, in which a sound that is cut off fades out.
    pub fn fade(&self) -> usize {
        self.rate as usize / 200
    }

    /// The clip's stream, with a ring of 100 ms.
    fn format(&self) -> StreamFormat {
        StreamFormat {
            rate: self.rate,
            channels: self.channels as u32,
            mask: 0,
            sample: shape(self.kind).0,
            ring: self.rate / 10,
            flags: 0,
            session: SESSION,
        }
    }
}

/// A sample's `SAMPLE_*` and its bytes.
fn shape(kind: Sample) -> (u32, usize) {
    match kind {
        Sample::U8 => (SAMPLE_U8, 1),
        Sample::I16 => (SAMPLE_I16, 2),
        Sample::I24 => (SAMPLE_I24, 3),
        Sample::I32 => (SAMPLE_I32, 4),
        Sample::F32 => (SAMPLE_F32, 4),
    }
}

/// What is left to give of a clip, in frames.
pub struct Tape<'a> {
    clip: &'a Clip<'a>,
    pub next: usize,
    pub end: usize,
    /// Where it began to fade out.
    fading: Option<usize>,
}

impl<'a> Tape<'a> {
    pub fn new(clip: &'a Clip<'a>) -> Tape<'a> {
        Tape { clip, next: 0, end: clip.frames(), fading: None }
    }

    /// Ends the clip here, with a short fade. (What is in the ring already
    /// still plays before it.)
    pub fn cut(&mut self) {
        if self.fading.is_none() {
            self.fading = Some(self.next);
            self.end = self.end.min(self.next + self.clip.fade());
        }
    }

    /// Puts the next frames into `out`, as many whole ones as fit; how
    /// many.
    pub fn put(&mut self, out: &mut [u8]) -> usize {
        let Clip { channels, kind, frame, data, .. } = *self.clip;
        let count = (out.len() / frame).min(self.end - self.next);
        let out = &mut out[..count * frame];
        out.copy_from_slice(&data[self.next * frame..][..count * frame]);
        if let Some(from) = self.fading {
            let mut samples = [0f32; MAX_CHANNELS];
            let samples = &mut samples[..channels];
            for (i, bytes) in out.chunks_exact_mut(frame).enumerate() {
                // The last frame of a whole fade is silent.
                let gain = 1.0 - (self.next + i + 1 - from) as f32 / self.clip.fade() as f32;
                opos_audio::to_f32(kind, bytes, samples);
                samples.iter_mut().for_each(|s| *s *= gain);
                opos_audio::from_f32(kind, samples, bytes);
            }
        }
        self.next += count;
        count
    }
}
