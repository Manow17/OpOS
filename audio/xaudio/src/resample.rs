//! From one rate to another as Windows does it: straight lines between
//! neighbouring frames at every ratio, however many frames are skipped.
//!
//! Bit for bit what was measured, with its quirks:
//!
//! * The step from one output frame to the next is an `f32`, and so is the
//!   part of the position behind the point, which gathers rounding errors.
//! * How many frames a source's pass takes is worked out apart from that, by
//!   one multiplication. Where the two disagree, a frame is skipped.
//! * At a step of exactly 1 samples pass unchanged. At any other the sound is
//!   one frame late, and begins on the line up from a zero.
//! * A submix's pass takes the whole pass before it, and begins at its last
//!   frame again: no error lives longer than a pass.
//! * 16-bit sources of one or two channels have a faster way, eight frames at
//!   a time, with positions in 1/2^24 of a frame.
//! * Four channels of floats: see `to_channel`.

use crate::filter::flush;
use alloc::vec;
use alloc::vec::Vec;
use opos_audio::Sample;

/// More than 200,000 Hz at ratio 1024 to 1000 Hz, so that no sum overflows.
const MOST: f32 = 1_048_576.0;
/// Frames of the faster way's turns.
const TURN: usize = 8;
/// The faster way's parts of a frame.
const PARTS: f32 = 16_777_216.0;

pub(crate) struct Resampler {
    channels: usize,
    sample: Sample,
    from: u32,
    to: u32,
    /// Input frames from one output frame to the next; the same in two parts.
    step: f32,
    whole: i64,
    part: f32,
    /// The two newest frames read, the older first.
    last: Vec<f32>,
    place: Place,
    /// The pass's output frames, and the input frames it has yet to read and
    /// has read.
    frames: usize,
    input: usize,
    read: i64,
}

/// Where the next output frame lies.
#[derive(Clone, Copy)]
struct Place {
    /// Counted from the older of `last`, and how far from there to the next.
    at: i64,
    behind: f32,
    /// The output frames of this pass before it.
    made: usize,
    /// How many of the faster way are left, once it has been taken.
    fast: Option<usize>,
}

impl Place {
    /// At the newest frame read.
    const START: Place = Place { at: 1, behind: 0.0, made: 0, fast: None };
}

impl Resampler {
    /// For a source of `sample`s; a submix has floats.
    pub fn new(channels: usize, sample: Sample) -> Resampler {
        let channels = channels.max(1);
        Resampler {
            channels,
            sample,
            from: 0,
            to: 0,
            step: 1.0,
            whole: 1,
            part: 0.0,
            last: vec![0.0; channels * 2],
            place: Place::START,
            frames: 0,
            input: 0,
            read: 0,
        }
    }

    /// Between passes. A new ratio goes on from where the old one was, new
    /// rates begin anew. `to` is the rate rounded to whole frames a pass. A
    /// ratio that is no number makes every position one, until `reset`.
    pub fn set(&mut self, from: u32, to: u32, ratio: f32) {
        if (from, to) != (self.from, self.to) {
            (self.from, self.to) = (from, to);
            self.reset();
        }
        // Rounded twice: 44100 / 48000 * 1.1 is not 48510 / 48000 here.
        self.step = (from as f32 / to.max(1) as f32 * ratio).clamp(-MOST, MOST);
        self.whole = self.step as i64;
        self.part = self.step - self.whole as f32;
    }

    /// Forgets what was played: due after a pass for which the queue had
    /// nothing at all, and when a stopped voice's queue is flushed.
    pub fn reset(&mut self) {
        self.last.fill(0.0);
        self.place = Place::START;
    }

    /// Begins a source's pass of `frames` output frames: the input frames it
    /// takes.
    pub fn begin(&mut self, frames: usize) -> usize {
        let input = if self.step == 1.0 {
            frames
        } else {
            let far = frames as f32 * self.step;
            let whole = far as i64;
            let more = self.place.at + whole + (self.place.behind + (far - whole as f32)) as i64;
            usize::try_from(more).unwrap_or(0)
        };
        self.start(frames, input);
        input
    }

    /// The same for a source without pitch: every pass takes as many frames,
    /// and begins like a submix's at the last frame of the one before. The
    /// last line may lead on to a frame of the next pass.
    pub fn begin_whole(&mut self, frames: usize) -> usize {
        let input = (frames as f32 * self.step + 0.5) as usize;
        self.place = Place::START;
        self.start(frames, input);
        input
    }

