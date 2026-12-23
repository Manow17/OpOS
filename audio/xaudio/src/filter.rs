//! A voice's or a route's filter: a state-variable one, or one pole.
//!
//! Bit for bit what Windows does, measured with noise and impulses:
//!
//! * Each product and each sum is rounded to an `f32` by itself, in the order
//!   written below, and one too small for a normal number is a zero.
//! * New parameters act from the next sample on; the memory stays, whatever
//!   the kind was and becomes. One pole uses the low-pass's.
//! * A high-pass at frequency 1 and a low-pass at frequency 0 let nothing
//!   through: they give zeros and forget everything.

use crate::Filter;
use alloc::vec;
use alloc::vec::Vec;

const LOW_PASS: u32 = 0;
const BAND_PASS: u32 = 1;
const HIGH_PASS: u32 = 2;
const NOTCH: u32 = 3;
const LOW_PASS_ONE_POLE: u32 = 4;
const HIGH_PASS_ONE_POLE: u32 = 5;

pub(crate) struct State {
    now: Filter,
    /// What a program is told: the one the last pass worked with.
    shown: Filter,
    /// Each channel's memory: what the low-pass gave last, and the band-pass.
    memory: Vec<(f32, f32)>,
}

impl State {
    /// One pole at frequency 1, as Windows begins: it changes no sample.
    const FIRST: Filter = Filter { kind: LOW_PASS_ONE_POLE, frequency: 1.0, one_over_q: 1.0 };

    pub fn new(channels: usize) -> State {
        State { now: Self::FIRST, shown: Self::FIRST, memory: vec![(0.0, 0.0); channels.max(1)] }
    }

    pub fn set(&mut self, filter: Filter) {
        self.now = filter;
    }

    pub fn get(&self) -> Filter {
        self.shown
    }

    /// Begins anew, but with what was set.
    pub fn renew(&mut self) {
        self.shown = Self::FIRST;
        self.memory.fill((0.0, 0.0));
    }

    /// Forgets what was played: due in every pass the filter has no sound to
    /// work on, but not while its voice is stopped.
    pub fn clear(&mut self) {
        self.shown = self.now;
        self.memory.fill((0.0, 0.0));
    }

    /// Filters whole frames, in place. Whether that leaves sound.
    pub fn run(&mut self, samples: &mut [f32]) -> bool {
        self.shown = self.now;
        let Filter { kind, frequency, one_over_q } = self.now;
        let shut = match kind {
            LOW_PASS | LOW_PASS_ONE_POLE => frequency == 0.0,
            HIGH_PASS | HIGH_PASS_ONE_POLE => frequency == 1.0,
            _ => false,
        };
        if shut {
            self.clear();
            samples.fill(0.0);
            return false;
        }
        let channels = self.memory.len();
        match kind {
            LOW_PASS..=NOTCH => {
                for frame in samples.chunks_mut(channels) {
                    for (sample, (low, band)) in frame.iter_mut().zip(&mut self.memory) {
                        let high = flush(flush(*sample - *low) - flush(one_over_q * *band));
                        *band = flush(*band + flush(frequency * high));
                        *low = flush(*low + flush(frequency * *band));
                        *sample = match kind {
                            LOW_PASS => *low,
                            BAND_PASS => *band,
                            HIGH_PASS => high,
                            _ => flush(*low + high),
                        };
                    }
                }
            }
            LOW_PASS_ONE_POLE | HIGH_PASS_ONE_POLE => {
                let rest = 1.0 - frequency;
                for frame in samples.chunks_mut(channels) {
                    for (sample, (low, _)) in frame.iter_mut().zip(&mut self.memory) {
                        *low = flush(flush(frequency * *sample) + flush(rest * *low));
                        *sample = if kind == LOW_PASS_ONE_POLE { *low } else { flush(*sample - *low) };
                    }
                }
            }
            // The engine refuses other kinds.
            _ => {}
        }
        true
    }
}

