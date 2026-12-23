//! An axis's range, dead zone and saturation, and a hat switch's angle:
//! from what the device says to what the program asked for.

/// Dead zone and saturation are parts of this (dinput.h's 0 to 10,000).
const WHOLE: u32 = 10_000;

/// How a program wants one axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Axis {
    /// The device's lowest and highest value.
    pub logical: (i32, i32),
    /// DIPROP_RANGE: what they become.
    pub range: (i32, i32),
    /// DIPROP_DEADZONE: how much of the way from the centre to an end still
    /// counts as the centre.
    pub deadzone: u32,
    /// DIPROP_SATURATION: how much of that way already counts as the end.
    pub saturation: u32,
    /// DIPROP_CALIBRATIONMODE: the device's own values, as they are.
    pub raw: bool,
}

impl Axis {
    pub const fn new(logical: (i32, i32)) -> Axis {
        Axis { logical, range: (0, 65_535), deadzone: 0, saturation: WHOLE, raw: false }
    }

    /// The program's value for the device's `value`: a straight line from
    /// the edge of the dead zone to where the axis is saturated, on both
    /// sides. The centre gives the middle of the range and both ends of the
    /// axis its ends, exactly; an axis whose logical and wanted ranges are
    /// the same is not changed at all. Values outside `logical` count as
    /// its ends.
    pub fn cook(&self, value: i32) -> i32 {
        if self.raw {
            return value;
        }
        let (low, high) = (i64::from(self.logical.0), i64::from(self.logical.1));
        let (first, last) = (i64::from(self.range.0), i64::from(self.range.1));
        // In half units, so that the centre of an even number of values
        // has a number too: the distance from it, of `whole` at the ends.
        let whole = (high - low).max(0);
        let away = (2 * i64::from(value) - low - high).clamp(-whole, whole);
        let part = |of: u32| whole * i64::from(of.min(WHOLE)) / i64::from(WHOLE);
        let (dead, full) = (part(self.deadzone), part(self.saturation));
        let span = first.abs_diff(last);
        let moved = match away.abs() {
            d if d <= dead => 0,
            d if d >= full => span,
            // Both factors are below 2^32.
            d => (d - dead) as u64 * span / (full - dead) as u64,
        } as i64;
        // Halves are rounded towards the middle.
        let middle = first + last;
        (if away < 0 && moved != 0 { -((moved - middle).div_euclid(2)) } else { (middle + moved).div_euclid(2) }) as i32
    }
}

/// A hat switch's value as DirectInput gives it: hundredths of degrees
/// clockwise from the top, `u32::MAX` while it is centred, which HID says
/// with a value outside the logical range.
pub fn pov(value: i32, logical: (i32, i32)) -> u32 {
    if value < logical.0 || value > logical.1 {
        return u32::MAX;
    }
    let positions = u64::from(logical.0.abs_diff(logical.1)) + 1;
    (u64::from(logical.0.abs_diff(value)) * 36_000 / positions) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(logical: (i32, i32), range: (i32, i32), deadzone: u32, saturation: u32) -> Axis {
        Axis { range, deadzone, saturation, ..Axis::new(logical) }
    }

    #[test]
    fn the_same_range_changes_nothing() {
        let a = Axis::new((0, 65_535));
        for v in 0..=65_535 {
            assert_eq!(a.cook(v), v);
        }
        let b = axis((-127, 127), (-127, 127), 0, 10_000);
        assert!((-127..=127).all(|v| b.cook(v) == v));
    }

    #[test]
    fn ends_and_centre() {
        let a = axis((0, 255), (-1000, 1000), 0, 10_000);
        assert_eq!((a.cook(0), a.cook(255)), (-1000, 1000));
        assert_eq!((a.cook(127), a.cook(128)), (-3, 3));
        assert_eq!((a.cook(-5), a.cook(300)), (-1000, 1000));
        let b = axis((-32_768, 32_767), (-10, 10), 0, 10_000);
        assert_eq!((b.cook(-32_768), b.cook(0), b.cook(32_767)), (-10, 0, 10));
    }

    #[test]
    fn dead_zone_and_saturation() {
        let a = axis((-100, 100), (-1000, 1000), 2_000, 9_000);
        for v in -20..=20 {
            assert_eq!(a.cook(v), 0);
        }
        assert_eq!((a.cook(21), a.cook(-21)), (14, -14));
        assert_eq!((a.cook(55), a.cook(-55)), (500, -500));
        assert_eq!((a.cook(89), a.cook(90), a.cook(-90)), (985, 1000, -1000));
        // The whole axis dead; everything but the centre saturated.
        let dead = axis((-100, 100), (-1000, 1000), 10_000, 10_000);
        assert_eq!((dead.cook(-100), dead.cook(100)), (0, 0));
        let full = axis((-100, 100), (-1000, 1000), 0, 0);
        assert_eq!((full.cook(-1), full.cook(0), full.cook(1)), (-1000, 0, 1000));
        // Saturated inside the dead zone: the dead zone wins.
        let both = axis((-100, 100), (-1000, 1000), 5_000, 2_000);
        assert_eq!((both.cook(50), both.cook(51)), (0, 1000));
    }

    #[test]
    fn never_steps_back_or_overflows() {
        let ranges = [(0, 65_535), (-1000, 1000), (-1, 0), (7, 7), (i32::MIN, i32::MAX)];
        let logicals = [(0, 255), (-32_768, 32_767), (i32::MIN, i32::MAX), (0, i32::MAX), (5, 5), (9, 3)];
        for range in ranges {
            for logical in logicals {
                for (deadzone, saturation) in [(0, 10_000), (1_234, 8_765), (0, 0), (10_000, 0), (u32::MAX, u32::MAX)] {
                    let a = axis(logical, range, deadzone, saturation);
                    let mut last = i32::MIN;
                    for v in (i64::from(i32::MIN)..=i64::from(i32::MAX)).step_by(9_999_991).chain([i64::from(i32::MAX)]) {
                        let now = a.cook(v as i32);
                        assert!(now >= last && now >= range.0 && now <= range.1, "{a:?} {v}");
                        last = now;
                    }
                }
            }
        }
    }

    #[test]
    fn raw_values_pass() {
        let a = Axis { raw: true, ..axis((0, 255), (0, 10), 5_000, 5_000) };
        assert_eq!(a.cook(200), 200);
    }

    #[test]
    fn hats() {
        let eight: [u32; 8] = core::array::from_fn(|i| pov(i as i32, (0, 7)));
        assert_eq!(eight, [0, 4_500, 9_000, 13_500, 18_000, 22_500, 27_000, 31_500]);
        assert_eq!((pov(1, (1, 4)), pov(4, (1, 4))), (0, 27_000));
        for v in [8, 15, -1, i32::MIN] {
            assert_eq!(pov(v, (0, 7)), u32::MAX);
        }
        assert_eq!(pov(i32::MAX, (i32::MIN + 1, i32::MAX)), 35_999);
    }
}
