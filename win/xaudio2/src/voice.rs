//! The voices as programs see them: IXAudio2SourceVoice, SubmixVoice and
//! MasteringVoice. What a voice does is the engine's business; this file
//! checks what programs give and keeps what they ask back, `voice/entry.rs`
//! has the tables and the functions in them, `voice/buffer.rs` the checks of a
//! buffer.

mod buffer;
mod entry;

use crate::abi::{self, Details, E_INVALID_CALL, Performance, S_OK, Sends, SourceBuffer};
use crate::effect::{Chain, Slot};
use crate::format;
use crate::instance::{Instance, Version, Voices};
use crate::matrix;
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::ptr::null_mut;
use opos_xaudio::{Buffer, Effects, Engine, Error, Filter, Route, Set};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Source,
    Submix,
    Master,
    /// 2.7's second and later mastering voices.
    LaterMaster,
}

/// A voice; the program's pointer is the object's own address.
#[repr(C)]
pub struct Voice {
    table: &'static (),
    instance: *const Instance,
    pub id: opos_xaudio::Voice,
    pub kind: Kind,
    /// The program's IXAudio2VoiceCallback, or null.
    pub callback: *mut c_void,
    /// What GetVoiceDetails shows.
    details: Details,
    /// The rate the engine has a submix or mastering voice at; 2.7 shows
    /// what the program gave.
    rate: u32,
    /// Of a source voice.
    format: Option<format::Source>,
    /// What changes, under the instance's lock.
    inner: UnsafeCell<Inner>,
}

/// Volumes and matrices are kept here and not asked of the engine: a getter
/// gives the last value set even while it waits in an operation set.
struct Inner {
    sends: Vec<Sent>,
    /// Channels after the effects.
    out_channels: u32,
    slots: Vec<Slot>,
    /// Threads in an effect's GetParameters.
    asking: u32,
    /// Replaced meanwhile, each with a reference until the last has left.
    replaced: Vec<*mut c_void>,
    volume: f32,
    channel_volumes: Vec<f32>,
    /// A source voice's rate, which SetSourceSampleRate changes.
    source_rate: u32,
    /// The buffers the engine still has.
    tokens: Vec<Box<Token>>,
}

/// One of a voice's sends.
pub struct Sent {
    pub to: *mut Voice,
    flags: u32,
    /// Its matrix: a row of the voice's channels for each of `to`'s.
    gains: Vec<f32>,
}

impl Sent {
    /// To `to` with nothing special.
    pub fn plain(to: *mut Voice) -> Sent {
        Sent { to, flags: 0, gains: Vec::new() }
    }

    /// The voice at its other end.
    fn target(&self) -> &Voice {
        // SAFETY: a voice lives as long as another sends to it.
        unsafe { &*self.to }
    }
    fn filtered(&self) -> bool {
        self.flags & abi::SEND_USEFILTER != 0
    }
}

/// A queued buffer: what the program calls it and, for ADPCM, its samples.
/// The engine knows it by its address.
struct Token {
    context: *mut c_void,
    samples: Vec<i16>,
}

/// What a voice is made of, checked and ready.
pub struct Plan {
    pub kind: Kind,
    pub callback: *mut c_void,
    pub details: Details,
    pub rate: u32,
    pub format: Option<format::Source>,
    pub sends: Vec<Sent>,
}

impl Voice {
    /// Makes the object for `id`, which the engine has just made with
    /// `chain`, and sets what the engine was not told yet.
    pub fn add(instance: &Instance, engine: &mut Engine, voices: &mut Voices, id: opos_xaudio::Voice, mut plan: Plan, chain: Chain) -> *mut Voice {
        default_gains(instance.version, engine, id, chain.channels, mask(plan.format, chain.channels), &mut plan.sends);
        if instance.version == Version::V7 {
            // 2.9's voices begin with another filter that changes nothing.
            let _ = engine.set(id, Set::Filter(LOW_PASS), 0);
        }
        for (i, _) in chain.on.iter().enumerate().filter(|(_, on)| !**on) {
            let _ = engine.set(id, Set::Effect { index: i as u32, on: false }, 0);
        }
        let inner = Inner {
            sends: plan.sends,
            out_channels: chain.channels,
            slots: chain.slots,
            asking: 0,
            replaced: Vec::new(),
            volume: 1.0,
            channel_volumes: vec![1.0; chain.channels as usize],
            source_rate: plan.details.rate,
            tokens: Vec::new(),
        };
        let voice = Box::into_raw(Box::new(Voice { table: entry::table(plan.kind), instance, id, kind: plan.kind, callback: plan.callback, details: plan.details, rate: plan.rate, format: plan.format, inner: UnsafeCell::new(inner) }));
        voices.add(voice);
        if matches!(plan.kind, Kind::Master | Kind::LaterMaster) {
            voices.master = voice;
        }
        voice
    }

