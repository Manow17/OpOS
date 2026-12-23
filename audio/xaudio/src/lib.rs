//! XAudio2's engine: the graph of source, submix and mastering voices, and
//! its passes, a hundred a second, that turn queued buffers into samples.
//!
//! The engine takes no locks, starts no thread and keeps no clock: the DLL
//! (`win/xaudio2`) owns those, turns [`Error`] into XAudio2's codes and
//! decodes ADPCM before [`Engine::submit`]. As [`Engine::run`] has the
//! engine to itself, what a program calls from inside a callback has to
//! wait in the DLL until the pass is over.
//!
//! This is Phase 7 piece 1's engine: voices, routes, queues, operation
//! sets, events and [`Engine::state`] are as they shall be, but every pass
//! is silence. What would only be heard (volumes, matrices, filters,
//! effects) is checked and then dropped. Piece 17 rewrites the inside.

#![no_std]

extern crate alloc;

mod graph;
mod source;
#[cfg(test)]
mod tests;

use alloc::boxed::Box;
use alloc::vec::Vec;
use graph::{Change, Node, Voices};
use opos_audio::Sample;
use source::Source;

/// Passes a second.
pub const QUANTUM: usize = 100;
/// The most buffers a source voice queues (XAUDIO2_MAX_QUEUED_BUFFERS).
pub const MAX_BUFFERS: usize = 64;
pub const MAX_CHANNELS: u32 = 64;
pub const RATES: core::ops::RangeInclusive<u32> = 1000..=200_000;
/// The bounds of a frequency ratio (XAUDIO2_MIN_FREQ_RATIO and MAX).
pub const RATIOS: core::ops::RangeInclusive<f32> = 1.0 / 1024.0..=1024.0;

/// A source voice's flag: its ratio stays 1 (XAUDIO2_VOICE_NOPITCH).
pub const NO_PITCH: u32 = 2;
/// A source voice's flag: nor is it resampled (XAUDIO2_VOICE_NOSRC).
pub const NO_RESAMPLING: u32 = 4;
/// A source voice's flag: it has a filter (XAUDIO2_VOICE_USEFILTER).
pub const USE_FILTER: u32 = 8;
/// A buffer's flag: the stream ends with it (XAUDIO2_END_OF_STREAM).
pub const END_OF_STREAM: u32 = 0x40;
/// [`Buffer::loops`]: until ExitLoop (XAUDIO2_LOOP_INFINITE).
pub const LOOP_FOREVER: u32 = 255;

/// A voice's number, never used again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Voice(pub u32);

/// What a source voice's buffers hold.
#[derive(Clone, Copy)]
pub struct Format {
    pub channels: u32,
    pub rate: u32,
    pub sample: Sample,
}

/// XAUDIO2_SEND_DESCRIPTOR: where a voice's sound goes.
#[derive(Clone, Copy)]
pub struct Route {
    pub to: Voice,
    /// The route has a filter of its own (XAUDIO2_SEND_USEFILTER).
    pub filter: bool,
}

/// XAUDIO2_FILTER_PARAMETERS.
#[derive(Clone, Copy)]
pub struct Filter {
    pub kind: u32,
    pub frequency: f32,
    pub one_over_q: f32,
}

/// XAUDIO2_BUFFER; the owner keeps the bytes until BufferEnd.
pub struct Buffer {
    /// [`END_OF_STREAM`].
    pub flags: u32,
    pub bytes: *const u8,
    pub len: u32,
    /// The part that is played, in frames: where it begins and its length
    /// (0: to the buffer's end).
    pub play: (u32, u32),
    /// The part that is repeated, the same way (0: to the played part's
    /// end).
    pub looped: (u32, u32),
    /// How often it is repeated: 0 to 254 or [`LOOP_FOREVER`].
    pub loops: u32,
    pub context: usize,
}

