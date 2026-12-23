//! The graph, what a program does to it, and its passes.

use crate::queue::Happened;
use crate::resample::Resampler;
use crate::voice::{self, Body, Change, Gains, Link, Mix, Play, Send, Source};
use crate::{Buffer, Effects, Error, Event, Filter, Format, QUANTUM, RATES, RATIOS, Route, Set, Voice};
use crate::{filter, mix};
use alloc::vec::Vec;
use opos_audio::Sample;

/// The operation set nothing can be put into (XAUDIO2_INVALID_OPSET).
const NO_SET: u32 = u32::MAX;
/// Frames a source reads at once: a high ratio wants thousands for one.
const READ: usize = 4096;

pub struct Engine {
    /// A pass lasts so many seconds: numerator and denominator.
    quantum: (u32, u32),
    /// The number the next voice gets.
    next: u32,
    /// The newest first, as they run.
    sources: Vec<Source>,
    /// By stage, the newest first in each, then the master.
    mixes: Vec<Mix>,
    /// What waits for `commit`, in the order it was asked for.
    pending: Vec<(u32, Voice, Change)>,
    /// What acts at the start of the next pass.
    ready: Vec<(Voice, Change)>,
    /// Passes are being made, so settings wait for the next.
    started: bool,
    /// Inside `run`.
    running: bool,
    room: Room,
}

/// A voice's effects and the samples they are to work on, taken out of the
/// engine: whoever owns it can let others at it while they run.
pub struct Aside {
    voice: Voice,
    effects: Vec<Link>,
    on: Vec<bool>,
    frames: usize,
    channels: usize,
    sound: bool,
    done: bool,
    now: Vec<f32>,
    next: Vec<f32>,
}

impl Aside {
    pub fn voice(&self) -> Voice {
        self.voice
    }

    /// Runs the effects, once.
    pub fn run(&mut self) {
        if core::mem::replace(&mut self.done, true) {
            return;
        }
        if !self.sound {
            self.now[..self.frames * self.channels].fill(0.0);
        }
        for (link, on) in self.effects.iter_mut().zip(&self.on) {
            let (from, into) = link.channels;
            let (input, out) = (&self.now[..self.frames * from], &mut self.next[..self.frames * into]);
            self.sound = link.effect.run(input, self.sound, out, *on);
            core::mem::swap(&mut self.now, &mut self.next);
        }
    }
}

/// A voice's effects, taken out of the engine while one of them is given its
/// parameters.
pub struct Told {
    effects: Vec<Link>,
    index: usize,
    bytes: Vec<u8>,
    done: bool,
}

impl Told {
    /// Gives them, once.
    pub fn run(&mut self) {
        if !core::mem::replace(&mut self.done, true) {
            self.effects[self.index].effect.parameters(&self.bytes);
        }
    }
}

/// Buffers for the samples of one voice, big enough for every one there is.
#[derive(Default)]
struct Room {
    read: Vec<f32>,
    now: Vec<f32>,
    next: Vec<f32>,
    sent: Vec<f32>,
    filtered: Vec<f32>,
}

impl Default for Engine {
    fn default() -> Engine {
        Engine::new()
    }
}

impl Engine {
    pub fn new() -> Engine {
        Engine::with_quantum(1, QUANTUM as u32)
    }

    /// An engine whose passes last `numerator / denominator` seconds, at most
    /// one (XAUDIO2_1024_QUANTUM: 8, 375).
    pub fn with_quantum(numerator: u32, denominator: u32) -> Engine {
        let denominator = denominator.max(1);
        Engine {
            quantum: (numerator.clamp(1, denominator), denominator),
            next: 1,
            sources: Vec::new(),
            mixes: Vec::new(),
            pending: Vec::new(),
            ready: Vec::new(),
            started: false,
            running: false,
            room: Room::default(),
        }
    }

    // ---- Voices ----------------------------------------------------------

    /// The mastering voice, of which there is one. `rate` is rounded to a
    /// whole number of frames a pass, as a submix's is.
    pub fn master(&mut self, channels: u32, rate: u32, effects: Effects) -> Result<Voice, Error> {
        if self.running {
            return Err(Error::Busy);
        }
        if self.the_master().is_some() {
            return Err(Error::Master);
        }
        self.add_mix(channels, rate, None, 0, None, effects)
    }

    /// A submix voice, which sends to `routes` (None: to the master). Voices
    /// of a lower stage may send to it.
    pub fn submix(
        &mut self,
        channels: u32,
        rate: u32,
        stage: u32,
        flags: u32,
        routes: Option<&[Route]>,
        effects: Effects,
    ) -> Result<Voice, Error> {
        self.the_master().ok_or(Error::Master)?;
        self.add_mix(channels, rate, Some(stage), flags, routes, effects)
    }

    /// A source voice, stopped and with an empty queue, which sends to
    /// `routes` (None: to the master).
    pub fn source(
        &mut self,
        format: &Format,
        flags: u32,
        max_ratio: f32,
        routes: Option<&[Route]>,
        effects: Effects,
    ) -> Result<Voice, Error> {
        self.the_master().ok_or(Error::Master)?;
        let mut source = Source::new(Voice(self.next), format, flags, max_ratio, effects)?;
        let (sends, rate) = self.sends(&source.body, None, routes)?;
        if let Some(rate) = rate {
            if !source.converted && rate != source.rate {
                return Err(Error::Invalid);
            }
            source.out_rate = rate;
        }
        source.body.sends = sends;
        // Without routes the rate may be one that makes no whole pass.
        let frames = self.frames(source.out_rate);
        source.body.lock(source.out_rate, frames);
        self.sources.insert(0, source);
        Ok(self.made())
    }

