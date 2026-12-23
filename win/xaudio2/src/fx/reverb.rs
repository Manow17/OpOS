//! The reverb. Its sound is OpOS's own: six early reflections for each
//! input channel, then eight delay lines that feed each other through a
//! Hadamard matrix (which keeps their energy) and lose exactly what
//! DecayTime says. How loud the parts are, which speakers have them, when
//! the late field begins and what the positions do follow measurements of
//! Windows's reverb.

use super::{Blend, Dsp, float, settle, sqrt, uint, within};
use alloc::vec::Vec;
use core::cell::Cell;
use core::f64::consts::PI;
use opos_rtl::math;

/// The layouts of XAUDIO2FX_REVERB_PARAMETERS.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReverbLayout {
    /// Windows 10: 57 bytes, with SideDelay.
    Win10,
    /// XAudio2 2.8: 56 bytes.
    V8,
    /// XAudio2 2.7: 52 bytes, without DisableLateField, and no 7.1.
    V7,
}

impl ReverbLayout {
    pub const fn size(self) -> usize {
        match self {
            ReverbLayout::Win10 => 57,
            ReverbLayout::V8 => 56,
            ReverbLayout::V7 => 52,
        }
    }

    /// XAUDIO2FX_REVERB_DEFAULT_*, which a locked reverb has.
    pub fn defaults(self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.size());
        bytes.extend(100.0f32.to_le_bytes());
        bytes.extend(5u32.to_le_bytes());
        bytes.extend([5, 5]);
        if self == ReverbLayout::Win10 {
            bytes.push(5);
        }
        bytes.extend([6, 6, 27, 27, 8, 8, 8, 4, 8, 4]);
        for value in [5000.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 100.0, 100.0] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.resize(self.size(), 0);
        bytes
    }
}

/// What the reverb does, in seconds, hertz and factors.
#[derive(Clone, Copy)]
pub struct Settings {
    dry: f32,
    wet: f32,
    /// The room filter: its frequency, and the gains below and above.
    filter: f32,
    below: f32,
    above: f32,
    /// When the first reflection and the late field come; how much later
    /// the back and the side speakers have it.
    early_delay: f32,
    late_delay: f32,
    rear_delay: f32,
    side_delay: f32,
    /// For the left and the right input.
    early: [f32; 2],
    late: [f32; 2],
    /// 0 to 1.
    early_diffusion: f32,
    late_diffusion: f32,
    /// Seconds for 60 dB, and the factors for low and high frequencies.
    decay: f32,
    low: (f32, f32),
    high: (f32, f32),
    /// The size of the room for the reflections and for the late field's lines.
    spread: f32,
    lines: f32,
}

fn decibels(db: f32) -> f32 {
    math::pow(10.0, f64::from(db) / 20.0).0 as f32
}

