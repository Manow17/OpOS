//! A source voice's queue and its place in it.

use crate::{Buffer, END_OF_STREAM, Error, Event, Format, LOOP_FOREVER, MAX_BUFFERS, RATIOS, Voice};
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// A buffer in the queue; places are frames from the buffer's start.
struct Queued {
    context: usize,
    ends_stream: bool,
    /// Its BufferStart was told.
    begun: bool,
    /// The next frame to play.
    at: u64,
    /// Where the played part ends.
    end: u64,
    /// The part that is repeated.
    looped: (u64, u64),
    /// Times still to repeat it, or [`LOOP_FOREVER`].
    loops: u32,
}

impl Queued {
    /// Where playing stops or goes back.
    fn stop(&self) -> u64 {
        if self.loops > 0 { self.looped.1 } else { self.end }
    }

    /// Frames it still gives.
    fn left(&self) -> u64 {
        match self.loops {
            LOOP_FOREVER => u64::MAX,
            n => self.end - self.at + u64::from(n) * (self.looped.1 - self.looped.0),
        }
    }
}

pub struct Source {
    /// Bytes of a frame.
    frame: u32,
    rate: u32,
    ratio: f32,
    max_ratio: f32,
    pub running: bool,
    queue: VecDeque<Queued>,
    /// The contexts of flushed buffers, whose ends the next pass tells.
    flushed: Vec<usize>,
    /// The part of a frame the last pass could not take, below 1.
    part: f64,
    played: u64,
}

impl Source {
    pub fn new(format: &Format, max_ratio: f32) -> Source {
        Source { frame: format.sample.bytes() as u32 * format.channels, rate: format.rate, ratio: max_ratio.min(1.0), max_ratio, running: false, queue: VecDeque::new(), flushed: Vec::new(), part: 0.0, played: 0 }
    }

    /// The ratio, brought into its bounds.
    pub fn set_ratio(&mut self, ratio: f32) {
        self.ratio = ratio.clamp(*RATIOS.start(), self.max_ratio);
    }

    pub fn submit(&mut self, b: &Buffer) -> Result<(), Error> {
        if self.queue.len() >= MAX_BUFFERS {
            return Err(Error::Full);
        }
        // A part (its begin and length) that must lie within `end` frames.
        let part = |(begin, len): (u32, u32), end: u64| {
            let begin = u64::from(begin);
            let to = if len == 0 { end } else { begin + u64::from(len) };
            if begin < to && to <= end { Ok((begin, to)) } else { Err(Error::Invalid) }
        };
        if b.bytes.is_null() || b.len % self.frame != 0 || b.loops > LOOP_FOREVER {
            return Err(Error::Invalid);
        }
        let (at, end) = part(b.play, u64::from(b.len / self.frame))?;
        let looped = if b.loops > 0 { part(b.looped, end)? } else { (0, 0) };
        // A loop has to be reached; without one there is no loop region.
        if b.loops > 0 && looped.1 <= at || b.loops == 0 && b.looped != (0, 0) {
            return Err(Error::Invalid);
        }
        self.queue.push_back(Queued { context: b.context, ends_stream: b.flags & END_OF_STREAM != 0, begun: false, at, end, looped, loops: b.loops });
        Ok(())
    }

    pub fn flush(&mut self) {
        let playing = self.running && self.queue.front().is_some_and(|q| q.begun);
        self.flushed.extend(self.queue.drain(usize::from(playing)..).map(|q| q.context));
    }

    pub fn end_of_stream(&mut self) {
        if let Some(q) = self.queue.back_mut() {
            q.ends_stream = true;
        }
    }

    /// The current buffer plays on to its end.
    pub fn exit_loop(&mut self) {
        if let Some(q) = self.queue.front_mut().filter(|q| q.begun) {
            q.loops = 0;
        }
    }

    /// See [`Engine::state`](crate::Engine::state).
    pub fn state(&self) -> (usize, u32, u64) {
        let current = self.queue.front().filter(|q| q.begun).map_or(0, |q| q.context);
        (current, self.queue.len() as u32, self.played)
    }

    /// A pass of `seconds`: takes the frames the voice's rate and ratio
    /// ask for from the queue.
    pub fn pass(&mut self, voice: Voice, seconds: f64, event: &mut dyn FnMut(Event)) {
        for context in self.flushed.drain(..) {
            event(Event::BufferEnd(voice, context));
        }
        if !self.running {
            return;
        }
        // Whole frames; a millionth makes up for what a sum of rounded
        // parts may lack.
        let exact = f64::from(self.rate) * f64::from(self.ratio) * seconds + self.part;
        let mut frames = (exact + 1e-6) as u64;
        self.part = (exact - frames as f64).max(0.0);
        let queued = self.queue.iter().fold(0u64, |sum, q| sum.saturating_add(q.left()));
        let missing = frames.saturating_sub(queued) * u64::from(self.frame);
        event(Event::VoicePassStart(voice, u32::try_from(missing).unwrap_or(u32::MAX)));
        while let Some(q) = self.queue.front_mut().filter(|_| frames > 0) {
            if !q.begun {
                q.begun = true;
                event(Event::BufferStart(voice, q.context));
            }
            let step = frames.min(q.stop() - q.at);
            q.at += step;
            frames -= step;
            self.played += step;
            if q.at < q.stop() {
                break;
            }
            if q.loops > 0 {
                if q.loops != LOOP_FOREVER {
                    q.loops -= 1;
                }
                q.at = q.looped.0;
                event(Event::LoopEnd(voice, q.context));
                continue;
            }
            // Its end is told in the pass that plays its last frame.
            let (context, ends_stream) = (q.context, q.ends_stream);
            self.queue.pop_front();
            event(Event::BufferEnd(voice, context));
            if ends_stream {
                self.played = 0;
                event(Event::StreamEnd(voice));
            }
        }
        event(Event::VoicePassEnd(voice));
    }
}