    fn add_mix(
        &mut self,
        channels: u32,
        rate: u32,
        stage: Option<u32>,
        flags: u32,
        routes: Option<&[Route]>,
        effects: Effects,
    ) -> Result<Voice, Error> {
        if !RATES.contains(&rate) {
            return Err(Error::Invalid);
        }
        let rate = self.round(rate);
        let mut mix = Mix::new(Voice(self.next), channels, rate, self.frames(rate), stage, flags, effects)?;
        if stage.is_some() {
            let (sends, out_rate) = self.sends(&mix.body, stage, routes)?;
            mix.body.sends = sends;
            mix.out_rate = out_rate.unwrap_or(rate);
            mix.resampler.set(rate, mix.out_rate, 1.0);
        }
        mix.fresh = self.running;
        self.add_first(mix);
        Ok(self.made())
    }

    /// The voice just added.
    fn made(&mut self) -> Voice {
        let voice = Voice(self.next);
        self.next += 1;
        self.make_room(voice);
        voice
    }

    /// Before the others of its stage; the master after all.
    fn add_first(&mut self, mix: Mix) {
        let before = |other: &Mix| match (other.stage, mix.stage) {
            (Some(other), Some(stage)) => other < stage,
            (other, _) => other.is_some(),
        };
        self.mixes.insert(self.mixes.partition_point(before), mix);
    }

    /// Ends a voice at once, without events for what it had queued. Gives its
    /// effects back.
    pub fn destroy(&mut self, voice: Voice) -> Result<Effects, Error> {
        if self.running {
            return Err(Error::Busy);
        }
        self.body(voice)?;
        let bodies = self.sources.iter().map(|s| &s.body).chain(self.mixes.iter().map(|m| &m.body));
        if bodies.flat_map(|body| &body.sends).any(|send| send.to == voice) {
            return Err(Error::InUse);
        }
        let effects = self.body_mut(voice)?.effects.take();
        self.sources.retain(|source| source.body.id != voice);
        self.mixes.retain(|mix| mix.body.id != voice);
        self.pending.retain(|waiting| waiting.1 != voice);
        self.ready.retain(|waiting| waiting.0 != voice);
        Ok(voice::bare(effects))
    }

    /// Gives a voice other effects and gives those before back. If they make
    /// another number of channels, which 2.7 allows and later ones refuse,
    /// channel volumes, matrices and the routes' filters are as at first.
    pub fn effects(&mut self, voice: Voice, effects: Effects) -> Result<Effects, Error> {
        if self.running {
            return Err(Error::Busy);
        }
        let rate = match self.source_index(voice) {
            Some(i) => self.sources[i].out_rate,
            None => self.mixes[self.mix_index(voice).ok_or(Error::NoVoice)?].rate,
        };
        let frames = self.frames(rate);
        let channels = self.body(voice)?.out();
        let old = self.body_mut(voice)?.swap(effects, rate, frames)?;
        if self.body(voice)?.out() != channels {
            let routes: Vec<Route> = self.body(voice)?.sends.iter().map(|send| Route { to: send.to, filter: send.filter.is_some() }).collect();
            let sends = self.sends(self.body(voice)?, self.stage(voice), Some(&routes))?.0;
            self.body_mut(voice)?.sends = sends;
        }
        // What waited for the old ones has nobody to go to.
        self.forget(voice, |change| matches!(change, Change::Effect { .. } | Change::Parameters { .. }));
        self.make_room(voice);
        // A submix's converter starts again, and if it has no filter it is the
        // first of its stage now, as if it were new.
        if let Some(i) = self.mix_index(voice) {
            let mix = &mut self.mixes[i];
            mix.resampler = Resampler::new(mix.body.out(), Sample::F32);
            mix.resampler.set(mix.rate, mix.out_rate, 1.0);
            if mix.body.filter.is_none() {
                let mix = self.mixes.remove(i);
                self.add_first(mix);
            }
        }
        Ok(old)
    }

    /// A source's buffers have another rate from the next pass on. Its queue
    /// must be empty, but for 2.7 (`queued`), where it is for those too.
    pub fn source_rate(&mut self, voice: Voice, rate: u32, queued: bool) -> Result<(), Error> {
        let source = self.source_mut(voice)?;
        if !source.pitched || !RATES.contains(&rate) || !queued && source.queue.state().1 > 0 {
            return Err(Error::Invalid);
        }
        source.rate = rate;
        Ok(())
    }

    // ---- Settings --------------------------------------------------------

    /// Passes will be made from now on (StartEngine), so settings wait for
    /// them. Until then, and after `stop`, they act at once.
    pub fn start(&mut self) {
        self.started = true;
    }

    /// No more passes for now (StopEngine): what waited for the next acts here.
    pub fn stop(&mut self, event: &mut dyn FnMut(&mut Engine, Event)) {
        if !self.running {
            self.started = false;
            self.settle(event);
        }
    }