impl Settings {
    /// Reads the parameters; what is out of range counts as the nearest value in it.
    /// Measured: 2.8's reverb does not look at WetDryMix nor at
    /// PositionMatrixRight, which stay what they are by default.
    pub fn native(layout: ReverbLayout, bytes: &[u8]) -> Settings {
        let win10 = layout == ReverbLayout::Win10;
        let small = if win10 { 11 } else { 10 };
        let byte = |at: usize, most: u8| f32::from(bytes[at].min(most));
        let index = |i: usize, most: u8| byte(small + i, most);
        let real = |i: usize, low: f32, high: f32| within(float(bytes, small + 10 + i * 4), low, high);
        // The gain of a frequency band in the loop is a decay time 4 steps
        // for each factor of 10 (ReverbConvertI3DL2ToNative says so).
        let ratio = |steps: f32| math::pow(10.0, f64::from(steps - 8.0) / 4.0).0 as f32;
        // Measured: the first reflections fade evenly to almost nothing at
        // position 30, the late field to 0.29 at matrix position 0.
        let near = |position: f32| (32.0 - position) / 26.0;
        let far = |position: f32| 0.285 + 0.0265 * position;
        let (wet, right) = if layout == ReverbLayout::V8 { (1.0, 27.0) } else { (within(float(bytes, 0), 0.0, 100.0) / 100.0, index(3, 30)) };
        let main = decibels(real(1, -100.0, 0.0));
        let (early, late) = (decibels(real(3, -100.0, 20.0)), decibels(real(4, -100.0, 20.0)));
        let late = if layout != ReverbLayout::V7 && uint(bytes, small + 42) != 0 { 0.0 } else { late };
        let room = real(7, 1.0, 100.0) / 100.0;
        Settings {
            dry: 1.0 - wet,
            wet,
            filter: real(0, 20.0, 20000.0),
            below: main,
            above: main * decibels(real(2, -100.0, 0.0)),
            early_delay: uint(bytes, 4).min(300) as f32 / 1000.0,
            // Measured: the late field does not wait for ReflectionsDelay.
            late_delay: 0.015 + byte(8, 85) / 1000.0,
            rear_delay: byte(9, 20) / 1000.0,
            side_delay: if win10 { byte(10, 5) / 1000.0 } else { 0.005 },
            early: [early * near(index(0, 30)), early * near(index(1, 30))],
            late: [late * far(index(2, 30)), late * far(right)],
            early_diffusion: index(4, 15) / 15.0,
            late_diffusion: index(5, 15) / 15.0,
            decay: real(5, 0.1, 1000.0),
            low: (50.0 + 50.0 * index(7, 9), ratio(index(6, 12))),
            high: (1000.0 + 500.0 * index(9, 14), ratio(index(8, 8))),
            spread: 0.15 + 0.85 * room,
            lines: (0.12 + 0.88 * room) * (0.5 + 0.5 * real(6, 0.0, 100.0) / 100.0),
        }
    }

    /// FXReverb's: only the late field. Measured: it begins after 115 ms
    /// times the room's size, and fades in 2.1 to 3.2 s times the size.
    pub fn room(diffusion: f32, size: f32) -> Settings {
        let (diffusion, size) = (within(diffusion, 0.0, 1.0), within(size, 0.0001, 1.0));
        let lines = 0.12 + 0.88 * size;
        Settings {
            dry: 0.0,
            wet: 1.0,
            filter: 20000.0,
            below: 1.0,
            above: 1.0,
            early_delay: 0.0,
            late_delay: (0.1146 * size - LINES[0] * lines).max(0.0),
            rear_delay: 0.0,
            side_delay: 0.0,
            early: [0.0; 2],
            late: [1.8; 2],
            early_diffusion: 0.0,
            late_diffusion: diffusion,
            decay: (size * (2.06 + 1.2 * diffusion)).max(0.08),
            low: (250.0, 1.0),
            high: (3000.0, 1.0),
            spread: size,
            lines,
        }
    }
}

/// The late field's lines in the largest room, in seconds.
const LINES: [f32; 8] = [0.0297, 0.0371, 0.0411, 0.0437, 0.0533, 0.0599, 0.0673, 0.0791];
/// The reflections of the left and the right input: when, in the largest
/// room, and how loud.
const TAPS: [[f32; 6]; 2] = [[0.0, 0.0053, 0.0091, 0.0147, 0.0213, 0.0299], [0.0, 0.0047, 0.0103, 0.0139, 0.0229, 0.0277]];
const GAINS: [f32; 6] = [0.310, -0.215, 0.181, -0.142, 0.112, -0.086];
/// How long the all-pass filters are at most, in seconds, that blur the
/// reflections and what enters the late field.
const EARLY_BLUR: [[f32; 2]; 2] = [[0.0017, 0.0031], [0.0019, 0.0029]];
const LATE_BLUR: [[f32; 3]; 2] = [[0.0051, 0.0087, 0.0133], [0.0047, 0.0093, 0.0127]];
/// The signs with which a speaker hears the lines: bit i of its number and
/// of the line's are both set an odd number of times, so any two speakers
/// have different sounds.
const ROWS: [usize; 6] = [3, 5, 6, 7, 1, 2];