/// Setters take XAudio2's OperationSet: 0 acts now, others at `commit`.
pub enum Set<'a> {
    Outputs(&'a [Route]),
    /// `gains[from * i + j]`: channel `j` of the voice into channel `i` of
    /// `to` (None: its only output).
    Matrix { to: Option<Voice>, from: u32, into: u32, gains: &'a [f32] },
    Volume(f32),
    Channels(&'a [f32]),
    Ratio(f32),
    Filter(Filter),
    OutputFilter(Voice, Filter),
    Effect { index: u32, on: bool },
    Parameters { index: u32, bytes: &'a [u8] },
    Start,
    Stop { tails: bool },
    ExitLoop,
}

/// What a program's callbacks are told, in XAudio2's order, from within
/// `run`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    PassStart,
    PassEnd,
    /// The bytes that must still be queued for this pass not to run dry.
    VoicePassStart(Voice, u32),
    VoicePassEnd(Voice),
    BufferStart(Voice, usize),
    BufferEnd(Voice, usize),
    LoopEnd(Voice, usize),
    StreamEnd(Voice),
}

/// Why a call was refused; the DLL has XAudio2's code for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// No such voice (any more).
    NoVoice,
    /// The call is not one for this kind of voice, or not for one made
    /// without the flag it needs.
    WrongVoice,
    /// An argument is outside what XAudio2 allows.
    Invalid,
    /// Another voice sends to it.
    InUse,
    /// There is no mastering voice yet, or already one.
    Master,
    /// [`MAX_BUFFERS`] are queued.
    Full,
}

/// An effect in a voice's chain: one of XAudio2's own or the wrapper of a
/// program's XAPO.
pub trait Effect {
    /// Channels in and out.
    fn channels(&self) -> (u32, u32);
    /// Processes a pass; `on` false: passes it through. Whether `out`
    /// holds sound.
    fn run(&mut self, input: &[f32], out: &mut [f32], on: bool) -> bool;
    fn parameters(&mut self, bytes: &[u8]);
}

/// The graph.
#[derive(Default)]
pub struct Engine {
    voices: Voices,
    /// What waits for `commit`, in the order it was asked for.
    pending: Vec<(u32, Voice, Change)>,
}

impl Engine {
    pub fn new() -> Engine {
        Engine::default()
    }

    /// The mastering voice, of which there is one.
    pub fn master(&mut self, channels: u32, rate: u32) -> Result<Voice, Error> {
        if self.voices.master().is_some() {
            return Err(Error::Master);
        }
        Ok(self.voices.add(Node::master(channels, rate)?))
    }

    /// A submix voice, which goes to the master until it is given other
    /// outputs. Voices of a lower stage may send to it.
    pub fn submix(&mut self, channels: u32, rate: u32, stage: u32, effects: Vec<Box<dyn Effect>>) -> Result<Voice, Error> {
        let master = self.voices.master().ok_or(Error::Master)?;
        Ok(self.voices.add(Node::submix(channels, rate, stage, effects, master)?))
    }

    /// A source voice, stopped and with an empty queue, which goes to the
    /// master until it is given other outputs.
    pub fn source(&mut self, format: &Format, flags: u32, max_ratio: f32, effects: Vec<Box<dyn Effect>>) -> Result<Voice, Error> {
        let master = self.voices.master().ok_or(Error::Master)?;
        Ok(self.voices.add(Node::source(format, flags, max_ratio, effects, master)?))
    }

    /// Ends a voice at once, without events for what it had queued.
    pub fn destroy(&mut self, voice: Voice) -> Result<(), Error> {
        self.voices.remove(voice)?;
        self.pending.retain(|p| p.1 != voice);
        Ok(())
    }

    /// Changes `voice` now (`operation` 0) or at `commit(operation)`. What
    /// is wrong with it is said here in both cases.
    pub fn set(&mut self, voice: Voice, what: Set, operation: u32) -> Result<(), Error> {
        let Some(change) = self.voices.check(voice, &what)? else {
            return Ok(());
        };
        if operation == 0 {
            self.voices.apply(voice, change);
        } else {
            self.pending.push((operation, voice, change));
        }
        Ok(())
    }

    /// Does what was asked for with `operation` (0: with any), all of it
    /// before the next pass.
    pub fn commit(&mut self, operation: u32) {
        for (set, voice, change) in core::mem::take(&mut self.pending) {
            if operation == 0 || set == operation {
                self.voices.apply(voice, change);
            } else {
                self.pending.push((set, voice, change));
            }
        }
    }

    /// Queues `buffer` on a source voice.
    pub fn submit(&mut self, voice: Voice, buffer: Buffer) -> Result<(), Error> {
        self.voices.source(voice)?.submit(&buffer)
    }

    /// Empties a source voice's queue, but for the buffer a started voice
    /// is playing. The next pass tells the buffers' ends.
    pub fn flush(&mut self, voice: Voice) -> Result<(), Error> {
        self.voices.source(voice)?.flush();
        Ok(())
    }

    /// The stream ends with the last buffer queued (Discontinuity).
    pub fn end_of_stream(&mut self, voice: Voice) -> Result<(), Error> {
        self.voices.source(voice)?.end_of_stream();
        Ok(())
    }

    /// What is current (its context, 0: nothing), how many buffers are
    /// queued with it, samples played since the stream began. None: not a
    /// source voice.
    pub fn state(&self, voice: Voice) -> Option<(usize, u32, u64)> {
        self.voices.get(voice).ok()?.source.as_ref().map(Source::state)
    }

    /// One pass: the master's frames of a hundredth of a second.
    pub fn run(&mut self, out: &mut [f32], event: &mut dyn FnMut(Event)) {
        out.fill(0.0);
        event(Event::PassStart);
        // The time is what `out` lasts, so that a rate that is no multiple
        // of 100 keeps its pitch whatever the DLL makes of its frames.
        let seconds = self.voices.seconds(out.len());
        for (voice, source) in self.voices.sources() {
            source.pass(voice, seconds, event);
        }
        event(Event::PassEnd);
    }
}
