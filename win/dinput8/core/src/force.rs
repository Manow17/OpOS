//! Force feedback on a pad with two motors: effects as data, and how
//! strongly the motors turn at a time.
//!
//! Envelopes, gains, delays and iterations are as Microsoft documents them.
//! What a *rumble* makes of a force is OpOS's own:
//!
//! * A motor has neither direction nor sign, so the strength is the force's
//!   amount, and the direction is only kept for GetParameters.
//! * The low motor is heavy and slow, the high one light and fast. Constant
//!   forces, ramps and waves of [`FAST`] or longer drive the low motor in
//!   full and the high one at a quarter; faster waves the reverse.
//! * The motors follow a slow wave as it goes. They could not follow a fast
//!   one, which turns them as strongly as it swings.

/// dinput.h's DI_FFNOMINALMAX: the full amount of forces, levels and gains.
pub const FULL: u32 = 10_000;
/// Hundredths of degrees in a circle.
pub const CIRCLE: u32 = 36_000;
/// Waves with a shorter period (µs) are fast.
const FAST: u32 = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wave {
    Square,
    Sine,
    Triangle,
    SawtoothUp,
    SawtoothDown,
}

/// The part of an effect that its kind decides: DICONSTANTFORCE,
/// DIRAMPFORCE or DIPERIODIC. Forces are -10,000 to 10,000.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Force {
    Constant(i32),
    /// From the first to the second over the effect's duration.
    Ramp(i32, i32),
    /// `phase`: hundredths of degrees into the wave at the start; `period`
    /// in µs.
    Periodic { wave: Wave, magnitude: u32, offset: i32, phase: u32, period: u32 },
}

/// DIENVELOPE: levels 0 to 10,000, times in µs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Envelope {
    pub attack_level: u32,
    pub attack_time: u32,
    pub fade_level: u32,
    pub fade_time: u32,
}

/// An effect as the motors play it. Times in µs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Effect {
    pub force: Force,
    /// None: until it is stopped.
    pub duration: Option<u32>,
    pub gain: u32,
    /// Before the first iteration.
    pub delay: u32,
    pub envelope: Option<Envelope>,
}

impl Effect {
    /// The low and the high motor `elapsed` µs after the start, when the
    /// effect is played `iterations` times (None: for ever); None once it
    /// is over.
    pub fn strength(&self, elapsed: u64, iterations: Option<u32>) -> Option<(u16, u16)> {
        let Some(mut t) = elapsed.checked_sub(u64::from(self.delay)) else { return Some((0, 0)) };
        if let Some(duration) = self.duration {
            let duration = u64::from(duration);
            if duration == 0 || iterations.is_some_and(|n| t / duration >= u64::from(n)) {
                return None;
            }
            t %= duration;
        }
        let (amount, fast) = self.amount(t);
        let amount = amount.min(u64::from(FULL)) * u64::from(self.gain.min(FULL)) / u64::from(FULL);
        let motor = |amount: u64| (amount * u64::from(u16::MAX) / u64::from(FULL)) as u16;
        let (main, other) = (motor(amount), motor(amount / 4));
        Some(if fast { (other, main) } else { (main, other) })
    }

    /// The force's amount `t` µs into an iteration, and whether it is a
    /// fast one's.
    fn amount(&self, t: u64) -> (u64, bool) {
        match self.force {
            Force::Constant(level) => (self.enveloped(level.unsigned_abs(), t), false),
            Force::Ramp(from, to) => {
                // Without an end it stays where it starts.
                let whole = i64::from(self.duration.unwrap_or(u32::MAX)).max(1);
                let gone = if self.duration.is_some() { t as i64 } else { 0 };
                let [from, to] = [from, to].map(|f| i64::from(f).clamp(-i64::from(FULL), i64::from(FULL)));
                let now = from + (to - from) * gone / whole;
                (self.enveloped(now.unsigned_abs() as u32, t), false)
            }
            Force::Periodic { wave, magnitude, offset, phase, period } => {
                let swing = self.enveloped(magnitude, t);
                if period < FAST {
                    return (swing + u64::from(offset.unsigned_abs()), true);
                }
                let into = t % u64::from(period) * u64::from(CIRCLE) / u64::from(period);
                let angle = (into + u64::from(phase)) % u64::from(CIRCLE);
                let now = i64::from(offset) + swing as i64 * wave_at(wave, angle as u32) / ONE;
                (now.unsigned_abs(), false)
            }
        }
    }