    /// Changes `voice` with the next pass (`operation` 0) or after
    /// `commit(operation)`. What is wrong with it is said here in both cases.
    pub fn set(&mut self, voice: Voice, what: Set, operation: u32) -> Result<(), Error> {
        if operation == NO_SET {
            return Err(Error::Invalid);
        }
        if let Set::Outputs(routes) = what {
            return self.outputs(voice, routes);
        }
        let change = self.check(voice, &what)?;
        if operation != 0 {
            self.pending.push((operation, voice, change));
            return Ok(());
        }
        let now = match what {
            Set::Matrix { .. } | Set::Filter(_) | Set::OutputFilter(..) => true,
            Set::Ratio(_) | Set::Effect { .. } | Set::Parameters { .. } | Set::ExitLoop => self.running,
            _ => false,
        };
        self.accept(voice, change, now);
        Ok(())
    }

    /// Does what was asked for with `operation` (0: with any), all of it
    /// before the next pass.
    pub fn commit(&mut self, operation: u32) {
        for (set, voice, change) in core::mem::take(&mut self.pending) {
            if operation == 0 || set == operation {
                self.accept(voice, change, false);
            } else {
                self.pending.push((set, voice, change));
            }
        }
    }

    /// Lets `change` act: now, or at the start of the next pass.
    fn accept(&mut self, voice: Voice, change: Change, now: bool) {
        if now || !(self.started || self.running) {
            self.apply(voice, change);
        } else {
            self.ready.push((voice, change));
        }
    }

    /// The change `what` asks for, if it can be made. What the program will be
    /// told of its gains is noted here.
    fn check(&mut self, voice: Voice, what: &Set) -> Result<Change, Error> {
        if let Set::Ratio(_) | Set::Start | Set::Stop { .. } | Set::ExitLoop = what {
            let source = self.source_mut(voice)?;
            return Ok(match *what {
                Set::Ratio(_) if !source.pitched => return Err(Error::WrongVoice),
                // NaN stays NaN, and so does all that is played from then on.
                Set::Ratio(ratio) => Change::Ratio(ratio.clamp(*RATIOS.start(), source.max_ratio)),
                Set::Start => Change::Start,
                Set::Stop { tails } => Change::Stop { tails },
                _ => Change::ExitLoop,
            });
        }
        match *what {
            Set::Volume(_) | Set::Channels(_) | Set::Matrix { .. } => return self.gains(voice, what),
            _ => {}
        }
        let body = self.body_mut(voice)?;
        let index = |index: u32| Some(index as usize).filter(|i| *i < body.on.len()).ok_or(Error::Invalid);
        Ok(match *what {
            Set::Effect { index: i, on } => Change::Effect { index: index(i)?, on },
            Set::Parameters { index: i, bytes } => Change::Parameters { index: index(i)?, bytes: bytes.to_vec() },
            Set::Filter(filter) => {
                body.filter.as_ref().ok_or(Error::WrongVoice)?;
                Change::Filter(voice::filter(filter)?)
            }
            Set::OutputFilter(to, filter) => {
                let send = body.send(Some(to)).ok_or(Error::Invalid)?;
                send.filter.as_ref().ok_or(Error::WrongVoice)?;
                Change::OutputFilter(to, voice::filter(filter)?)
            }
            _ => return Err(Error::WrongVoice),
        })
    }

    /// Takes a matrix, a volume or channel volumes, and says what the gains of
    /// each route they are for come to with all else that was set, be it in
    /// force yet or not. As on Windows, that is what acts later, even if the
    /// rest has changed by then: a volume set just before a matrix undoes it.
    fn gains(&mut self, voice: Voice, what: &Set) -> Result<Change, Error> {
        let master = self.the_master() == Some(voice);
        let body = self.body_mut(voice)?;
        let before = body.factors();
        // The routes that change: one, or all to the voice, or all from it.
        let mut only = None;
        let mut to_it = false;
        let same = match *what {
            Set::Volume(volume) => {
                let old = core::mem::replace(&mut body.volume, voice::volume(volume)?);
                to_it = !body.source;
                if to_it { old == volume } else { before == body.factors() }
            }
            Set::Channels(levels) if !master && levels.len() == body.out() => {
                body.levels.copy_from_slice(levels);
                before == body.factors()
            }
            Set::Matrix { to, from, into, gains } => {
                let out = body.out();
                let send = body.send(to).ok_or(Error::Invalid)?;
                if from as usize != out || into as usize > send.into {
                    return Err(Error::Invalid);
                }
                // Fewer channels than `to` has: the others keep their gains.
                let gains = gains.get(..out * into as usize).ok_or(Error::Invalid)?;
                let same = send.matrix[..gains.len()] == *gains;
                send.matrix[..gains.len()].copy_from_slice(gains);
                only = Some(send.to);
                same
            }
            _ => return Err(Error::Invalid),
        };
        let mut all = Vec::new();
        // What changes nothing does not even undo what waits.
        let senders = self.sources.iter().map(|source| &source.body).chain(self.mixes.iter().map(|mix| &mix.body));
        for body in senders.filter(|body| !same && (to_it || body.id == voice)) {
            for send in &body.sends {
                if if to_it { send.to == voice } else { only.is_none_or(|to| to == send.to) } {
                    all.push(Gains { from: body.id, to: send.to, gains: self.combined(body, send) });
                }
            }
        }
        Ok(Change::Gains(all))
    }

