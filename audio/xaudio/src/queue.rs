//! A source voice's buffer queue, as Windows's XAudio2 2.9 plays it
//! (measured: tests/windows/queues.xs).
//!
//! Every call here acts at once. When the engine makes it depends on who asks:
//!
//! * A callback's submit and ExitLoop act at once.
//! * Its flush, Discontinuity, Start and Stop, and all that other threads ask
//!   for, wait for the next pass. After OnProcessingPassStart and before the
//!   first voice plays, the engine does them in the order they came, whatever
//!   voice they are for. What is asked meanwhile waits a pass more.
//! * While the engine is stopped nothing waits.
//!
//! A submit that waits is checked and counted when it is asked for
//! ([`Queue::submit`] with `wait`) and plays only once its turn has come
//! ([`Queue::take`]), so a callback's buffer can get in front of it.
//!
//! In a pass the engine calls [`Queue::read`] again and again, and the program
//! back in between, until nothing more happens.

use crate::{Buffer, END_OF_STREAM, Error, LOOP_FOREVER};
use alloc::collections::VecDeque;
use opos_audio::{Sample, to_f32};

/// XAUDIO2_MAX_QUEUED_BUFFERS, the playing one and waiting ones included.
const MAX_BUFFERS: usize = 64;
/// XAUDIO2_MAX_BUFFER_BYTES.
const MAX_BYTES: u32 = 0x8000_0000;

/// What the program is told, with the buffer's context.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Happened {
    Start(usize),
    End(usize),
    /// The last frame of a loop was read, and it begins again.
    Loop(usize),
    Stream,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    New,
    /// The program was told of the start, and nothing is read yet.
    Announced,
    Playing,
}

/// A buffer that passed [`Queue::check`], in frames: `at < end`, and while
/// `turns` are left, `at < turn.1 <= end` and `turn.0 < turn.1`.
struct Queued {
    bytes: *const u8,
    context: usize,
    /// Counts submits: GetState names the oldest buffer, not the next to play.
    number: u64,
    ends_stream: bool,
    phase: Phase,
    at: u32,
    end: u32,
    turn: (u32, u32),
    turns: u32,
}

impl Queued {
    /// Where reading stops next.
    fn stop(&self) -> u32 {
        if self.turns > 0 { self.turn.1 } else { self.end }
    }

    /// The bytes of the next `count` frames, no more than up to `stop`, of
    /// `frame` bytes each.
    fn frames(&self, count: usize, frame: usize) -> &[u8] {
        if count == 0 {
            return &[];
        }
        debug_assert!(self.at as usize + count <= self.stop() as usize);
        // SAFETY: `check` found the frames up to `end >= stop` inside the
        // buffer, and the program keeps its bytes until it is told of the end,
        // which comes after the buffer has left the queue.
        unsafe { core::slice::from_raw_parts(self.bytes.wrapping_add(self.at as usize * frame), count * frame) }
    }

    /// Frames until the end, all turns included. Once it plays, Windows
    /// counts a loop without end as 255 turns.
    fn left(&self) -> u64 {
        if self.turns == LOOP_FOREVER && self.phase == Phase::New {
            return u64::MAX;
        }
        u64::from(self.end - self.at) + u64::from(self.turns) * u64::from(self.turn.1 - self.turn.0)
    }
}

pub(crate) struct Queue {
    channels: usize,
    sample: Sample,
    playing: VecDeque<Queued>,
    /// Submitted by other threads since the pass began.
    waiting: VecDeque<Queued>,
    submits: u64,
    /// The end of the stream was read, and the program is not told yet.
    stream_ended: bool,
    /// Frames read since the stream began, and what GetState says of them: it
    /// follows only when a pass has all it needs.
    read: u64,
    told: u64,
}

impl Queue {
    pub fn new(channels: u32, sample: Sample) -> Queue {
        Queue {
            channels: channels.max(1) as usize,
            sample,
            playing: VecDeque::new(),
            waiting: VecDeque::new(),
            submits: 0,
            stream_ended: false,
            read: 0,
            told: 0,
        }
    }

    pub fn frame_bytes(&self) -> usize {
        let sample = match self.sample {
            Sample::U8 => 1,
            Sample::I16 => 2,
            Sample::I24 => 3,
            Sample::I32 | Sample::F32 => 4,
        };
        self.channels * sample
    }