/// The energy of the late field of one impulse for each speaker, as
/// Windows has it, whatever the decay time: from a mono and a stereo input.
const LATE_ENERGY: [f32; 2] = [0.0577, 0.0319];

/// Below this (-180 dB) nothing is heard and the reverb rests.
const NOTHING: f32 = 1e-9;

/// A ring of samples whose length is a power of two.
struct Line {
    ring: Vec<f32>,
    at: usize,
}

impl Line {
    fn new(seconds: f32, rate: u32) -> Line {
        Line { ring: alloc::vec![0.0; ((seconds * rate as f32) as usize + 4).next_power_of_two()], at: 0 }
    }
    fn push(&mut self, x: f32) {
        self.at = (self.at + 1) & (self.ring.len() - 1);
        self.ring[self.at] = settle(x);
    }
    /// What was pushed `by` pushes before the last one.
    fn back(&self, by: usize) -> f32 {
        self.ring[self.at.wrapping_sub(by) & (self.ring.len() - 1)]
    }
}

struct Blur {
    line: Line,
    delay: usize,
    gain: f32,
}

impl Blur {
    fn new(seconds: f32, rate: u32) -> Blur {
        Blur { line: Line::new(seconds, rate), delay: 1, gain: 0.0 }
    }
    fn run(&mut self, x: f32) -> f32 {
        let old = self.line.back(self.delay - 1);
        let inner = x + self.gain * old;
        self.line.push(inner);
        old - self.gain * inner
    }
}

/// A low pass: what it makes of the last sample, and how fast it follows.
#[derive(Clone, Copy, Default)]
struct Low {
    held: f32,
    follow: f32,
}

impl Low {
    fn tune(&mut self, hertz: f32, rate: u32) {
        self.follow = 1.0 - math::exp(-2.0 * PI * f64::from(hertz) / f64::from(rate)).0 as f32;
    }
    fn run(&mut self, x: f32) -> f32 {
        self.held = settle(self.held + self.follow * (x - self.held));
        self.held
    }
}

/// One line of the late field.
struct Loop {
    line: Line,
    delay: usize,
    /// The loss for one time around, and its factors for low and high frequencies.
    loss: f32,
    low: f32,
    high: f32,
    under: Low,
    over: Low,
}

impl Loop {
    /// What comes out of the line, with its loss. Each of the two filters
    /// is at most the larger of 1 and its factor at any frequency, so the
    /// loop always loses.
    fn run(&mut self) -> f32 {
        let x = self.line.back(self.delay - 1);
        let x = x + (self.low - 1.0) * self.under.run(x);
        let kept = self.over.run(x);
        self.loss * (kept + self.high * (x - kept))
    }
}

pub struct Reverb {
    layout: Option<ReverbLayout>,
    rate: u32,
    channels: (usize, usize),
    settings: Settings,
    /// For each input channel (one or two): the room filter, the line the
    /// reflections and the late field are taken from, and their blurs.
    filter: [Low; 2],
    before: [Line; 2],
    taps: [[usize; 6]; 2],
    late_tap: usize,
    early_blur: [[Blur; 2]; 2],
    late_blur: [[Blur; 3]; 2],
    loops: [Loop; 8],
    /// How loud a speaker has the lines.
    level: f32,
    /// The late field for the speakers behind and at the sides.
    around: [Line; 4],
    around_tap: [usize; 4],
    /// Frames since something was heard, and after how many nothing can be left.
    quiet: usize,
    memory: usize,
}