    /// A route's gains, multiplied in Windows's order, which the last bit of a
    /// sample shows.
    fn combined(&self, body: &Body, send: &Send) -> Vec<f32> {
        let after = self.body(send.to).map_or(1.0, |to| to.volume);
        let factors = body.factors();
        let row = |row: &[f32]| row.iter().zip(&factors).map(|(gain, factor)| gain * factor * after).collect::<Vec<f32>>();
        send.matrix.chunks_exact(factors.len()).flat_map(row).collect()
    }

    /// Drops what waits for `voice` and has lost its aim, and gains for its
    /// routes, which are others now.
    fn forget(&mut self, voice: Voice, lost: impl Fn(&Change) -> bool) {
        let keep = |of: Voice, change: &mut Change| {
            if let Change::Gains(all) = change {
                all.retain(|gains| gains.from != voice);
            }
            of != voice || !lost(change)
        };
        self.pending.retain_mut(|(_, of, change)| keep(*of, change));
        self.ready.retain_mut(|(of, change)| keep(*of, change));
    }

    fn apply(&mut self, voice: Voice, change: Change) {
        if let Change::Gains(all) = change {
            for Gains { from, to, gains } in all {
                if let Some(send) = self.body_mut(from).ok().and_then(|body| body.send(Some(to))) {
                    send.gains = gains;
                }
            }
            return;
        }
        if let Some(i) = self.source_index(voice) {
            let source = &mut self.sources[i];
            match change {
                Change::Ratio(ratio) => return source.ratio = ratio,
                Change::Start => return source.play = Play::Started,
                Change::Stop { tails: true } if source.play != Play::Stopped => return source.play = Play::Tails,
                Change::Stop { .. } => return source.play = Play::Stopped,
                Change::ExitLoop => return source.queue.exit_loop(),
                Change::Take => return source.queue.take(),
                Change::EndOfStream => return source.queue.end_of_stream(),
                _ => {}
            }
        }
        let Ok(body) = self.body_mut(voice) else { return };
        match change {
            Change::Filter(filter) => body.filter.iter_mut().for_each(|state| state.set(filter)),
            Change::OutputFilter(to, filter) => {
                body.send(Some(to)).and_then(|send| send.filter.as_mut()).into_iter().for_each(|state| state.set(filter));
            }
            Change::Effect { index, on } => body.on[index] = on,
            Change::Parameters { index, bytes } => body.parameters(index, bytes),
            _ => {}
        }
    }

    // ---- Routes ----------------------------------------------------------

    /// Sends for `routes`, with the gains and filters a route begins with, and
    /// the rate they all have. `stage`: that of a submix.
    fn sends(&self, body: &Body, stage: Option<u32>, routes: Option<&[Route]>) -> Result<(Vec<Send>, Option<u32>), Error> {
        let master = self.the_master().map(|to| Route { to, filter: false });
        let routes = routes.unwrap_or(master.as_slice());
        let mut sends: Vec<Send> = Vec::with_capacity(routes.len());
        let mut rate = None;
        for route in routes {
            let to = &self.mixes[self.mix_index(route.to).ok_or(Error::NoVoice)?];
            let later = match (stage, to.stage) {
                (Some(own), Some(other)) => own < other,
                _ => true,
            };
            let twice = sends.iter().any(|send| send.to == route.to);
            if !later || twice || rate.is_some_and(|rate| rate != to.rate) {
                return Err(Error::Invalid);
            }
            rate = Some(to.rate);
            let into = to.body.channels;
            let filter = route.filter.then(|| filter::State::new(body.out()));
            let mut send = Send { to: route.to, into, matrix: body.default_gains(into), gains: Vec::new(), heard: Vec::new(), filter };
            send.gains = self.combined(body, &send);
            sends.push(send);
        }
        Ok((sends, rate))
    }

    fn outputs(&mut self, voice: Voice, routes: &[Route]) -> Result<(), Error> {
        if self.running {
            return Err(Error::Busy);
        }
        if let Some(i) = self.source_index(voice) {
            let source = &self.sources[i];
            let (sends, rate) = self.sends(&source.body, None, Some(routes))?;
            let rate = rate.unwrap_or(source.out_rate);
            if !source.converted && rate != source.rate {
                return Err(Error::Invalid);
            }
            let frames = self.frames(rate);
            let source = &mut self.sources[i];
            source.body.sends = sends;
            if rate != source.out_rate {
                // All that works at the new rate is new, the filter's settings
                // too.
                source.out_rate = rate;
                let channels = source.body.channels;
                source.body.filter.iter_mut().for_each(|state| *state = filter::State::new(channels));
                source.resampler = Resampler::new(source.body.channels, source.sample);
                source.body.lock(rate, frames);
            }
        } else {
            let i = self.mix_index(voice).ok_or(Error::NoVoice)?;
            let stage = self.mixes[i].stage.ok_or(Error::WrongVoice)?;
            let (sends, rate) = self.sends(&self.mixes[i].body, Some(stage), Some(routes))?;
            let mix = &mut self.mixes[i];
            mix.body.sends = sends;
            if let Some(rate) = rate.filter(|rate| *rate != mix.out_rate) {
                mix.out_rate = rate;
                mix.resampler = Resampler::new(mix.body.out(), Sample::F32);
                mix.resampler.set(mix.rate, rate, 1.0);
            }
        }
        self.forget(voice, |change| matches!(change, Change::OutputFilter(..)));
        self.make_room(voice);
        Ok(())
    }