    /// Ends a voice, unless another sends to it. Gives its effects, to be let
    /// go of without a lock.
    ///
    /// # Safety
    /// `voice` is one of the instance's, and no pass is running.
    pub unsafe fn end(instance: &Instance, voice: *mut Voice) -> Effects {
        // SAFETY: the caller's contract.
        let (id, kind) = unsafe { ((*voice).id, (*voice).kind) };
        // Asked and done in one: another thread may be making a voice.
        let ended = instance.with(|engine, voices| {
            let effects = if voices.sent_to(voice) { None } else { engine.destroy(id).ok() }?;
            voices.remove(voice);
            Some(effects)
        });
        let Some(effects) = ended.flatten() else { return Effects::new() };
        if kind == Kind::Master {
            instance.close_output();
        }
        // SAFETY: neither the engine nor the list has it any more. Its
        // buffers' samples go with it.
        drop(unsafe { Box::from_raw(voice) });
        effects
    }

    /// Where it sends to (under the instance's lock).
    pub fn sends(&self) -> &[Sent] {
        &self.inner().sends
    }

    #[allow(clippy::mut_from_ref)] // The lock makes it unique.
    fn inner(&self) -> &mut Inner {
        // SAFETY: every caller is inside `Instance::with` or the mixing
        // thread's `event`, both under the instance's lock.
        unsafe { &mut *self.inner.get() }
    }

    fn instance(&self) -> &Instance {
        // SAFETY: an engine outlives its voices.
        unsafe { &*self.instance }
    }

    /// Whether it is a voice of `xaudio2_7.dll`.
    fn v7(&self) -> bool {
        self.instance().version == Version::V7
    }

    /// Its effects are told that the engine ends (no pass runs any more).
    pub fn reset_effects(&self) {
        for slot in &self.inner().slots {
            // SAFETY: the voice still has its effects.
            unsafe { slot.reset() };
        }
    }

    /// The bytes a program must still queue for this pass, of the `bytes` of
    /// samples the engine lacks: ADPCM comes in whole blocks.
    pub fn wanted(&self, engine: &Engine, bytes: u32) -> u32 {
        let Some(f) = self.format else { return bytes };
        let frame = f.sample.bytes() as u32 * f.channels;
        let mut frames = bytes / frame;
        if self.v7() {
            // It leaves out the frame its converter looks ahead.
            let (numerator, denominator) = self.instance().quantum();
            let rate = self.inner().source_rate as f32 * engine.ratio(self.id).unwrap_or(1.0);
            let pass = rate * numerator as f32 / denominator as f32;
            frames = frames.min(pass as u32);
        }
        if f.adpcm { frames.div_ceil(buffer::unit(&f)) * f.block } else { frames * frame }
    }

    /// SamplesPlayed when the engine has played so many: ADPCM is counted by
    /// the block, as it is decoded.
    fn decoded(&self, played: u64) -> u64 {
        self.format.map_or(played, |f| played.next_multiple_of(buffer::unit(&f).into()))
    }

    /// What this voice adds to GetPerformanceData.
    pub fn count(&self, engine: &Engine, figures: &mut Performance) {
        let active = match self.kind {
            Kind::Source => {
                figures.sources += 1;
                engine.running(self.id)
            }
            Kind::Submix => true,
            Kind::Master | Kind::LaterMaster => return,
        };
        let Some(to) = send_rate(self.sends()).filter(|_| active) else {
            figures.active_sources += u32::from(self.kind == Kind::Source && active);
            return;
        };
        if self.kind == Kind::Source {
            figures.active_sources += 1;
            figures.active_resamplers += u32::from(!self.fixed_rate() || self.inner().source_rate != to);
            // Without a converter Windows counts two.
            figures.active_mixes += if self.details.active_flags & abi::VOICE_NOSRC != 0 { 2 } else { 1 };
        } else {
            figures.active_submixes += 1;
            figures.active_resamplers += u32::from(self.rate != to);
            figures.active_mixes += 1;
        }
    }

    /// What the program calls the buffer with this token.
    pub fn context(token: usize) -> *mut c_void {
        // SAFETY: 0 or a token the engine still has.
        unsafe { (token as *const Token).as_ref() }.map_or(null_mut(), |t| t.context)
    }

    /// The engine is through with a buffer.
    pub fn ended(&self, token: usize) {
        self.inner().tokens.retain(|t| &raw const **t as usize != token);
    }

    /// A setter's answer: 2.7 says S_OK whatever it was asked.
    fn answer(&self, done: Option<Result<(), Error>>) -> i32 {
        if self.v7() || done == Some(Ok(())) { S_OK } else { E_INVALID_CALL }
    }

    /// Tells the engine, and `keep`s what a getter shall answer from now on.
    fn set(&self, what: Set, operation: u32, keep: impl FnOnce(&mut Inner)) -> i32 {
        if operation == abi::INVALID_OPSET && !self.v7() {
            return E_INVALID_CALL;
        }
        self.answer(self.instance().with(|engine, _| {
            let done = engine.set(self.id, what, operation);
            if done.is_ok() || self.v7() {
                keep(self.inner());
            }
            done
        }))
    }