    /// SubmitSourceBuffer. With `wait` the buffer is only counted, until
    /// [`Queue::take`].
    pub fn submit(&mut self, buffer: Buffer, wait: bool) -> Result<(), Error> {
        if self.playing.len() + self.waiting.len() >= MAX_BUFFERS {
            return Err(Error::Invalid);
        }
        let queued = self.check(&buffer).ok_or(Error::Invalid)?;
        self.submits += 1;
        if wait { &mut self.waiting } else { &mut self.playing }.push_back(queued);
        Ok(())
    }

    fn check(&self, buffer: &Buffer) -> Option<Queued> {
        let frame = u32::try_from(self.frame_bytes()).ok()?;
        let whole = buffer.len <= MAX_BYTES && buffer.len.is_multiple_of(frame);
        if (buffer.bytes.is_null() && buffer.len > 0) || !whole || buffer.flags & !END_OF_STREAM != 0 {
            return None;
        }
        let frames = buffer.len / frame;
        // A length of 0 means up to the end: the buffer's, or the play region's.
        let region = |(begin, length): (u32, u32), limit: u32| {
            let end = if length == 0 { limit } else { begin.checked_add(length)? };
            (begin < end && end <= limit).then_some((begin, end))
        };
        // One without a frame, which 2.7 takes and later ones refuse, only has
        // its callbacks.
        let empty = frames == 0 && buffer.play == (0, 0) && buffer.loops == 0;
        let (at, end) = if empty { (0, 0) } else { region(buffer.play, frames)? };
        let turn = match buffer.loops {
            0 if buffer.looped == (0, 0) => (0, 0),
            // A loop may begin before the play region, but not end before it.
            1..=LOOP_FOREVER => region(buffer.looped, end).filter(|turn| turn.1 > at)?,
            _ => return None,
        };
        Some(Queued {
            bytes: buffer.bytes,
            context: buffer.context,
            number: self.submits,
            ends_stream: buffer.flags & END_OF_STREAM != 0,
            phase: Phase::New,
            at,
            end,
            turn,
            turns: buffer.loops,
        })
    }

    /// The oldest waiting buffer joins the queue.
    pub fn take(&mut self) {
        self.playing.extend(self.waiting.pop_front());
    }

    /// FlushSourceBuffers: drops a buffer and returns its context, for the
    /// program to be told; to be called until there is none, so that buffers
    /// submitted meanwhile go too. A voice that is `started` keeps the buffer
    /// it is in the middle of.
    pub fn flush(&mut self, started: bool) -> Option<usize> {
        let keep = started && self.playing.front().is_some_and(|b| b.phase != Phase::New);
        self.playing.remove(usize::from(keep)).map(|b| b.context)
    }

    /// Discontinuity: the stream ends with the last buffer, if there is one.
    pub fn end_of_stream(&mut self) {
        if let Some(last) = self.playing.back_mut() {
            last.ends_stream = true;
        }
    }

    /// ExitLoop: no more turns after this one. Nothing for a buffer that has
    /// not begun to play, not even in the callback that announces it.
    pub fn exit_loop(&mut self) {
        if let Some(front) = self.playing.front_mut().filter(|b| b.phase == Phase::Playing) {
            front.turns = 0;
        }
    }

    /// GetState: the current buffer's context, how many are queued, and the
    /// frames read since the stream began.
    pub fn state(&self) -> (usize, u32, u64) {
        let all = || self.playing.iter().chain(&self.waiting);
        let oldest = all().min_by_key(|b| b.number).map_or(0, |b| b.context);
        (oldest, all().count() as u32, self.told)
    }

    /// Frames the queue can give, at most `most`: a pass that needs more tells
    /// the program by how many bytes it is short (OnVoiceProcessingPassStart).
    pub fn left(&self, most: u32) -> u32 {
        let sum = self.playing.iter().fold(0u64, |sum, b| sum.saturating_add(b.left()));
        sum.min(u64::from(most)) as u32
    }