    // ---- Buffers ---------------------------------------------------------

    /// Queues `buffer` on a source voice. From inside a pass it plays in that
    /// pass if the voice gets to it.
    pub fn submit(&mut self, voice: Voice, buffer: Buffer) -> Result<(), Error> {
        let wait = self.started && !self.running;
        self.source_mut(voice)?.queue.submit(buffer, wait)?;
        if wait {
            self.ready.push((voice, Change::Take));
        }
        Ok(())
    }

    /// Empties a source voice's queue, but for the buffer a started voice is
    /// playing. The program is told of the buffers' ends by the next pass, or
    /// here if the engine is stopped.
    pub fn flush(&mut self, voice: Voice, event: &mut dyn FnMut(&mut Engine, Event)) -> Result<(), Error> {
        let started = self.will_play(voice)?;
        if self.started || self.running {
            self.ready.push((voice, Change::Flush { started }));
        } else {
            self.empty(voice, started, event);
        }
        Ok(())
    }

    fn empty(&mut self, voice: Voice, started: bool, event: &mut dyn FnMut(&mut Engine, Event)) {
        while let Some(context) = self.source_index(voice).and_then(|i| self.sources[i].queue.flush(started)) {
            event(self, Event::BufferEnd(voice, context));
        }
        if let Some(i) = self.source_index(voice).filter(|_| !started) {
            self.sources[i].resampler.reset();
        }
    }

    /// The stream ends with the last buffer queued (Discontinuity).
    pub fn end_of_stream(&mut self, voice: Voice) -> Result<(), Error> {
        self.source_mut(voice)?;
        self.accept(voice, Change::EndOfStream, false);
        Ok(())
    }

    /// Whether a source will be started once what is asked for has acted.
    fn will_play(&mut self, voice: Voice) -> Result<bool, Error> {
        let now = self.source_mut(voice)?.play == Play::Started;
        let last = self.ready.iter().rev().filter(|waiting| waiting.0 == voice).find_map(|(_, change)| match change {
            Change::Start => Some(true),
            Change::Stop { .. } => Some(false),
            _ => None,
        });
        Ok(last.unwrap_or(now))
    }

    // ---- Questions -------------------------------------------------------

    /// What is current (its context, 0: nothing), how many buffers are queued
    /// with it, samples played since the stream began. None: not a source
    /// voice.
    pub fn state(&self, voice: Voice) -> Option<(usize, u32, u64)> {
        Some(self.sources[self.source_index(voice)?].queue.state())
    }

    /// Whether a source voice takes part in the passes: it was started, or
    /// stopped with its effects going on.
    pub fn running(&self, voice: Voice) -> bool {
        self.source_index(voice).is_some_and(|i| self.sources[i].play != Play::Stopped)
    }

    /// The channels and the rate of what comes in.
    pub fn details(&self, voice: Voice) -> Option<(u32, u32)> {
        let rate = match self.source_index(voice) {
            Some(i) => self.sources[i].rate,
            None => self.mixes[self.mix_index(voice)?].rate,
        };
        Some((self.body(voice).ok()?.channels as u32, rate))
    }

    /// Channels after the effects, which channel volumes and matrices have.
    pub fn out_channels(&self, voice: Voice) -> Option<u32> {
        Some(self.body(voice).ok()?.out() as u32)
    }

    /// The volume last set, in an operation set too, as Windows says it.
    pub fn volume(&self, voice: Voice) -> f32 {
        self.body(voice).map_or(1.0, |body| body.volume)
    }

    /// The channel volumes last set; whether `out` has their number.
    pub fn channel_volumes(&self, voice: Voice, out: &mut [f32]) -> bool {
        let Ok(body) = self.body(voice) else { return false };
        let fits = out.len() == body.out() && self.the_master() != Some(voice);
        if fits {
            out.copy_from_slice(&body.levels);
        }
        fits
    }

    /// The matrix last set for the route to `to` (None: the only one);
    /// whether there is that route and `out` has its size.
    pub fn matrix(&self, voice: Voice, to: Option<Voice>, out: &mut [f32]) -> bool {
        let Some(send) = self.route(voice, to).filter(|send| send.matrix.len() == out.len()) else { return false };
        out.copy_from_slice(&send.matrix);
        true
    }