    /// `sustain` with the envelope's attack and fade.
    fn enveloped(&self, sustain: u32, t: u64) -> u64 {
        let sustain = u64::from(sustain.min(FULL));
        let Some(e) = self.envelope else { return sustain };
        // `part` of `whole` on the way from the outer level to the sustain.
        let between = |level: u32, part: u64, whole: u32| {
            let (level, whole) = (u64::from(level.min(FULL)), u64::from(whole));
            (level * (whole - part) + sustain * part) / whole
        };
        let left = self.duration.map_or(u64::MAX, |d| u64::from(d).saturating_sub(t));
        if t < u64::from(e.attack_time) {
            between(e.attack_level, t, e.attack_time)
        } else if left < u64::from(e.fade_time) {
            between(e.fade_level, left, e.fade_time)
        } else {
            sustain
        }
    }
}

/// Several effects at once: their sum, with the device's gain.
pub fn mix(effects: impl IntoIterator<Item = (u16, u16)>, gain: u32) -> (u16, u16) {
    let (low, high) = effects.into_iter().fold((0u64, 0u64), |sum, e| (sum.0 + u64::from(e.0), sum.1 + u64::from(e.1)));
    let motor = |sum: u64| (sum * u64::from(gain.min(FULL)) / u64::from(FULL)).min(u64::from(u16::MAX)) as u16;
    (motor(low), motor(high))
}

/// What [`sine`] and [`wave_at`] call 1.
const ONE: i64 = 1 << 24;

/// A wave at an angle below [`CIRCLE`], from `-ONE` to `ONE`. All but the
/// square wave and the sawtooths begin at 0 and rise.
fn wave_at(wave: Wave, angle: u32) -> i64 {
    let half = i64::from(CIRCLE / 2);
    let ramp = ONE * (i64::from(angle) - half) / half;
    match wave {
        Wave::Square if angle < CIRCLE / 2 => ONE,
        Wave::Square => -ONE,
        Wave::Sine => sine(angle),
        Wave::Triangle => ONE - (2 * ((i64::from(angle) + half / 2) % (2 * half) - half) * ONE / half).abs(),
        Wave::SawtoothUp => ramp,
        Wave::SawtoothDown => -ramp,
    }
}

/// The sine of an angle in hundredths of degrees, `ONE` for 1: its series
/// up to the 9th power, exact to about 4 millionths.
fn sine(angle: u32) -> i64 {
    /// A quarter of a circle in radians.
    const QUARTER: i64 = 26_353_589;
    let angle = i64::from(angle % CIRCLE);
    let (angle, sign) = if angle < 18_000 { (angle, 1) } else { (angle - 18_000, -1) };
    let x = angle.min(18_000 - angle) * QUARTER / 9_000;
    let square = x * x / ONE;
    // x (1 - x²/6 (1 - x²/20 (1 - x²/42 (1 - x²/72)))), from the inside.
    let series = [72, 42, 20, 6].into_iter().fold(ONE, |inner, n| ONE - square * inner / ONE / n);
    sign * (x * series / ONE)
}

/// The coordinates a direction is given in (DIEFF_CARTESIAN and so on).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Cartesian,
    /// The angle from (0, -1) towards (1, 0): clockwise from the north.
    Polar,
    /// The angle from (1, 0) towards (0, 1).
    Spherical,
}

/// An effect's direction, one number for each of its axes (a pad has two at
/// most). The last one of an angle is not used and 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Direction {
    pub system: System,
    pub values: [i32; 2],
}

impl Direction {
    /// The same direction in other coordinates, for an effect on two axes.
    /// (On a single axis only Cartesian coordinates say anything.)
    pub fn to(self, system: System) -> Direction {
        if system == self.system {
            return self;
        }
        let turn = |angle: i64| angle.rem_euclid(i64::from(CIRCLE)) as u32;
        let [a, b] = self.values;
        // From (1, 0) towards (0, 1); north is 270 degrees.
        let angle = match self.system {
            System::Cartesian => angle_of(a, b),
            System::Polar => turn(i64::from(a) + 27_000),
            System::Spherical => turn(i64::from(a)),
        };
        let part = |angle: u32| ((sine(angle) * i64::from(FULL) + (ONE / 2)) >> 24) as i32;
        let values = match system {
            System::Cartesian => [part(angle + 9_000), part(angle)],
            System::Polar => [turn(i64::from(angle) + 9_000) as i32, 0],
            System::Spherical => [angle as i32, 0],
        };
        Direction { system, values }
    }
}