    /// Reads frames into `out` (interleaved), up to the next thing that
    /// happens. The program is told of it, then the rest of `out` is read, even
    /// if nothing of it is left: a buffer that ends with the pass ends in it.
    /// Without a happening `out` is full or the queue empty, and the pass has
    /// what it gets.
    pub fn read(&mut self, out: &mut [f32]) -> (usize, Option<Happened>) {
        if core::mem::take(&mut self.stream_ended) {
            self.read = 0;
            return (0, Some(Happened::Stream));
        }
        let room = u32::try_from(out.len() / self.channels).unwrap_or(u32::MAX);
        let frame = self.frame_bytes();
        let Some(front) = self.playing.front_mut().filter(|_| room > 0) else {
            self.told = self.read;
            return (0, None);
        };
        if front.phase == Phase::New {
            front.phase = Phase::Announced;
            return (0, Some(Happened::Start(front.context)));
        }
        front.phase = Phase::Playing;

        let stop = front.stop();
        let count = room.min(stop - front.at);
        let frames = count as usize;
        to_f32(self.sample, front.frames(frames, frame), &mut out[..frames * self.channels]);
        front.at += count;
        self.read += u64::from(count);

        let context = front.context;
        if front.at < stop {
            self.told = self.read;
            return (frames, None);
        }
        if front.turns > 0 {
            front.at = front.turn.0;
            if front.turns != LOOP_FOREVER {
                front.turns -= 1;
            }
            return (frames, Some(Happened::Loop(context)));
        }
        self.stream_ended = front.ends_stream;
        self.playing.pop_front();
        (frames, Some(Happened::End(context)))
    }

