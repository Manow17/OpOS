//! The voices, and what each of them can be told.

use crate::filter;
use crate::queue::Queue;
use crate::resample::Resampler;
use crate::{Effect, Effects, Error, Filter, Format, MAX_CHANNELS, RATES, RATIOS, Voice, levels};
use crate::{NO_PITCH, NO_RESAMPLING, USE_FILTER};
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use opos_audio::Sample;

/// XAUDIO2_MAX_VOLUME_LEVEL.
const LOUDEST: f32 = 16_777_216.0;
/// A flag Windows accepts and says nothing about.
const UNDOCUMENTED: u32 = 0x400;

/// An effect of a voice's chain.
pub(crate) struct Link {
    pub effect: Box<dyn Effect>,
    pub channels: (usize, usize),
}

/// A route: where a voice sends, and how.
pub(crate) struct Send {
    pub to: Voice,
    /// Channels of `to`.
    pub into: usize,
    /// As last set, in an operation set too.
    pub matrix: Vec<f32>,
    /// What the passes multiply by: the matrix, the channel volumes and both
    /// voices' volumes in one.
    pub gains: Vec<f32>,
    /// The gains of the last sound that went this way, none before the first.
    pub heard: Vec<f32>,
    pub filter: Option<filter::State>,
}

/// What all voices have.
pub(crate) struct Body {
    pub id: Voice,
    pub source: bool,
    /// Channels that come in; the effects may change their number.
    pub channels: usize,
    pub mask: u32,
    /// Both as last set, in an operation set too.
    pub volume: f32,
    pub levels: Vec<f32>,
    pub filter: Option<filter::State>,
    /// None while they run, as the owner of the engine has them then.
    pub effects: Option<Vec<Link>>,
    /// Which of them are enabled.
    pub on: Vec<bool>,
    /// Parameters for effects that run just now.
    pub late: Vec<(usize, Vec<u8>)>,
    pub sends: Vec<Send>,
}

impl Body {
    fn new(id: Voice, source: bool, channels: u32, mask: u32, filter: bool, effects: Effects) -> Result<Body, Error> {
        if !(1..=MAX_CHANNELS).contains(&channels) {
            return Err(Error::Invalid);
        }
        let channels = channels as usize;
        let effects = chain(channels, effects)?;
        let out = effects.last().map_or(channels, |link| link.channels.1);
        Ok(Body {
            id,
            source,
            channels,
            mask,
            volume: 1.0,
            levels: vec![1.0; out],
            filter: filter.then(|| filter::State::new(channels)),
            on: vec![true; effects.len()],
            effects: Some(effects),
            late: Vec::new(),
            sends: Vec::new(),
        })
    }

    /// Channels after the effects.
    pub fn out(&self) -> usize {
        self.levels.len()
    }

    /// What each channel is multiplied by on its way out. The volume of a
    /// submix or the master is not in it, but acts on what comes in.
    pub fn factors(&self) -> Vec<f32> {
        let volume = if self.source { self.volume } else { 1.0 };
        self.levels.iter().map(|level| level * volume).collect()
    }

    /// The most channels anywhere in the voice.
    pub fn widest(&self) -> usize {
        self.effects.iter().flatten().map(|link| link.channels.1).fold(self.channels, usize::max)
    }

    /// The route to `to`, or the only one there is.
    pub fn send(&mut self, to: Option<Voice>) -> Option<&mut Send> {
        match to {
            Some(to) => self.sends.iter_mut().find(|send| send.to == to),
            None => Some(&mut self.sends).filter(|sends| sends.len() == 1).and_then(|sends| sends.first_mut()),
        }
    }

    pub fn lock(&mut self, rate: u32, frames: usize) {
        for link in self.effects.iter_mut().flatten() {
            link.effect.lock(rate, frames as u32);
        }
    }

    /// Other effects, all enabled; gives back the old ones. If they make
    /// another number of channels, the channel volumes are 1 again.
    pub fn swap(&mut self, effects: Effects, rate: u32, frames: usize) -> Result<Effects, Error> {
        let mut effects = chain(self.channels, effects)?;
        effects.iter_mut().for_each(|link| link.effect.lock(rate, frames as u32));
        let out = effects.last().map_or(self.channels, |link| link.channels.1);
        if out != self.out() {
            self.levels = vec![1.0; out];
        }
        self.on = vec![true; effects.len()];
        // The routes begin anew too.
        for send in &mut self.sends {
            send.heard.clear();
            send.filter.iter_mut().for_each(filter::State::renew);
        }
        let old = self.effects.replace(effects);
        Ok(bare(old))
    }

    pub fn parameters(&mut self, index: usize, bytes: Vec<u8>) {
        match &mut self.effects {
            Some(effects) => effects[index].effect.parameters(&bytes),
            None => self.late.push((index, bytes)),
        }
    }

    /// The matrix a new route has.
    pub fn default_gains(&self, into: usize) -> Vec<f32> {
        // The mask is of the channels that come in.
        let mask = if self.out() == self.channels { self.mask } else { 0 };
        levels::default(self.out(), mask, into)
    }
}