impl Reverb {
    /// `layout` is that of its parameters; None: FXReverb's.
    pub fn new(layout: Option<ReverbLayout>, channels: (usize, usize), rate: u32) -> Reverb {
        let settings = Settings::room(0.0, 1.0);
        Reverb {
            layout,
            rate,
            channels,
            settings,
            filter: Default::default(),
            before: core::array::from_fn(|_| Line::new(0.34, rate)),
            taps: [[0; 6]; 2],
            late_tap: 0,
            early_blur: core::array::from_fn(|c| core::array::from_fn(|i| Blur::new(EARLY_BLUR[c][i], rate))),
            late_blur: core::array::from_fn(|c| core::array::from_fn(|i| Blur::new(LATE_BLUR[c][i], rate))),
            loops: core::array::from_fn(|i| Loop { line: Line::new(LINES[i], rate), delay: 1, loss: 0.0, low: 1.0, high: 1.0, under: Low::default(), over: Low::default() }),
            level: 0.0,
            around: core::array::from_fn(|_| Line::new(0.02, rate)),
            around_tap: [0; 4],
            quiet: usize::MAX,
            memory: rate as usize / 2,
        }
    }

    /// Whether nothing is left of what came in.
    pub fn resting(&self) -> bool {
        self.quiet >= self.memory
    }

    pub fn tune(&mut self, s: Settings) {
        let rate = self.rate;
        let frames = |seconds: f32| (seconds * rate as f32) as usize;
        for c in 0..2 {
            self.filter[c].tune(s.filter, rate);
            self.taps[c] = core::array::from_fn(|i| frames(s.early_delay + TAPS[c][i] * s.spread));
            for (blur, seconds) in self.early_blur[c].iter_mut().zip(EARLY_BLUR[c]) {
                (blur.delay, blur.gain) = (frames(seconds * s.early_diffusion) | 1, 0.6);
            }
            for (blur, seconds) in self.late_blur[c].iter_mut().zip(LATE_BLUR[c]) {
                blur.delay = frames(seconds * s.late_diffusion) | 1;
                // It must not ring longer than the room does.
                let most = math::pow(10.0, -3.0 * blur.delay as f64 / f64::from(s.decay * rate as f32)).0 as f32;
                blur.gain = 0.5 * most;
            }
        }
        self.late_tap = frames(s.late_delay);
        self.around_tap = [s.rear_delay, s.rear_delay, s.side_delay, s.side_delay].map(frames);
        // The energy that comes out of lines which begin with 1 in all.
        let mut energy = 0.0;
        for (i, l) in self.loops.iter_mut().enumerate() {
            l.delay = frames(LINES[i] * s.lines).max(1) | 1;
            let kept = |seconds: f32| math::pow(10.0, -3.0 * l.delay as f64 / (f64::from(seconds.min(1000.0)) * f64::from(rate))).0 as f32;
            let (loss, low, high) = (kept(s.decay), kept(s.decay * s.low.1), kept(s.decay * s.high.1));
            energy += loss * loss / (1.0 - loss * loss) / 8.0;
            (l.loss, l.low, l.high) = if loss > 0.0 { (loss, low / loss, high / loss) } else { (0.0, 1.0, 1.0) };
            l.under.tune(s.low.0, rate);
            l.over.tune(s.high.0, rate);
        }
        self.level = sqrt(LATE_ENERGY[usize::from(self.channels.0 > 1)] / energy.max(0.02));
        self.settings = s;
    }

    /// The next frame's reflections, left and right, and late field, a
    /// sample for each of `ROWS`.
    fn frame(&mut self, input: [f32; 2]) -> ([f32; 2], [f32; 6]) {
        let s = &self.settings;
        let stereo = self.channels.0 > 1;
        let (mut early, mut late) = ([0.0; 2], [0.0; 2]);
        for c in 0..1 + usize::from(stereo) {
            let low = self.filter[c].run(input[c]);
            self.before[c].push(s.below * low + s.above * (input[c] - low));
            let sum = self.taps[c].iter().zip(GAINS).map(|(&tap, gain)| gain * self.before[c].back(tap)).sum::<f32>();
            early[c] = s.early[c] * self.early_blur[c].iter_mut().fold(sum, |x, blur| blur.run(x));
            let entering = s.late[c] * self.before[c].back(self.late_tap);
            late[c] = self.late_blur[c].iter_mut().fold(entering, |x, blur| blur.run(x));
        }
        if !stereo {
            early[1] = early[0];
        }
        let lines: [f32; 8] = core::array::from_fn(|i| self.loops[i].run());
        // Each line has the sum of all, with a row of the matrix's signs.
        let mut mixed = lines;
        for step in [1, 2, 4] {
            for i in 0..8 {
                if i & step == 0 {
                    (mixed[i], mixed[i | step]) = (mixed[i] + mixed[i | step], mixed[i] - mixed[i | step]);
                }
            }
        }
        for (i, l) in self.loops.iter_mut().enumerate() {
            let entering = if stereo { 0.5 * late[i % 2] } else { 0.353_553_4 * late[0] };
            l.line.push(0.353_553_4 * mixed[i] + entering);
        }
        // `mixed` before its scale is what the speakers hear: row by row.
        (early, ROWS.map(|row| self.level * mixed[row]))
    }
}