/// The angle of (x, y) from (1, 0) towards (0, 1), to the nearest hundredth
/// of a degree; 0 for (0, 0).
fn angle_of(x: i32, y: i32) -> u32 {
    if (x, y) == (0, 0) {
        return 0;
    }
    // Within a quarter: how far the point (along, up) is turned.
    let (x, y) = (i64::from(x), i64::from(y));
    let (start, along, up) = match (x > 0, y > 0) {
        (true, false) if y == 0 => (0, x, 0),
        (true, true) => (0, x, y),
        (false, true) => (9_000, y, -x),
        (false, false) if x != 0 => (18_000, -x, -y),
        _ => (27_000, -y, x),
    };
    // Positive while the point is further round than `angle`.
    let beyond = |angle: u32| up * sine(angle + 9_000) - along * sine(angle);
    let (mut low, mut high) = (0, 9_000);
    while high - low > 1 {
        let middle = (low + high) / 2;
        if beyond(middle) >= 0 { low = middle } else { high = middle }
    }
    let nearest = if beyond(low).abs() <= beyond(high).abs() { low } else { high };
    (start + nearest) % CIRCLE
}

#[cfg(test)]
mod tests {
    extern crate std; // f64::sin
    use super::*;

    const SECOND: u64 = 1_000_000;

    fn effect(force: Force) -> Effect {
        Effect { force, duration: Some(1_000_000), gain: FULL, delay: 0, envelope: None }
    }

    fn wave(wave: Wave, period: u32) -> Effect {
        effect(Force::Periodic { wave, magnitude: FULL, offset: 0, phase: 0, period })
    }

    #[test]
    fn a_constant_force() {
        for level in [10_000, -10_000, i32::MIN] {
            let e = effect(Force::Constant(level));
            assert_eq!(e.strength(0, Some(1)), Some((65_535, 16_383)));
            assert_eq!(e.strength(SECOND - 1, Some(1)), Some((65_535, 16_383)));
            assert_eq!(e.strength(SECOND, Some(1)), None);
        }
        let half = Effect { gain: 5_000, ..effect(Force::Constant(5_000)) };
        assert_eq!(half.strength(0, Some(1)), Some((16_383, 4_095)));
    }

    #[test]
    fn times() {
        let e = Effect { delay: 500_000, ..effect(Force::Constant(10_000)) };
        assert_eq!(e.strength(499_999, Some(2)), Some((0, 0)));
        assert!(e.strength(500_000, Some(2)).unwrap().0 == 65_535);
        assert!(e.strength(2_499_999, Some(2)).is_some());
        assert_eq!(e.strength(2_500_000, Some(2)), None);
        assert!(e.strength(u64::MAX, None).is_some());
        assert_eq!(e.strength(500_000, Some(0)), None);
        let endless = Effect { duration: None, ..e };
        assert!(endless.strength(u64::MAX, Some(1)).is_some());
        let nothing = Effect { duration: Some(0), ..e };
        assert_eq!(nothing.strength(500_000, None), None);
    }

    #[test]
    fn ramps() {
        let e = effect(Force::Ramp(-10_000, 10_000));
        let low = |t| e.strength(t, Some(1)).unwrap().0;
        assert_eq!((low(0), low(SECOND / 4), low(SECOND / 2), low(3 * SECOND / 4)), (65_535, 32_767, 0, 32_767));
        let endless = Effect { duration: None, ..effect(Force::Ramp(5_000, 0)) };
        assert_eq!(endless.strength(u64::MAX, None).unwrap().0, 32_767);
    }

    #[test]
    fn envelopes() {
        let envelope = Some(Envelope { attack_level: 0, attack_time: 200_000, fade_level: 10_000, fade_time: 500_000 });
        let e = Effect { envelope, ..effect(Force::Constant(-5_000)) };
        let low = |t| e.strength(t, Some(2)).unwrap().0;
        assert_eq!((low(0), low(100_000), low(200_000), low(500_000), low(750_000)), (0, 16_383, 32_767, 32_767, 49_151));
        // Again with each iteration.
        assert_eq!((low(SECOND), low(SECOND + 100_000)), (0, 16_383));
        let endless = Effect { duration: None, ..e };
        assert_eq!(endless.strength(u64::MAX, None).unwrap().0, 32_767);
    }