    /// The voices `voice` sends to.
    pub fn outputs_of(&self, voice: Voice) -> impl Iterator<Item = Voice> + '_ {
        self.body(voice).into_iter().flat_map(|body| &body.sends).map(|send| send.to)
    }

    /// The ratio in force. None: not a source voice whose ratio can change.
    pub fn ratio(&self, voice: Voice) -> Option<f32> {
        let source = &self.sources[self.source_index(voice)?];
        source.pitched.then_some(source.ratio)
    }

    /// The filter in force. None: the voice has none.
    pub fn filter(&self, voice: Voice) -> Option<Filter> {
        Some(self.body(voice).ok()?.filter.as_ref()?.get())
    }

    /// The filter in force on the route to `to` (None: the only one).
    pub fn output_filter(&self, voice: Voice, to: Option<Voice>) -> Option<Filter> {
        Some(self.route(voice, to)?.filter.as_ref()?.get())
    }

    /// Whether an effect is enabled. None: there is no such effect.
    pub fn effect_on(&self, voice: Voice, index: u32) -> Option<bool> {
        self.body(voice).ok()?.on.get(index as usize).copied()
    }

    /// What an effect says of its parameters (GetEffectParameters). Busy: it
    /// runs just now.
    pub fn parameters(&self, voice: Voice, index: u32, out: &mut [u8]) -> Result<(), Error> {
        let effects = self.body(voice)?.effects.as_ref().ok_or(Error::Busy)?;
        effects.get(index as usize).ok_or(Error::Invalid)?.effect.read(out);
        Ok(())
    }

    fn route(&self, voice: Voice, to: Option<Voice>) -> Option<&Send> {
        let sends = &self.body(voice).ok()?.sends;
        match to {
            Some(to) => sends.iter().find(|send| send.to == to),
            None => sends.first().filter(|_| sends.len() == 1),
        }
    }

    // ---- Finding ---------------------------------------------------------

    fn the_master(&self) -> Option<Voice> {
        self.mixes.last().filter(|mix| mix.stage.is_none()).map(|mix| mix.body.id)
    }

    fn source_index(&self, voice: Voice) -> Option<usize> {
        // Sorted, as the newest is first.
        self.sources.binary_search_by(|source| voice.0.cmp(&source.body.id.0)).ok()
    }

    fn mix_index(&self, voice: Voice) -> Option<usize> {
        self.mixes.iter().position(|mix| mix.body.id == voice)
    }

    /// The stage of a submix.
    fn stage(&self, voice: Voice) -> Option<u32> {
        self.mixes[self.mix_index(voice)?].stage
    }

    fn source_mut(&mut self, voice: Voice) -> Result<&mut Source, Error> {
        match self.source_index(voice) {
            Some(i) => Ok(&mut self.sources[i]),
            None if self.mix_index(voice).is_some() => Err(Error::WrongVoice),
            None => Err(Error::NoVoice),
        }
    }

    fn body(&self, voice: Voice) -> Result<&Body, Error> {
        match self.source_index(voice) {
            Some(i) => Ok(&self.sources[i].body),
            None => self.mix_index(voice).map(|i| &self.mixes[i].body).ok_or(Error::NoVoice),
        }
    }

    fn body_mut(&mut self, voice: Voice) -> Result<&mut Body, Error> {
        match self.source_index(voice) {
            Some(i) => Ok(&mut self.sources[i].body),
            None => self.mix_index(voice).map(|i| &mut self.mixes[i].body).ok_or(Error::NoVoice),
        }
    }

    // ---- Sizes -----------------------------------------------------------

    /// Frames of a pass.
    fn frames(&self, rate: u32) -> usize {
        (u64::from(rate) * u64::from(self.quantum.0) / u64::from(self.quantum.1)) as usize
    }

    /// The next rate with whole frames a pass: upwards to 32,000 Hz, downwards
    /// above that, as on Windows.
    fn round(&self, rate: u32) -> u32 {
        let (mut a, mut b) = self.quantum;
        while b > 0 {
            (a, b) = (b, a % b);
        }
        let unit = self.quantum.1 / a;
        if rate <= 32_000 { rate.next_multiple_of(unit) } else { rate / unit * unit }
    }

    fn make_room(&mut self, voice: Voice) {
        let (body, rate, out_rate) = if let Some(i) = self.source_index(voice) {
            let source = &self.sources[i];
            (&source.body, source.out_rate, source.out_rate)
        } else if let Some(i) = self.mix_index(voice) {
            let mix = &self.mixes[i];
            (&mix.body, mix.rate, mix.out_rate)
        } else {
            return;
        };
        let frames = self.frames(rate).max(self.frames(out_rate));
        self.room.fit(body.widest(), frames);
    }

    // ---- A pass ----------------------------------------------------------

    /// One pass: the master's frames for its time, into `out`.
    /// The program is told of what happens in it, and may do to the engine
    /// what it is given there: all but destroy voices, change their routes or
    /// effects, or make another pass.
    pub fn run(&mut self, out: &mut [f32], event: &mut dyn FnMut(&mut Engine, Event)) {
        out.fill(0.0);
        if self.running {
            return;
        }
        self.running = true;
        // What the program does to the engine cannot get at the buffers.
        let mut room = core::mem::take(&mut self.room);
        event(self, Event::PassStart);
        self.settle(event);
        // The voices made until here are in this pass like all the others.
        room.grow(&self.room);
        self.mixes.iter_mut().for_each(|mix| mix.fresh = false);

        // By number, as a callback may add voices before the one that plays.
        let mut last = u32::MAX;
        while let Some(i) = self.sources.iter().position(|source| source.body.id.0 < last) {
            last = self.sources[i].body.id.0;
            if self.sources[i].play != Play::Stopped {
                self.play(Voice(last), &mut room, event);
            }
        }
        let mut i = 0;
        while let Some(mix) = self.mixes.get(i) {
            let (voice, fresh) = (mix.body.id, mix.fresh);
            if !fresh {
                self.mix(voice, &mut room, out, event);
            }
            // Its place is another one if voices were made meanwhile.
            i = self.mix_index(voice).map_or(i, |i| i + 1);
        }
        self.mixes.iter_mut().for_each(|mix| mix.fresh = false);

        // Voices made in the pass may have asked for more.
        room.grow(&self.room);
        self.room = room;
        event(self, Event::PassEnd);
        self.running = false;
    }

    /// Does what waited for the start of a pass.
    fn settle(&mut self, event: &mut dyn FnMut(&mut Engine, Event)) {
        for (voice, change) in core::mem::take(&mut self.ready) {
            match change {
                Change::Flush { started } => self.empty(voice, started, event),
                Change::Parameters { index, bytes } => self.tell(voice, index, bytes, event),
                change => self.apply(voice, change),
            }
        }
    }

    /// Gives an effect its parameters, and the engine to others meanwhile.
    fn tell(&mut self, voice: Voice, index: usize, bytes: Vec<u8>, event: &mut dyn FnMut(&mut Engine, Event)) {
        let Some(effects) = self.body_mut(voice).ok().and_then(|body| body.effects.take()) else { return };
        let mut told = Told { effects, index, bytes, done: false };
        event(self, Event::Parameters(&mut told));
        told.run();
        let mut late = Vec::new();
        if let Ok(body) = self.body_mut(voice) {
            body.effects = Some(told.effects);
            late = core::mem::take(&mut body.late);
        }
        // An effect that asks for new ones each time gets them pass by pass.
        for (index, bytes) in late {
            self.accept(voice, Change::Parameters { index, bytes }, false);
        }
    }

    /// A source's part of the pass.
    fn play(&mut self, voice: Voice, room: &mut Room, event: &mut dyn FnMut(&mut Engine, Event)) {
        let Some(i) = self.source_index(voice) else { return };
        let frames = self.frames(self.sources[i].out_rate);
        let source = &mut self.sources[i];
        let channels = source.body.channels;
        let mut sound = false;
        if source.play == Play::Started {
            // A ratio set from here on is for the next pass.
            source.resampler.set(source.rate, source.out_rate, source.ratio);
            let need = if source.pitched {
                source.resampler.begin(frames)
            } else {
                source.resampler.begin_whole(frames)
            };
            let need = u32::try_from(need).unwrap_or(u32::MAX);
            let missing = need - source.queue.left(need);
            let bytes = missing.saturating_mul(source.queue.frame_bytes() as u32);
            event(self, Event::VoicePassStart(voice, bytes));
            sound = self.read(voice, frames, room, event);
            // A slow voice has passes that take no frame: they are sound as
            // long as something is queued.
            sound |= need == 0 && self.source_index(voice).is_some_and(|i| self.sources[i].queue.left(1) > 0);
        }
        event(self, Event::VoicePassEnd(voice));

        let Some(i) = self.source_index(voice) else { return };
        let source = &mut self.sources[i];
        if !sound {
            // With nothing to play the sound has ended: the next begins anew.
            source.resampler.reset();
        }
        sound = refine(&mut source.body.filter, sound, &mut room.now[..frames * channels]);
        sound = self.process(voice, frames, sound, room, event);
        let Some(i) = self.source_index(voice) else { return };
        let source = &mut self.sources[i];
        let samples = &room.now[..frames * source.body.out()];
        deliver(&mut source.body, sound.then_some(samples), source.out_rate, &mut self.mixes, &mut room.filtered);
    }

    /// Fills `room.now` with what the queue has, at the rate it is needed.
    /// Whether that is sound.
    fn read(&mut self, voice: Voice, frames: usize, room: &mut Room, event: &mut dyn FnMut(&mut Engine, Event)) -> bool {
        let (mut done, mut some) = (0, false);
        while done < frames {
            let Some(i) = self.source_index(voice) else { return some };
            let source = &self.sources[i];
            let channels = source.body.channels;
            // As many frames as few enough are needed for, but at least one.
            let mut block = frames - done;
            while block > 1 && source.resampler.need(block) > READ {
                block /= 2;
            }
            let need = source.resampler.need(block) * channels;
            if room.read.len() < need + channels {
                room.read.resize(need + channels, 0.0);
            }
            let mut got = 0;
            loop {
                let Some(i) = self.source_index(voice) else { return some };
                let (more, happened) = self.sources[i].queue.read(&mut room.read[got..need]);
                got += more * channels;
                let Some(happened) = happened else { break };
                event(self, match happened {
                    Happened::Start(context) => Event::BufferStart(voice, context),
                    Happened::End(context) => Event::BufferEnd(voice, context),
                    Happened::Loop(context) => Event::LoopEnd(voice, context),
                    Happened::Stream => Event::StreamEnd(voice),
                });
            }
            let Some(i) = self.source_index(voice) else { return some };
            some |= got > 0;
            let source = &mut self.sources[i];
            if !source.pitched && got == need && done + block == frames {
                // The last line may lead on to a frame of the next pass.
                source.queue.peek(&mut room.read[got..got + channels]);
                got += channels;
            }
            source.resampler.run(&room.read[..got], &mut room.now[done * channels..(done + block) * channels]);
            done += block;
        }
        some
    }

    /// Runs a voice's effects on `room.now` and leaves there what they made.
    /// Whether that is sound.
    fn process(&mut self, voice: Voice, frames: usize, sound: bool, room: &mut Room, event: &mut dyn FnMut(&mut Engine, Event)) -> bool {
        let Ok(body) = self.body_mut(voice) else { return false };
        let Some(effects) = body.effects.take_if(|effects| !effects.is_empty()) else { return sound };
        let (channels, on) = (body.channels, body.on.clone());
        let (now, next) = (core::mem::take(&mut room.now), core::mem::take(&mut room.next));
        let mut aside = Aside { voice, effects, on, frames, channels, sound, done: false, now, next };
        event(self, Event::Effects(&mut aside));
        aside.run();
        (room.now, room.next) = (aside.now, aside.next);
        let mut late = Vec::new();
        if let Ok(body) = self.body_mut(voice) {
            body.effects = Some(aside.effects);
            late = core::mem::take(&mut body.late);
        }
        for (index, bytes) in late {
            self.tell(voice, index, bytes, event);
        }
        aside.sound
    }

    /// A submix's or the master's part of the pass.
    fn mix(&mut self, voice: Voice, room: &mut Room, out: &mut [f32], event: &mut dyn FnMut(&mut Engine, Event)) {
        let Some(i) = self.mix_index(voice) else { return };
        let mix = &mut self.mixes[i];
        let (rate, out_rate) = (mix.rate, mix.out_rate);
        let (frames, out_frames) = (self.frames(rate), self.frames(out_rate));
        let mix = &mut self.mixes[i];
        let mut sound = core::mem::take(&mut mix.sound);
        let input = frames * mix.body.channels;
        if sound {
            for (now, sum) in room.now.iter_mut().zip(&mix.input) {
                *now = filter::flush(*sum);
            }
        }
        sound = refine(&mut mix.body.filter, sound, &mut room.now[..input]);
        sound = self.process(voice, frames, sound, room, event);

        let Some(i) = self.mix_index(voice) else { return };
        // Voices send to later ones only.
        let (before, later) = self.mixes.split_at_mut(i + 1);
        let mix = &mut before[i];
        let channels = mix.body.out();
        let samples = &room.now[..frames * channels];
        if mix.stage.is_none() {
            if sound {
                let len = out.len().min(samples.len());
                out[..len].copy_from_slice(&samples[..len]);
            }
        } else if mix.out_rate == mix.rate {
            deliver(&mut mix.body, sound.then_some(samples), out_rate, later, &mut room.filtered);
        } else {
            let sent = &mut room.sent[..out_frames * channels];
            let samples = if sound { samples } else { &[] };
            let sound = mix.resampler.convert(samples, sent);
            deliver(&mut mix.body, sound.then_some(&*sent), out_rate, later, &mut room.filtered);
        }
    }
}