    /// The next frame, which stays in the queue; zeros if it holds none.
    pub fn peek(&self, out: &mut [f32]) {
        match self.playing.front().filter(|front| front.at < front.stop()) {
            Some(front) => to_f32(self.sample, front.frames(1, self.frame_bytes()), out),
            None => out.fill(0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, string::String, vec, vec::Vec};

    /// Mono s16 frames `first`, `first + 1`, ...: each tells which one it is.
    fn ramp(first: i16, frames: i16) -> &'static [u8] {
        (first..first + frames).flat_map(i16::to_le_bytes).collect::<Vec<u8>>().leak()
    }

    fn buffer(context: usize, bytes: &[u8]) -> Buffer {
        Buffer {
            flags: 0,
            bytes: bytes.as_ptr(),
            len: bytes.len() as u32,
            play: (0, 0),
            looped: (0, 0),
            loops: 0,
            context,
        }
    }

    fn plain(context: usize, first: i16, frames: i16) -> Buffer {
        buffer(context, ramp(first, frames))
    }

    fn last(context: usize, first: i16, frames: i16) -> Buffer {
        Buffer { flags: END_OF_STREAM, ..plain(context, first, frames) }
    }

    fn looped(context: usize, frames: i16, looped: (u32, u32), loops: u32) -> Buffer {
        Buffer { looped, loops, ..plain(context, 0, frames) }
    }

    fn queue(buffers: impl IntoIterator<Item = Buffer>) -> Queue {
        let mut queue = Queue::new(1, Sample::I16);
        for b in buffers {
            assert!(queue.submit(b, false).is_ok());
        }
        queue
    }

    /// A pass of 10 frames, written as the recordings read: what the program
    /// is told, then the samples, runs of them as "first..last". `back` is
    /// the program's callback.
    fn pass_with(queue: &mut Queue, mut back: impl FnMut(&mut Queue, Happened)) -> String {
        let (mut out, mut done, mut text) = ([0.0; 10], 0, String::new());
        loop {
            let (frames, happened) = queue.read(&mut out[done..]);
            done += frames;
            let Some(happened) = happened else { break };
            text += &match happened {
                Happened::Start(c) => format!("+{c} "),
                Happened::End(c) => format!("-{c} "),
                Happened::Loop(c) => format!("loop{c} "),
                Happened::Stream => "stream ".into(),
            };
            back(queue, happened);
        }
        let mut samples = out[..done].iter().map(|x| (x * 32768.0) as i32).peekable();
        text.push('|');
        while let Some(first) = samples.next() {
            let mut end = first;
            while let Some(next) = samples.next_if_eq(&(end + 1)) {
                end = next;
            }
            text += &if end > first { format!(" {first}..{end}") } else { format!(" {first}") };
        }
        text
    }

    fn pass(queue: &mut Queue) -> String {
        pass_with(queue, |_, _| {})
    }

    fn flushed(queue: &mut Queue, started: bool) -> Vec<usize> {
        core::iter::from_fn(|| queue.flush(started)).collect()
    }

    #[test]
    fn refuses_what_windows_refuses() {
        let bytes = ramp(0, 20);
        let good = |change: fn(&mut Buffer)| {
            let mut b = buffer(1, bytes);
            change(&mut b);
            Queue::new(1, Sample::I16).submit(b, false).is_ok()
        };
        assert!(good(|_| {}));
        // The DLLs from 2.8 on refuse this one themselves.
        assert!(good(|b| b.len = 0));
        assert!(!good(|b| b.len = 1));
        assert!(!good(|b| b.len = 21));
        assert!(good(|b| b.len = 0x8000_0000));
        assert!(!good(|b| b.len = 0x8000_0002));
        assert!(!good(|b| b.bytes = core::ptr::null()));
        assert!(good(|b| b.flags = 0x40));
        for flags in [1, 2, 0x41, 0x80, 0x10000, u32::MAX] {
            let b = Buffer { flags, ..buffer(1, bytes) };
            assert!(Queue::new(1, Sample::I16).submit(b, false).is_err());
        }

        let play = |play| Queue::new(1, Sample::I16).submit(Buffer { play, ..buffer(1, bytes) }, false).is_ok();
        for region in [(19, 0), (19, 1), (0, 20), (5, 0)] {
            assert!(play(region), "{region:?}");
        }
        for region in [(10, 11), (20, 0), (21, 0), (20, 1), (0, 21), (u32::MAX, 2), (2, u32::MAX), (u32::MAX, 0)] {
            assert!(!play(region), "{region:?}");
        }

        let turn = |play, looped, loops| {
            let b = Buffer { play, looped, loops, ..buffer(1, bytes) };
            Queue::new(1, Sample::I16).submit(b, false).is_ok()
        };
        for (looped, loops) in [((0, 0), 254), ((0, 0), 255), ((10, 10), 1), ((19, 0), 1)] {
            assert!(turn((0, 0), looped, loops), "{looped:?} {loops}");
        }
        for (looped, loops) in [((0, 0), 256), ((0, 0), u32::MAX), ((1, 0), 0), ((0, 1), 0), ((10, 11), 1)]
            .into_iter()
            .chain([((20, 0), 1), ((21, 0), 1), ((u32::MAX, 2), 1), ((2, u32::MAX), 1)])
        {
            assert!(!turn((0, 0), looped, loops), "{looped:?} {loops}");
        }
        // Against frames 5 to 10 played.
        for looped in [(5, 5), (4, 6), (4, 0), (0, 6), (9, 1), (9, 0)] {
            assert!(turn((5, 5), looped, 1), "{looped:?}");
        }
        for looped in [(0, 2), (0, 5), (6, 5), (10, 0), (10, 1), (11, 1)] {
            assert!(!turn((5, 5), looped, 1), "{looped:?}");
        }
    }

    #[test]
    fn a_frame_is_all_its_channels() {
        let bytes = ramp(0, 20);
        let mut q = Queue::new(2, Sample::I24);
        for len in 1..=12 {
            let b = Buffer { len, ..buffer(1, bytes) };
            assert_eq!(q.submit(b, false).is_ok(), len % 6 == 0, "{len}");
        }
    }

    #[test]
    fn holds_64_buffers_waiting_ones_included() {
        let mut q = queue((0..32).map(|i| plain(i, 0, 1)));
        for i in 32..64 {
            assert!(q.submit(plain(i, 0, 1), true).is_ok());
        }
        assert!(q.submit(plain(64, 0, 1), false).is_err());
        assert!(q.submit(plain(64, 0, 1), true).is_err());
        assert_eq!(q.state(), (0, 64, 0));
        // The first buffer's place is free in its buffer-, not in its buffer+.
        let mut taken = Vec::new();
        pass_with(&mut q, |q, happened| {
            if taken.len() < 3 {
                taken.push((happened, q.submit(plain(65, 0, 1), false).is_ok()));
            }
        });
        assert_eq!(taken, [(Happened::Start(0), false), (Happened::End(0), true), (Happened::Start(1), false)]);
    }

    #[test]
    fn buffers_follow_each_other_within_a_pass() {
        let mut q = queue([plain(1, 0, 15), plain(2, 1000, 3), plain(3, 2000, 1), plain(4, 1000, 11)]);
        assert_eq!(pass(&mut q), "+1 | 0..9");
        assert_eq!(q.state(), (1, 4, 10));
        assert_eq!(pass(&mut q), "-1 +2 -2 +3 -3 +4 | 10..14 1000..1002 2000 1000");
        assert_eq!(q.state(), (4, 1, 20));
        assert_eq!(pass(&mut q), "-4 | 1001..1010");
        assert_eq!(q.state(), (0, 0, 30));
        assert_eq!(pass(&mut q), "|");
        assert_eq!(q.state(), (0, 0, 30));
    }

    #[test]
    fn a_buffer_that_ends_with_the_pass_ends_in_it() {
        let mut q = queue([plain(1, 0, 10), last(2, 1000, 10), plain(3, 0, 5)]);
        assert_eq!(pass(&mut q), "+1 -1 | 0..9");
        assert_eq!(pass(&mut q), "+2 -2 stream | 1000..1009");
        assert_eq!(q.state(), (3, 1, 0));
        assert_eq!(pass(&mut q), "+3 -3 | 0..4");
        assert_eq!(q.state(), (0, 0, 5));
    }

    #[test]
    fn the_count_is_told_after_the_pass_and_begins_again_with_a_stream() {
        let mut q = queue([last(1, 0, 15), plain(2, 0, 9)]);
        assert_eq!(pass(&mut q), "+1 | 0..9");
        let mut states = Vec::new();
        assert_eq!(pass_with(&mut q, |q, _| states.push(q.state())), "-1 stream +2 | 10..14 0..4");
        assert_eq!(states, [(2, 1, 10), (2, 1, 10), (2, 1, 10)]);
        assert_eq!(q.state(), (2, 1, 5));
    }

    #[test]
    fn regions() {
        let mut q = queue([Buffer { play: (5, 0), ..plain(1, 0, 13) }]);
        assert_eq!(pass(&mut q), "+1 -1 | 5..12");
        // A loop of length 0 goes to the end of the play region.
        let mut q = queue([Buffer { play: (5, 6), ..looped(1, 20, (4, 0), 2) }]);
        assert_eq!(pass(&mut q), "+1 loop1 | 5..10 4..7");
        assert_eq!(pass(&mut q), "loop1 -1 | 8..10 4..10");
        let mut q = queue([Buffer { play: (5, 6), ..looped(1, 20, (2, 5), 2) }]);
        assert_eq!(pass(&mut q), "+1 loop1 loop1 | 5..6 2..6 2..4");
        assert_eq!(pass(&mut q), "-1 | 5..10");
    }

    #[test]
    fn loops_turn_so_many_times_more() {
        let mut q = queue([looped(1, 8, (2, 3), 2), plain(2, 1000, 3)]);
        assert_eq!((q.left(10), q.left(100)), (10, 17));
        assert_eq!(pass(&mut q), "+1 loop1 loop1 | 0..4 2..4 2..3");
        assert_eq!((q.left(10), q.state()), (7, (1, 2, 10)));
        assert_eq!(pass(&mut q), "-1 +2 -2 | 4..7 1000..1002");
        // Of one frame: a callback each turn.
        let mut q = queue([looped(1, 8, (2, 1), 5)]);
        assert_eq!(pass(&mut q), "+1 loop1 loop1 loop1 loop1 loop1 | 0..2 2 2 2 2 2..4");
        // At the end of the pass it has turned already.
        let mut q = queue([looped(1, 10, (5, 0), 2)]);
        assert_eq!(pass(&mut q), "+1 loop1 | 0..9");
        assert_eq!(pass(&mut q), "loop1 -1 | 5..9 5..9");
    }

    #[test]
    fn leaving_a_loop() {
        // In the middle of an endless one: the turn is played to its end.
        let mut q = queue([looped(1, 8, (2, 3), 255), plain(2, 1000, 3)]);
        assert_eq!(q.left(u32::MAX), u32::MAX);
        assert_eq!(pass(&mut q), "+1 loop1 loop1 | 0..4 2..4 2..3");
        assert_eq!(pass(&mut q), "loop1 loop1 loop1 loop1 | 4 2..4 2..4 2..4");
        assert_eq!(pass(&mut q), "loop1 loop1 loop1 | 2..4 2..4 2..4 2");
        q.exit_loop();
        assert_eq!(q.left(10), 8);
        assert_eq!(pass(&mut q), "-1 +2 -2 | 3..7 1000..1002");
        // In the loop's own callback it has turned: once more through.
        let mut q = queue([looped(1, 8, (2, 3), 10)]);
        let exit = |q: &mut Queue, happened| {
            if matches!(happened, Happened::Loop(_)) {
                q.exit_loop();
            }
        };
        assert_eq!(pass_with(&mut q, exit), "+1 loop1 | 0..4 2..6");
    }

    #[test]
    fn leaving_a_loop_before_it_plays_does_nothing() {
        let mut q = queue([looped(1, 8, (2, 3), 1)]);
        q.exit_loop();
        assert_eq!(pass(&mut q), "+1 loop1 | 0..4 2..6");
        let mut q = queue([looped(1, 8, (2, 3), 1)]);
        let exit = |q: &mut Queue, happened| {
            if matches!(happened, Happened::Start(_)) {
                q.exit_loop();
            }
        };
        assert_eq!(pass_with(&mut q, exit), "+1 loop1 | 0..4 2..6");
        // The buffer before it ended with the pass; it has not begun.
        let mut q = queue([plain(1, 0, 10), looped(2, 8, (2, 3), 1)]);
        assert_eq!(pass(&mut q), "+1 -1 | 0..9");
        q.exit_loop();
        assert_eq!(pass(&mut q), "+2 loop2 | 0..4 2..6");
    }

    #[test]
    fn a_flush_keeps_what_a_started_voice_plays() {
        let three = || [plain(1, 0, 25), plain(2, 1000, 5), last(3, 1000, 5)];
        let mut q = queue(three());
        pass(&mut q);
        assert_eq!(flushed(&mut q, true), [2, 3]);
        assert_eq!(q.state(), (1, 1, 10));
        assert_eq!(pass(&mut q), "| 10..19");
        assert_eq!(pass(&mut q), "-1 | 20..24");
        assert_eq!(q.state(), (0, 0, 25));

        // Stopped: all go, and the count stays; no stream ends.
        let mut q = queue(three());
        pass(&mut q);
        assert_eq!(q.flush(false), Some(1));
        assert_eq!(q.state(), (2, 2, 10));
        assert_eq!(flushed(&mut q, false), [2, 3]);
        assert!(q.submit(plain(4, 1000, 5), false).is_ok());
        assert_eq!(pass(&mut q), "+4 -4 | 1000..1004");
        assert_eq!(q.state(), (0, 0, 15));

        // Started, but with none begun.
        assert_eq!(flushed(&mut queue(three()), true), [1, 2, 3]);
        let mut q = queue([plain(1, 0, 10), plain(2, 0, 15)]);
        pass(&mut q);
        assert_eq!(flushed(&mut q, true), [2]);
    }

    #[test]
    fn a_flush_takes_what_its_callbacks_submit_but_not_what_waits() {
        let mut q = queue([plain(1, 0, 25), plain(2, 0, 15)]);
        assert!(q.submit(plain(3, 1000, 15), true).is_ok());
        assert_eq!(q.flush(false), Some(1));
        assert!(q.submit(plain(4, 0, 15), false).is_ok());
        assert_eq!(flushed(&mut q, false), [2, 4]);
        assert_eq!(q.state(), (3, 1, 0));
        assert_eq!((q.left(10), pass(&mut q)), (0, "|".into()));
        q.take();
        assert_eq!(pass(&mut q), "+3 | 1000..1009");
    }

    #[test]
    fn a_callback_gets_in_front_of_a_waiting_buffer() {
        let mut q = queue([plain(1, 0, 5)]);
        assert!(q.submit(plain(3, 1000, 13), true).is_ok());
        assert!(q.submit(plain(4, 2000, 13), false).is_ok());
        q.take();
        let mut states = Vec::new();
        assert_eq!(pass_with(&mut q, |q, _| states.push(q.state())), "+1 -1 +4 | 0..4 2000..2004");
        // The state names the older one all the same.
        assert_eq!(states, [(1, 3, 0), (3, 2, 0), (3, 2, 0)]);
        assert_eq!(pass(&mut q), "-4 +3 | 2005..2012 1000..1001");
        assert_eq!(q.state(), (3, 1, 20));
        // With none waiting there is nothing to take.
        q.take();
        assert_eq!(q.state(), (3, 1, 20));
    }

    #[test]
    fn the_end_of_the_stream_is_the_last_buffer_there_is() {
        let mut q = queue([]);
        q.end_of_stream();
        assert!(q.submit(plain(1, 0, 4), false).is_ok());
        assert!(q.submit(plain(2, 0, 2), false).is_ok());
        q.end_of_stream();
        assert!(q.submit(plain(3, 0, 2), false).is_ok());
        assert_eq!(pass(&mut q), "+1 -1 +2 -2 stream +3 -3 | 0..3 0..1 0..1");
        assert_eq!(q.state(), (0, 0, 2));
    }

    #[test]
    fn callbacks_submit_without_a_gap() {
        for at in [Happened::Start(1), Happened::End(1), Happened::Stream] {
            let mut q = queue([last(1, 0, 5)]);
            let more = |q: &mut Queue, happened| {
                if happened == at {
                    assert!(q.submit(plain(2, 1000, 3), false).is_ok());
                }
            };
            assert_eq!(pass_with(&mut q, more), "+1 -1 stream +2 -2 | 0..4 1000..1002");
        }
    }

    #[test]
    fn samples_become_floats_exactly() {
        let read = |sample, bytes: &[u8]| {
            let mut q = Queue::new(1, sample);
            assert!(q.submit(buffer(1, bytes), false).is_ok());
            let mut out = vec![0.0; bytes.len()];
            let (_, start) = q.read(&mut out);
            assert_eq!(start, Some(Happened::Start(1)));
            let frames = q.read(&mut out).0;
            out.truncate(frames);
            out
        };
        assert_eq!(read(Sample::U8, &[0, 127, 128, 255]), [-1.0, -1.0 / 128.0, 0.0, 127.0 / 128.0]);
        assert_eq!(read(Sample::I16, &[0, 0x80, 0xFF, 0x7F]), [-1.0, 32767.0 / 32768.0]);
        assert_eq!(read(Sample::I24, &[0, 0, 0x80, 0xFF, 0xFF, 0xFF]), [-1.0, -1.0 / 8_388_608.0]);
        // Rounded to the nearest, ties to even: 2^24 + 1 down, + 3 up.
        let wide: Vec<u8> = [16_777_217i32, 16_777_219, i32::MAX].into_iter().flat_map(i32::to_le_bytes).collect();
        assert_eq!(read(Sample::I32, &wide), [16_777_216.0 / 2f32.powi(31), 16_777_220.0 / 2f32.powi(31), 1.0]);
        let floats: Vec<u8> = [1.5f32, -0.0, 1e-3].into_iter().flat_map(f32::to_le_bytes).collect();
        assert_eq!(read(Sample::F32, &floats).iter().map(|x| x.to_bits()).collect::<Vec<_>>(), [
            1.5f32.to_bits(),
            (-0.0f32).to_bits(),
            1e-3f32.to_bits()
        ]);
    }

    #[test]
    fn survives_hostile_buffers() {
        let bytes = ramp(0, 40);
        let mut seed = 1u32;
        let mut next = |among: &[u32]| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            among[seed as usize % among.len()]
        };
        let odd = [0, 0, 1, 2, 3, 5, 12, 13, 14, u32::MAX, u32::MAX - 1, 0x8000_0000];
        let mut played = 0;
        for _ in 0..20_000 {
            let mut q = Queue::new(3, Sample::I16);
            for context in 0..4 {
                let b = Buffer {
                    flags: next(&[0, 0, 0x40, 0x41]),
                    len: next(&[0, 6, 6, 7, 78, 80]),
                    play: (next(&odd), next(&odd)),
                    looped: (next(&odd), next(&odd)),
                    loops: next(&[0, 0, 1, 2, 254, 256]),
                    ..buffer(context, bytes)
                };
                let _ = q.submit(b, next(&[0, 1]) == 1);
                match next(&[0, 1, 2, 3, 4, 5]) {
                    0 => q.end_of_stream(),
                    1 => q.exit_loop(),
                    2 => q.take(),
                    3 => _ = q.flush(true),
                    _ => {}
                }
            }
            (0..4).for_each(|_| q.take());
            let (left, mut out) = (q.left(u32::MAX), [0.0; 32]);
            let (mut frames, mut dry) = (0, false);
            while !dry {
                let (n, happened) = q.read(&mut out);
                frames += n as u32;
                dry = n == 0 && happened.is_none();
            }
            assert_eq!((frames, q.state().1), (left, 0));
            played += frames;
        }
        assert!(played > 0);
    }
}