    #[test]
    fn slow_and_fast_waves() {
        let slow = wave(Wave::Sine, 1_000_000);
        let low = |t| slow.strength(t, None).unwrap().0;
        assert_eq!((low(0), low(250_000), low(500_000), low(750_000)), (0, 65_535, 0, 65_535));
        assert!((32_700..32_800).contains(&low(83_333)));
        // A fast wave turns the light motor evenly.
        let fast = wave(Wave::Triangle, 20_000);
        for t in [0, 3_000, 5_000, 999_999] {
            assert_eq!(fast.strength(t, Some(1)), Some((16_383, 65_535)));
        }
        let never = wave(Wave::Square, 0);
        assert_eq!(never.strength(5, None), Some((16_383, 65_535)));
    }

    #[test]
    fn shapes() {
        let at = |w, angle| wave_at(w, angle) * 100 / ONE;
        assert_eq!([0, 9_000, 18_000, 27_000].map(|a| at(Wave::Triangle, a)), [0, 100, 0, -100]);
        assert_eq!([0, 9_000, 18_000, 27_000].map(|a| at(Wave::SawtoothUp, a)), [-100, -50, 0, 50]);
        assert_eq!([0, 9_000, 18_000, 27_000].map(|a| at(Wave::SawtoothDown, a)), [100, 50, 0, -50]);
        assert_eq!([0, 17_999, 18_000, 35_999].map(|a| at(Wave::Square, a)), [100, 100, -100, -100]);
        for w in [Wave::Square, Wave::Sine, Wave::Triangle, Wave::SawtoothUp, Wave::SawtoothDown] {
            assert!((0..CIRCLE).all(|a| wave_at(w, a).abs() <= ONE + 100));
        }
    }

    #[test]
    fn sines() {
        for a in 0..CIRCLE {
            let exact = (f64::from(a) / 100.0).to_radians().sin();
            assert!((sine(a) as f64 / ONE as f64 - exact).abs() < 5e-6, "{a}");
        }
    }

    #[test]
    fn mixing() {
        assert_eq!(mix([], FULL), (0, 0));
        assert_eq!(mix([(100, 200), (1, 2)], FULL), (101, 202));
        assert_eq!(mix([(60_000, 1), (60_000, 1)], FULL), (65_535, 2));
        assert_eq!(mix([(60_000, 0), (60_000, 0)], 5_000), (60_000, 0));
        assert_eq!(mix([(60_000, 9)], 0), (0, 0));
    }

    #[test]
    fn directions() {
        let from = |system, a, b| Direction { system, values: [a, b] };
        // North, east, south, west: polar 0, 90, 180, 270.
        for (polar, x, y) in [(0, 0, -1), (9_000, 1, 0), (18_000, 0, 1), (27_000, -1, 0), (4_500, 7, -7), (13_500, 3, 3)] {
            assert_eq!(from(System::Cartesian, x, y).to(System::Polar).values, [polar, 0]);
            let back = from(System::Polar, polar, 0).to(System::Cartesian).values;
            assert_eq!((back[0].signum(), back[1].signum()), (x.signum(), y.signum()));
        }
        assert_eq!(from(System::Spherical, 0, 0).to(System::Polar).values, [9_000, 0]);
        assert_eq!(from(System::Polar, -9_000, 0).to(System::Spherical).values, [18_000, 0]);
        assert_eq!(from(System::Spherical, 3_000, 0).to(System::Cartesian).values, [8_660, 5_000]);
        assert_eq!(from(System::Cartesian, 5, 9).to(System::Cartesian).values, [5, 9]);
        // Every hundredth of a degree there and back.
        for a in 0..CIRCLE as i32 {
            let c = from(System::Spherical, a, 0).to(System::Cartesian);
            let back = c.to(System::Spherical).values[0];
            let off = (back - a).rem_euclid(CIRCLE as i32);
            assert!(off <= 1 || off >= CIRCLE as i32 - 1, "{a} {back}");
        }
        for (x, y) in [(i32::MIN, i32::MIN), (i32::MAX, i32::MIN), (i32::MIN, 0), (0, i32::MAX), (0, 0)] {
            assert!(angle_of(x, y) < CIRCLE);
        }
    }
}