/// Runs a voice's filter on its input. A pass without sound ends what it
/// remembers. Whether there still is sound.
fn refine(filter: &mut Option<filter::State>, sound: bool, samples: &mut [f32]) -> bool {
    match filter {
        Some(filter) if sound => filter.run(samples),
        Some(filter) => {
            filter.clear();
            false
        }
        None => sound,
    }
}

/// Adds a voice's samples to the input of every voice it sends to. None is
/// silence, in which the routes' filters forget.
fn deliver(body: &mut Body, samples: Option<&[f32]>, rate: u32, mixes: &mut [Mix], filtered: &mut [f32]) {
    let from = body.out();
    for send in &mut body.sends {
        let Some(samples) = samples else {
            send.filter.iter_mut().for_each(filter::State::clear);
            send.heard.clear();
            continue;
        };
        let Some(to) = mixes.iter_mut().find(|mix| mix.body.id == send.to) else { continue };
        let samples = match &mut send.filter {
            None => samples,
            Some(filter) => {
                let own = &mut filtered[..samples.len()];
                own.copy_from_slice(samples);
                if !filter.run(own) {
                    continue;
                }
                own
            }
        };
        let (into, first, mut at) = (send.into, !to.sound, 0);
        if send.heard != send.gains {
            if !send.heard.is_empty() {
                at = mix::glide_frames(rate).min(samples.len() / from);
                mix::glide(&samples[..at * from], from, &send.heard, &send.gains, &mut to.input, into, first);
            }
            send.heard.clone_from(&send.gains);
        }
        mix::add(&samples[at * from..], from, &send.gains, &mut to.input[at * into..], into, first);
        to.sound = true;
    }
}

impl Room {
    /// Room for `frames` frames of up to `channels` channels.
    fn fit(&mut self, channels: usize, frames: usize) {
        let samples = channels * frames;
        for buffer in [&mut self.now, &mut self.next, &mut self.sent, &mut self.filtered] {
            if buffer.len() < samples {
                buffer.resize(samples, 0.0);
            }
        }
    }

    fn grow(&mut self, other: &Room) {
        self.fit(1, other.now.len());
    }
}