    fn start(&mut self, frames: usize, input: usize) {
        (self.frames, self.input, self.read) = (frames, input, 0);
        (self.place.made, self.place.fast) = (0, None);
    }

    /// The input frames the pass's next `frames` output frames take; with the
    /// last ones, all that are left.
    pub fn need(&self, frames: usize) -> usize {
        if frames >= self.frames.saturating_sub(self.place.made) {
            return self.input;
        }
        if self.step == 1.0 || frames == 0 {
            return frames.min(self.input);
        }
        let mut place = self.place;
        for _ in 1..frames {
            self.enter(&mut place);
            self.advance(&mut place);
        }
        usize::try_from(place.at).unwrap_or(0).min(self.input)
    }

    /// Makes `out`'s frames, the pass's next ones, from the frames `need`
    /// asked for. What is missing, as the queue ran dry, is zeros.
    pub fn run(&mut self, input: &[f32], out: &mut [f32]) {
        let channels = self.channels;
        let frames = out.len() / channels;
        let taken = self.need(frames);
        let mut place = self.place;
        if self.step == 1.0 {
            let given = input.len().min(out.len());
            out[..given].copy_from_slice(&input[..given]);
            out[given..].fill(0.0);
            place = Place { made: place.made + frames, at: taken as i64 + 1, ..Place::START };
        } else {
            for made in out.chunks_exact_mut(channels) {
                self.enter(&mut place);
                let (a, b) = (self.frame(input, place.at), self.frame(input, place.at + 1));
                for (c, made) in made.iter_mut().enumerate() {
                    let (a, b) = (sample(a, c), sample(b, self.to_channel(c, &place)));
                    *made = flush(a + flush(flush(b - a) * place.behind));
                }
                self.advance(&mut place);
            }
        }
        self.keep(input, taken);
        self.input -= taken;
        self.read += taken as i64;
        place.at -= taken as i64;
        if place.made >= self.frames {
            // Fallen behind what was read: Windows keeps only what is behind
            // the point, and so skips a frame.
            place.at = place.at.max(0);
        }
        self.place = place;
    }

    /// A submix's whole pass; `input` is empty if it was silent. Whether
    /// `out` is sound.
    pub fn convert(&mut self, input: &[f32], out: &mut [f32]) -> bool {
        if input.is_empty() {
            self.reset();
            out.fill(0.0);
            return false;
        }
        self.place = Place::START;
        self.start(out.len() / self.channels, input.len() / self.channels);
        self.run(input, out);
        true
    }

    /// Whether `place` lies on a line from a frame of the pass before.
    fn before(&self, place: &Place) -> bool {
        place.at + self.read < 2
    }

    /// Takes the faster way, if it begins here: at an output sample whose
    /// address is a multiple of 16, once the pass before is left behind.
    fn enter(&self, place: &mut Place) {
        let fast = self.sample == Sample::I16 && self.channels <= 2;
        if fast && place.fast.is_none() && !self.before(place) && place.made.is_multiple_of(4 / self.channels) {
            let turns = self.frames.saturating_sub(place.made) / TURN;
            place.fast = Some(turns * TURN);
            if turns > 0 {
                place.behind = parts(place.behind) as f32 / PARTS;
            }
        }
    }

    fn advance(&self, place: &mut Place) {
        place.made += 1;
        place.at += self.whole;
        if let Some(left @ 1..) = &mut place.fast {
            *left -= 1;
            let far = parts(place.behind) + parts(self.part);
            place.at += i64::from(far >= PARTS as u32);
            place.behind = (far % PARTS as u32) as f32 / PARTS;
        } else {
            place.behind += self.part;
            if place.behind >= 1.0 {
                place.behind -= 1.0;
                place.at += 1;
            }
        }
    }

    /// The channel at the far end of channel `c`'s line. With four of floats,
    /// on lines from the pass before, Windows leads the last to the second.
    fn to_channel(&self, c: usize, place: &Place) -> usize {
        if c == 3 && self.channels == 4 && self.sample == Sample::F32 && self.before(place) { 1 } else { c }
    }

