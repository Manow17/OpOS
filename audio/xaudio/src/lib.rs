//! XAudio2's engine: the graph of source, submix and mastering voices, and
//! its passes, a hundred a second, that turn queued buffers into samples.
//!
//! The engine takes no locks, starts no thread and keeps no clock: the DLL
//! (`win/xaudio2`) owns those, turns [`Error`] into XAudio2's codes and
//! decodes ADPCM before [`Engine::submit`].
//!
//! It does what Windows's XAudio2 2.9 was measured to do, down to the order of
//! the additions: `tests/windows` has the program that recorded it, and
//! `tests/recordings.rs` plays the same scenes here. The rules:
//!
//! * **A pass** ([`Engine::run`]): the source voices, the newest first, then
//!   the submix voices by their stage, the newest first in each, then the
//!   master. A started source tells of its own pass and its buffers, and all
//!   of that before its effects run.
//! * **When something acts.** Volumes, Start, Stop, Flush, Discontinuity and
//!   what `commit` lets go wait for the start of the next pass, or of this one
//!   if it is asked for in PassStart. A matrix and a filter act at once, and in
//!   a callback buffers, ExitLoop, ratios and all about effects do too. While
//!   the engine is stopped nothing waits.
//! * **Where gains act.** A source's volume acts after its effects; that of a
//!   submix or the master on what comes in, before them. Channel volumes and
//!   matrices act last.
//! * **Gains glide.** New gains are reached on a straight line in the first
//!   millisecond of the pass, from those of the last sound that went that way.
//!   After a pass without sound, new routes or a new chain they are there at
//!   once; a stopped voice remembers.
//! * **Gains are one.** A route has one matrix, all its gains multiplied. Each
//!   call works it out from what was set last, and that is what acts later: a
//!   volume, then a matrix in the same pass, and the matrix is undone.
//! * **Rates.** A source is converted to the rate of the voices it sends to
//!   before its filter and effects, a submix after them.
//! * **Filters** are shown to a program as the last pass used them.

#![no_std]

extern crate alloc;

mod engine;
mod filter;
mod levels;
mod mix;
mod queue;
mod resample;
mod voice;

use alloc::boxed::Box;
pub use engine::{Aside, Engine, Told};
use opos_audio::Sample;

/// Passes a second, unless [`Engine::with_quantum`] says otherwise.
pub const QUANTUM: usize = 100;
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
    /// Which speaker each channel is for (dwChannelMask); 0: the usual ones.
    pub mask: u32,
}

/// XAUDIO2_SEND_DESCRIPTOR: where a voice's sound goes.
#[derive(Clone, Copy)]
pub struct Route {
    pub to: Voice,
    /// The route has a filter of its own (XAUDIO2_SEND_USEFILTER).
    pub filter: bool,
}

/// XAUDIO2_FILTER_PARAMETERS.
#[derive(Clone, Copy, Debug, PartialEq)]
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
pub enum Event<'a> {
    PassStart,
    PassEnd,
    /// The bytes that must still be queued for this pass not to run dry.
    VoicePassStart(Voice, u32),
    VoicePassEnd(Voice),
    BufferStart(Voice, usize),
    BufferEnd(Voice, usize),
    LoopEnd(Voice, usize),
    StreamEnd(Voice),
    /// No callback of a program's, but the time a voice's effects run: call
    /// [`Aside::run`], without locks that a program's effect could wait for.
    /// If it is not called the engine does it afterwards.
    Effects(&'a mut Aside),
    /// The same for an effect's parameters: call [`Told::run`].
    Parameters(&'a mut Told),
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
    /// Not from inside a pass: destroying a voice, its routes, its effects.
    Busy,
}

/// An effect in a voice's chain: one of XAudio2's own or the wrapper of a
/// program's XAPO.
pub trait Effect {
    /// Channels in and out.
    fn channels(&self) -> (u32, u32);
    /// The rate it will run at and the frames of a pass, when it joins a
    /// voice and when the voice's new routes want another rate.
    fn lock(&mut self, rate: u32, frames: u32) {
        let _ = (rate, frames);
    }
    /// Processes a pass. `sound` false: the input is silent, and `input` holds
    /// nothing of use. `on` false: the effect is disabled and shall pass its
    /// input through. Whether `out` holds sound.
    fn run(&mut self, input: &[f32], sound: bool, out: &mut [f32], on: bool) -> bool;
    fn parameters(&mut self, bytes: &[u8]);
    /// Its parameters, for GetEffectParameters.
    fn read(&self, out: &mut [u8]) {
        let _ = out;
    }
}

/// A voice's effects, in the order they run.
pub type Effects = alloc::vec::Vec<Box<dyn Effect>>;