    /// Whether it is a source whose ratio and rate cannot change.
    fn fixed_rate(&self) -> bool {
        self.kind == Kind::Source && self.details.active_flags & (abi::VOICE_NOPITCH | abi::VOICE_NOSRC) != 0
    }

    /// Takes a buffer: its bytes as they are, or ADPCM decoded.
    ///
    /// # Safety
    /// The buffer's bytes are there until its end.
    unsafe fn submit(&self, b: &SourceBuffer) -> Result<(), i32> {
        let Some(format) = self.format else { return Err(E_INVALID_CALL) };
        let b = if self.v7() { buffer::lenient(&format, b) } else { buffer::strict(&format, b)? };
        let mut token = Box::new(Token { context: b.context, samples: Vec::new() });
        let (mut bytes, mut len) = (b.data, b.bytes);
        if format.adpcm && len > 0 {
            // SAFETY: the program's buffer, as long as it says.
            token.samples = buffer::decode(&format, unsafe { core::slice::from_raw_parts(b.data, b.bytes as usize) }).ok_or(E_INVALID_CALL)?;
            bytes = token.samples.as_ptr().cast();
            len = (token.samples.len() * 2) as u32;
        }
        let buffer = Buffer { flags: b.flags, bytes, len, play: (b.play_begin, b.play_length), looped: (b.loop_begin, b.loop_length), loops: b.loop_count, context: &raw const *token as usize };
        let taken = self.instance().with(|engine, _| {
            engine.submit(self.id, buffer)?;
            self.inner().tokens.push(token);
            Ok::<(), Error>(())
        });
        if taken == Some(Ok(())) { Ok(()) } else { Err(E_INVALID_CALL) }
    }
}

/// What a filter of 2.7 is until it is set.
const LOW_PASS: Filter = Filter { kind: 0, frequency: 1.0, one_over_q: 1.0 };

/// The speakers a source's channels are for, as long as its effects leave it
/// those channels.
fn mask(format: Option<format::Source>, channels: u32) -> u32 {
    format.filter(|f| f.channels == channels).map_or(0, |f| f.mask)
}

/// What the engine is told of a voice's sends.
pub fn routes(sends: &[Sent]) -> Vec<Route> {
    sends.iter().map(|s| Route { to: s.target().id, filter: s.filtered() }).collect()
}

/// Gives new sends what they begin with, for a voice whose sound comes out in
/// `from` channels, those of the speakers `mask` if it says so.
fn default_gains(version: Version, engine: &mut Engine, id: opos_xaudio::Voice, from: u32, mask: u32, sends: &mut [Sent]) {
    for s in sends {
        let (to, into) = (s.target().id, s.target().details.channels);
        s.gains = matrix::default(version, from, mask, into);
        let _ = engine.set(id, Set::Matrix { to: Some(to), from, into, gains: &s.gains }, 0);
        if version == Version::V7 && s.filtered() {
            let _ = engine.set(id, Set::OutputFilter(to, LOW_PASS), 0);
        }
    }
}

/// Reads a program's list of sends (null: to the mastering voice). Of what
/// 2.7 lets pass, that which has no meaning is left out.
///
/// # Safety
/// `list` is null or a list as the program's header has it.
pub unsafe fn read_sends(version: Version, voices: &Voices, list: *const Sends) -> Result<Vec<Sent>, i32> {
    let sent = |to, flags| Sent { to, flags, gains: Vec::new() };
    if list.is_null() {
        return if voices.master.is_null() { Err(E_INVALID_CALL) } else { Ok(vec![Sent::plain(voices.master)]) };
    }
    // SAFETY: the caller's contract.
    let Sends { count, sends } = unsafe { list.read_unaligned() };
    let strict = version == Version::V9;
    if count != 0 && sends.is_null() || strict && count == 0 && !sends.is_null() {
        return Err(E_INVALID_CALL);
    }
    let mut all: Vec<Sent> = Vec::new();
    for i in 0..count as usize {
        // SAFETY: as above.
        let abi::Send { flags, voice } = unsafe { sends.add(i).read_unaligned() };
        if !voices.has(voice) {
            return Err(E_INVALID_CALL);
        }
        let new = sent(voice.cast(), flags);
        let right = new.target().kind != Kind::Source && all.iter().all(|s| s.to != new.to && s.target().rate == new.target().rate);
        if strict && !(right && flags & !abi::SEND_USEFILTER == 0) {
            return Err(E_INVALID_CALL);
        }
        if right {
            all.push(new);
        }
    }
    Ok(all)
}

/// The rate a voice's sends want, if it has any.
pub fn send_rate(sends: &[Sent]) -> Option<u32> {
    sends.first().map(|s| s.target().rate)
}