pub(crate) fn bare(effects: Option<Vec<Link>>) -> Effects {
    effects.into_iter().flatten().map(|link| link.effect).collect()
}

/// Each effect takes as many channels as the one before gives.
fn chain(channels: usize, effects: Effects) -> Result<Vec<Link>, Error> {
    let mut have = channels;
    let link = |effect: Box<dyn Effect>| {
        let (from, into) = effect.channels();
        if from as usize != have || !(1..=MAX_CHANNELS).contains(&into) {
            return Err(Error::Invalid);
        }
        have = into as usize;
        Ok(Link { effect, channels: (from as usize, have) })
    };
    effects.into_iter().map(link).collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Play {
    Stopped,
    Started,
    /// No more buffers are read, but the effects go on, on silence.
    Tails,
}

pub(crate) struct Source {
    pub body: Body,
    pub rate: u32,
    pub sample: Sample,
    /// The rate of the voices it sends to, which its effects run at; its own
    /// until it has sent to one.
    pub out_rate: u32,
    pub ratio: f32,
    pub max_ratio: f32,
    /// The ratio can change; without that it is 1 for good.
    pub pitched: bool,
    /// It takes the rate of any voice it sends to.
    pub converted: bool,
    pub queue: Queue,
    pub resampler: Resampler,
    pub play: Play,
}

impl Source {
    pub fn new(id: Voice, format: &Format, flags: u32, max_ratio: f32, effects: Effects) -> Result<Source, Error> {
        let known = NO_PITCH | NO_RESAMPLING | USE_FILTER | UNDOCUMENTED;
        if flags & !known != 0 || !RATES.contains(&format.rate) || !RATIOS.contains(&max_ratio) {
            return Err(Error::Invalid);
        }
        // A speaker for each channel, or none named.
        if format.mask != 0 && format.mask.count_ones() != format.channels {
            return Err(Error::Invalid);
        }
        let body = Body::new(id, true, format.channels, format.mask, flags & USE_FILTER != 0, effects)?;
        Ok(Source {
            rate: format.rate,
            sample: format.sample,
            out_rate: format.rate,
            ratio: 1.0,
            max_ratio,
            pitched: flags & (NO_PITCH | NO_RESAMPLING) == 0,
            converted: flags & NO_RESAMPLING == 0,
            queue: Queue::new(format.channels, format.sample),
            resampler: Resampler::new(body.channels, format.sample),
            play: Play::Stopped,
            body,
        })
    }
}

/// A submix voice, or the master, which sends to nobody.
pub(crate) struct Mix {
    pub body: Body,
    pub rate: u32,
    /// None: the master, after all the others.
    pub stage: Option<u32>,
    /// What the voices before it sent in this pass.
    pub input: Vec<f32>,
    pub sound: bool,
    /// Made in this pass, from a callback: it begins with the next.
    pub fresh: bool,
    pub out_rate: u32,
    pub resampler: Resampler,
}

impl Mix {
    /// `rate` is rounded already, and a pass has `frames` frames of it.
    pub fn new(id: Voice, channels: u32, rate: u32, frames: usize, stage: Option<u32>, flags: u32, effects: Effects) -> Result<Mix, Error> {
        if flags & !(USE_FILTER | UNDOCUMENTED) != 0 {
            return Err(Error::Invalid);
        }
        let mut body = Body::new(id, false, channels, 0, flags & USE_FILTER != 0, effects)?;
        body.lock(rate, frames);
        Ok(Mix {
            rate,
            stage,
            input: vec![0.0; frames * body.channels],
            sound: false,
            fresh: false,
            out_rate: rate,
            resampler: Resampler::new(body.out(), Sample::F32),
            body,
        })
    }
}

/// Gains for the route between two voices.
pub(crate) struct Gains {
    pub from: Voice,
    pub to: Voice,
    pub gains: Vec<f32>,
}

/// A setting that was found to be right, for when its time comes.
pub(crate) enum Change {
    /// What a matrix, a volume or channel volumes came to when they were set.
    Gains(Vec<Gains>),
    Ratio(f32),
    Filter(Filter),
    OutputFilter(Voice, Filter),
    Effect { index: usize, on: bool },
    Parameters { index: usize, bytes: Vec<u8> },
    Start,
    Stop { tails: bool },
    ExitLoop,
    /// A buffer that was submitted between two passes.
    Take,
    /// The voice was started when it was asked for.
    Flush { started: bool },
    EndOfStream,
}

pub(crate) fn volume(volume: f32) -> Result<f32, Error> {
    // False for NaN too.
    if (-LOUDEST..=LOUDEST).contains(&volume) { Ok(volume) } else { Err(Error::Invalid) }
}

pub(crate) fn filter(filter: Filter) -> Result<Filter, Error> {
    let fine = filter.kind <= 5 && (0.0..=1.0).contains(&filter.frequency) && filter.one_over_q > 0.0 && filter.one_over_q <= 1.5;
    if fine { Ok(filter) } else { Err(Error::Invalid) }
}