    /// Frame `at` of the two kept and `input` in a row, or what there is of it.
    fn frame<'a>(&'a self, input: &'a [f32], at: i64) -> &'a [f32] {
        let Ok(at) = usize::try_from(at) else { return &[] };
        match at.checked_sub(2) {
            None => &self.last[at * self.channels..],
            Some(at) => input.get(at.saturating_mul(self.channels)..).unwrap_or(&[]),
        }
    }

    /// Keeps the two newest of the `taken` frames just read.
    fn keep(&mut self, input: &[f32], taken: usize) {
        for i in 0..2 {
            for c in 0..self.channels {
                // `taken + i` is not below `i`: nothing is lost before it is
                // copied.
                self.last[i * self.channels + c] = sample(self.frame(input, (taken + i) as i64), c);
            }
        }
    }
}

fn parts(x: f32) -> u32 {
    (x * PARTS) as u32
}

fn sample(frame: &[f32], channel: usize) -> f32 {
    frame.get(channel).copied().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The recorder's `noise:1`, as samples of so many bits.
    fn noise(count: usize, bits: u32) -> Vec<f32> {
        let mut state = 2_654_435_762u32;
        let next = |_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state as i32 >> (32 - bits)) as f32 / (1u32 << (bits - 1)) as f32
        };
        (0..count).map(next).collect()
    }

    /// 0, 1, 2 and so on, or from another number on.
    fn ramp(from: usize, count: usize) -> Vec<f32> {
        (from..from + count).map(|i| i as f32).collect()
    }

    fn bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|x| x.to_bits()).collect()
    }

    /// A source with what its queue holds.
    struct Source {
        resampler: Resampler,
        input: Vec<f32>,
        /// Samples read, and the frames each pass took.
        at: usize,
        took: Vec<usize>,
    }

    impl Source {
        fn new(channels: usize, sample: Sample, input: Vec<f32>) -> Source {
            Source { resampler: Resampler::new(channels, sample), input, at: 0, took: Vec::new() }
        }

        /// One pass of `frames`, in blocks of at most `block`.
        fn pass(&mut self, frames: usize, block: usize) -> Vec<f32> {
            let channels = self.resampler.channels;
            let took = self.resampler.begin(frames);
            let before = self.at;
            let mut out = vec![9.0; frames * channels];
            for out in out.chunks_mut(block * channels) {
                let need = self.resampler.need(out.len() / channels) * channels;
                let left = &self.input[self.at.min(self.input.len())..];
                self.resampler.run(&left[..need.min(left.len())], out);
                self.at += need;
            }
            assert_eq!(self.at - before, took * channels);
            self.took.push(took);
            out
        }
    }

    #[test]
    fn at_ratio_1_nothing_changes() {
        let mut source = Source::new(2, Sample::F32, noise(40, 32));
        source.resampler.set(44_100, 44_100, 1.0);
        assert_eq!(source.pass(10, 10), noise(20, 32));
        assert_eq!(source.pass(10, 3), noise(40, 32)[20..]);
        assert_eq!(source.took, [10, 10]);
    }

    #[test]
    fn other_ratios_begin_a_frame_late() {
        let mut source = Source::new(1, Sample::F32, ramp(100, 100));
        source.resampler.set(1000, 1000, 1.5);
        assert_eq!(source.pass(10, 10), [0.0, 100.5, 102.0, 103.5, 105.0, 106.5, 108.0, 109.5, 111.0, 112.5]);
        assert_eq!(source.pass(10, 10)[..3], [114.0, 115.5, 117.0]);
        assert_eq!(source.took, [16, 15]);
    }

    #[test]
    fn a_new_ratio_goes_on_from_the_same_place() {
        let mut source = Source::new(1, Sample::F32, ramp(0, 200));
        let mut first = |ratio, count| {
            source.resampler.set(1000, 1000, ratio);
            (source.pass(10, 10)[..count].to_vec(), source.took.pop())
        };
        assert_eq!(first(1.0, 3), (vec![0.0, 1.0, 2.0], Some(10)));
        assert_eq!(first(1.5, 3), (vec![9.0, 10.5, 12.0], Some(16)));
        assert_eq!(first(1.5, 3), (vec![24.0, 25.5, 27.0], Some(15)));
        // Frames 39 and 40 are read already, and are passed over.
        assert_eq!(first(1.0, 3), (vec![41.0, 42.0, 43.0], Some(10)));
        assert_eq!(first(0.55, 2), (vec![50.0, 50.55], Some(6)));
        assert_eq!(first(0.55, 2).0[0], 55.5);
        // 1.55 leaves off between two frames.
        assert_eq!(first(1.55, 2).0[0], 61.0);
        assert_eq!(first(0.75, 2), (vec![76.5, 77.25], Some(7)));
    }

    #[test]
    fn a_pass_s_frames_are_counted_by_themselves() {
        // Ten times 0.7 is 7 as an f32, but the way there ends just short:
        // frame 6 is skipped.
        let mut source = Source::new(1, Sample::F32, ramp(0, 100));
        source.resampler.set(1000, 1000, 0.7);
        source.pass(10, 10);
        let second = source.pass(10, 10);
        assert!(second[0] > 6.999 && second[0] < 7.0, "{second:?}");
        source.pass(10, 10);
        assert_eq!(source.took, [8, 7, 7]);
        let mut source = Source::new(1, Sample::F32, Vec::new());
        source.resampler.set(1000, 1000, 3.3);
        for _ in 0..6 {
            source.pass(10, 10);
        }
        assert_eq!(source.took, [34, 33, 33, 33, 33, 33]);
    }

    #[test]
    fn a_source_is_windows_s_to_the_bit() {
        let mut source = Source::new(1, Sample::F32, noise(3000, 32));
        source.resampler.set(44_100, 48_000, 1.0);
        let made = [source.pass(480, 480), source.pass(480, 7), source.pass(480, 480)].concat();
        assert_eq!(bits(&made[960..964]), [0x3e964096, 0x3d006fb0, 0x3f46723a, 0xbeb1b190]);
        assert_eq!(bits(&made[1436..]), [0x3eef6c9c, 0x3e8dab9d, 0xbe946e58, 0xbf3772ce]);
        assert_eq!(source.took, [442, 441, 441]);
    }

    #[test]
    fn few_channels_of_16_bits_have_their_own_rounding() {
        let play = |sample, bits| {
            let mut source = Source::new(1, sample, noise(100, bits));
            source.resampler.set(8000, 3000, 0.1544);
            [source.pass(30, 30), source.pass(30, 4)].concat()
        };
        let made = play(Sample::I16, 16);
        assert_eq!(bits(&made[2..5]), [0x3f059d29, 0x3ec76675, 0xbd1cfb30]);
        assert_eq!(bits(&made[24..27]), [0x3ef7f368, 0x3e5bcb17, 0xbe030e10]);
        assert_eq!(bits(&made[57..]), [0x3d880b34, 0xbd8f513c, 0x3db797fa]);
        let made = play(Sample::I24, 24);
        assert_eq!(bits(&made[2..5]), [0x3f059d69, 0x3ec767ce, 0xbd1ce620]);
        assert_eq!(bits(&made[24..27]), [0x3ef7f426, 0x3e5bcc82, 0xbe030c60]);
        assert_eq!(bits(&made[57..]), [0x3d881484, 0xbd8f4380, 0x3db7a5c6]);
    }

    #[test]
    fn four_channels_of_floats_cross_between_passes() {
        let play = |sample, bits| {
            let mut source = Source::new(4, sample, noise(300, bits));
            source.resampler.set(1000, 1000, 1.7);
            source.pass(10, 10);
            source.pass(10, 1)
        };
        // The fourth channel of the second frame is what differs.
        let wrong = [0x3f2dbf77, 0x3f6f5b93, 0x3d1c1644, 0x3f31d4ce, 0xbe20ffa0, 0xbf36f267, 0x3dd7b520, 0xbea8fff4];
        let right = [0x3f2dbf76, 0x3f6f5b91, 0x3d1c162f, 0x3f31d4d8, 0xbe20ffa0, 0xbf36f268, 0x3dd7b528, 0x3eef86ce];
        assert_eq!(bits(&play(Sample::F32, 32)[..8]), wrong);
        assert_eq!(bits(&play(Sample::I24, 24)[..8]), right);
    }

    #[test]
    fn a_submix_begins_each_pass_at_its_last_frame() {
        let mut resampler = Resampler::new(1, Sample::F32);
        resampler.set(44_100, 48_000, 1.0);
        let mut made = vec![0.0; 1440];
        for (input, out) in noise(1323, 32).chunks(441).zip(made.chunks_mut(480)) {
            assert!(resampler.convert(input, out));
        }
        assert_eq!(bits(&made[960..964]), [0x3e96419a, 0x3d0077d0, 0x3f467099, 0xbeb1ab94]);
        assert_eq!(bits(&made[1436..]), [0x3eef6ccb, 0x3e8dade4, 0xbe946c88, 0xbf3772c8]);

        // Silence drops the frame that was still to come.
        let mut out = [9.0; 10];
        resampler.set(2000, 1000, 1.0);
        assert!(resampler.convert(&ramp(100, 20), &mut out));
        assert_eq!(out, [0.0, 101.0, 103.0, 105.0, 107.0, 109.0, 111.0, 113.0, 115.0, 117.0]);
        assert!(resampler.convert(&ramp(120, 20), &mut out));
        assert_eq!(out[..2], [119.0, 121.0]);
        assert!(!resampler.convert(&[], &mut out));
        assert_eq!(out, [0.0; 10]);
        assert!(resampler.convert(&ramp(100, 20), &mut out));
        assert_eq!(out[..2], [0.0, 101.0]);
    }

    #[test]
    fn the_end_of_the_data_is_a_line_down_to_zero() {
        let mut source = Source::new(1, Sample::F32, ramp(100, 13));
        source.resampler.set(1000, 1000, 1.5);
        assert_eq!(source.pass(10, 10)[7..], [109.5, 111.0, 56.0]);
        // Without a reset the next pass goes on, now from the zeros.
        assert_eq!(source.resampler.begin(10), 15);
        source.resampler.reset();
        assert_eq!(source.resampler.begin(10), 16);
        // New rates reset as well, the same ones do not.
        source.pass(10, 10);
        source.resampler.set(1000, 1000, 1.5);
        assert_eq!(source.resampler.begin(10), 15);
        source.resampler.set(2000, 1000, 0.75);
        assert_eq!(source.resampler.begin(10), 16);
    }

    #[test]
    fn blocks_change_nothing() {
        for (channels, sample) in [(1, Sample::I16), (2, Sample::I16), (2, Sample::F32), (4, Sample::F32)] {
            for ratio in [0.013, 0.31, 0.7, 1.0, 1.37, 3.3, 41.7] {
                let play = |block| {
                    let mut source = Source::new(channels, sample, noise(5000, 16));
                    source.resampler.set(22_050, 48_000, ratio);
                    (0..3).flat_map(|_| source.pass(37, block)).collect::<Vec<f32>>()
                };
                for block in [1, 2, 5, 16] {
                    assert_eq!(bits(&play(block)), bits(&play(37)), "{channels} {ratio} {block}");
                }
            }
        }
    }

    #[test]
    fn the_widest_ratio() {
        let mut source = Source::new(1, Sample::F32, Vec::new());
        source.resampler.set(200_000, 1000, 1024.0);
        source.pass(10, 1);
        assert_eq!(source.took, [2_048_001]);
        source.resampler.begin(10);
        assert!(source.resampler.need(1) <= 204_802);
    }

    #[test]
    fn nothing_hostile_panics() {
        for ratio in [f32::NAN, f32::INFINITY, -f32::INFINITY, f32::MAX, -1.0, 0.0, f32::MIN_POSITIVE] {
            for (from, to) in [(0, 0), (u32::MAX, 0), (0, u32::MAX), (1000, 1000)] {
                let mut resampler = Resampler::new(0, Sample::I16);
                for _ in 0..3 {
                    resampler.set(from, to, ratio);
                    resampler.begin(20);
                    for _ in 0..5 {
                        resampler.need(usize::MAX);
                        resampler.need(5);
                        resampler.run(&[1.0; 7], &mut [0.0; 5]);
                    }
                    resampler.convert(&[1.0; 7], &mut [0.0; 5]);
                }
            }
        }
        // No number at all: Windows gives none either, after one zero.
        let mut source = Source::new(1, Sample::F32, ramp(0, 20));
        source.resampler.set(1000, 1000, f32::NAN);
        let made = [source.pass(10, 10), source.pass(10, 10)].concat();
        assert!(made[0] == 0.0 && made[1..].iter().all(|x| x.is_nan()));
        assert_eq!(source.took, [1, 0]);
    }
}