/// XAudio2's threads have the processor turn subnormal results into zeros;
/// a filter that dies away would show the difference.
pub(crate) fn flush(x: f32) -> f32 {
    if x.is_subnormal() { x * 0.0 } else { x }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The recorder's `noise:1`.
    fn noise(count: usize) -> Vec<f32> {
        let mut state = 2_654_435_762u32;
        let next = |_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as i32 as f32 / 2_147_483_648.0
        };
        (0..count).map(next).collect()
    }

    fn bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|x| x.to_bits()).collect()
    }

    fn filter(kind: u32, frequency: f32, one_over_q: f32) -> Filter {
        Filter { kind, frequency, one_over_q }
    }

    /// `noise` in passes of ten frames, each with its own parameters.
    fn passes(filters: &[Filter]) -> Vec<f32> {
        let mut state = State::new(1);
        let mut samples = noise(filters.len() * 10);
        for (samples, filter) in samples.chunks_mut(10).zip(filters) {
            state.set(*filter);
            state.run(samples);
        }
        samples
    }

    #[test]
    fn every_kind_is_windows_s_to_the_bit() {
        let recorded = [
            [0x3dd60f70, 0xbbdda310, 0xbe317ab0, 0xbe5ecf2a, 0xbe3068f6, 0xbda3330c],
            [0xbe72fd35, 0xbebded5b, 0xbf0e20a9, 0xbe171996, 0x3e1aaa02, 0x3e9e0465],
            [0xbfa35e9b, 0xbee41bd6, 0xbf1d369c, 0x3fadebc5, 0x3f7ecda9, 0x3f0679a6],
            [0xbf95fda4, 0xbee79262, 0xbf499548, 0x3f9211e0, 0x3f52b36c, 0x3ee42689],
            [0xbe34d484, 0xbe8d2eb8, 0xbeea1451, 0xbda5dd06, 0x3e15235b, 0x3e7552c8],
            [0xbf52752e, 0xbe6cea28, 0xbed8c265, 0x3f60b73c, 0x3f075fc1, 0x3e606ea8],
        ];
        for (kind, recorded) in (0..).zip(recorded) {
            assert_eq!(bits(&passes(&[filter(kind, 0.3, 0.7)])[4..]), recorded, "kind {kind}");
        }
    }

    #[test]
    fn a_new_filter_changes_nothing() {
        let mut samples = noise(100);
        State::new(2).run(&mut samples);
        assert_eq!(bits(&samples), bits(&noise(100)));
    }

    #[test]
    fn new_parameters_act_at_once_and_keep_the_memory() {
        let made = passes(&[filter(0, 0.3, 0.7), filter(4, 0.6, 1.0), filter(1, 0.2, 1.3)]);
        assert_eq!(bits(&made[10..13]), [0xbe8307aa, 0x3e894e3b, 0x3e5c96ee]);
        assert_eq!(bits(&made[20..23]), [0x3e360e03, 0x3e0fc08a, 0x3e59ab66]);
        assert_eq!(bits(&made[27..30]), [0x3e1763b2, 0x3af97e80, 0xbe21f21b]);
    }

    #[test]
    fn a_shut_filter_is_silent_and_forgets() {
        let made = passes(&[filter(0, 0.3, 0.7), filter(2, 1.0, 1.0), filter(0, 0.3, 0.7)]);
        assert_eq!(made[10..20], [0.0; 10]);
        assert_eq!(bits(&made[20..24]), [0xbd6b4c84, 0xbe002bb6, 0xbe16fb77, 0xbe258259]);
        for shut in [filter(0, 0.0, 1.0), filter(4, 0.0, 1.0), filter(5, 1.0, 1.0)] {
            assert_eq!(passes(&[filter(0, 0.3, 0.7), shut, filter(0, 0.3, 0.7)])[10..], made[10..]);
        }
    }

    #[test]
    fn channels_have_memories_of_their_own() {
        let one = passes(&[filter(3, 0.3, 0.7)]);
        let mut three: Vec<f32> = noise(10).iter().flat_map(|x| [*x, 0.0, -x]).collect();
        let mut state = State::new(3);
        state.set(filter(3, 0.3, 0.7));
        state.run(&mut three);
        for (frame, one) in three.chunks(3).zip(one) {
            assert_eq!(frame, [one, 0.0, -one]);
        }
    }

    #[test]
    fn what_dies_away_ends() {
        let mut state = State::new(1);
        state.set(filter(4, 0.5, 1.0));
        let mut samples = vec![0.0; 200];
        samples[0] = 0.5;
        state.run(&mut samples);
        // Windows's last sample above zero was the 125th after the impulse.
        assert_eq!(samples.iter().rposition(|x| *x != 0.0), Some(124));
        assert_eq!(samples[124], f32::MIN_POSITIVE);
    }

    #[test]
    fn a_cleared_filter_is_as_new() {
        let mut state = State::new(1);
        state.set(filter(1, 0.3, 0.7));
        state.run(&mut noise(10));
        state.clear();
        let mut samples = noise(10);
        state.run(&mut samples);
        assert_eq!(samples, passes(&[filter(1, 0.3, 0.7)]));
        assert_eq!(state.get(), filter(1, 0.3, 0.7));
    }

    #[test]
    fn nothing_hostile_panics() {
        let odd = [f32::NAN, f32::INFINITY, -f32::INFINITY, f32::MAX, -1.0, 0.0, f32::MIN_POSITIVE / 2.0];
        for kind in [0, 1, 2, 3, 4, 5, 6, u32::MAX] {
            for frequency in odd {
                let mut state = State::new(0);
                state.set(filter(kind, frequency, frequency));
                state.run(&mut odd.clone());
                state.run(&mut []);
            }
        }
    }
}