impl Dsp for Reverb {
    fn set(&mut self, bytes: &[u8]) {
        self.tune(match self.layout {
            Some(layout) => Settings::native(layout, bytes),
            None => Settings::room(float(bytes, 0), float(bytes, 4)),
        });
    }

    fn reset(&mut self) {
        let clear = |line: &mut Line| line.ring.fill(0.0);
        self.before.iter_mut().chain(&mut self.around).for_each(clear);
        self.early_blur.iter_mut().flatten().chain(self.late_blur.iter_mut().flatten()).for_each(|b| clear(&mut b.line));
        self.filter.iter_mut().for_each(|f| f.held = 0.0);
        for l in &mut self.loops {
            clear(&mut l.line);
            (l.under.held, l.over.held) = (0.0, 0.0);
        }
        self.quiet = usize::MAX;
    }

    fn run(&mut self, input: &[Cell<f32>], out: &[Cell<f32>], sound: bool, mut blend: Blend) {
        let (from, to) = self.channels;
        let (dry, wet) = (self.settings.dry, self.settings.wet);
        for (i, o) in input.chunks_exact(from).zip(out.chunks_exact(to)) {
            let x = if sound { [i[0].get(), i[usize::from(from > 1)].get()] } else { [0.0; 2] };
            let taken = x.map(|x| if x.abs() < 1e9 { x } else { 0.0 });
            let (mut early, mut late) = ([0.0; 2], [0.0; 6]);
            if taken != [0.0; 2] || !self.resting() {
                (early, late) = self.frame(taken);
                let heard = taken.iter().chain(&early).chain(&late).any(|v| v.abs() > NOTHING);
                self.quiet = if heard { 0 } else { self.quiet.saturating_add(1) };
                if self.resting() {
                    self.reset();
                }
            }
            if to >= 6 {
                for (line, x) in self.around.iter_mut().zip(&late[2..]) {
                    line.push(*x);
                }
            }
            for (c, o) in o.iter().enumerate() {
                // The dry sound, what the reverb adds, and what goes past a
                // reverb that is off (all measured).
                let middle = if from > 1 { 0.5 } else { 0.0 };
                let (direct, added, past) = match (c, to) {
                    (0, 1) => (x[0], early[0] + late[0], if from > 1 { 0.5 * (x[0] + x[1]) } else { x[0] }),
                    (0 | 1, _) => (x[c], early[c] + late[c], x[c]),
                    (2, _) => (middle * (x[0] + x[1]), middle * (early[0] + early[1] + late[0] + late[1]), 0.0),
                    // 5.1 has the back speakers at 4 and 5, 7.1 too, more
                    // quietly, and those at the sides at 6 and 7.
                    (4 | 5, 6 | 8) => (0.0, self.around[c - 4].back(self.around_tap[c - 4]) * if to == 8 { 0.5 } else { 1.0 }, 0.0),
                    (6 | 7, 8) => (0.0, self.around[c - 4].back(self.around_tap[c - 4]), 0.0),
                    _ => (0.0, 0.0, 0.0),
                };
                o.set(blend.mix(past, dry * direct + wet * added));
            }
            blend.next();
        }
    }
}
