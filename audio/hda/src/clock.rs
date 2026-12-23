//! Where a playing stream is, from what the controller says now and then.
//!
//! A controller tells its place in the cyclic buffer, not how often it went
//! round, and the place moves in lumps: by its FIFO's size on hardware, by
//! milliseconds in QEMU. [`Clock`] counts the rounds and lets the position
//! run evenly between two readings. The position it gives
//!
//! * never passes what the device has fetched (whoever fills the buffer
//!   clears what lies behind it),
//! * never lies before a period whose end was reported, and
//! * never goes back.
//!
//! A machine that stood still for longer than the ring lasts cannot tell how
//! often the device went round meanwhile: hardware goes on, QEMU's device
//! waits at the end of a period until its interrupt was handled. Such rounds
//! are not counted. They brought nothing new to be heard, and the place in
//! the ring stays right.
//!
//! Times are in nanoseconds, positions in frames.

/// Bits of the fractions of a frame.
const FRACTION: u32 = 16;

pub struct Clock {
    rate: u64,
    period: u64,
    ring: u64,
    /// Frames the device may be behind when it says that a period ended:
    /// they are on their way through its FIFO.
    slack: u64,
    /// The last reading: the place in the ring, and all the frames that makes.
    place: u64,
    total: u64,
    /// Periods whose end was reported.
    periods: u64,
    /// The last position given, in 2^-FRACTION frames, and when.
    given: u64,
    given_at: u64,
    running: bool,
}

impl Clock {
    /// A stopped stream of `periods` periods of `period` frames, for a
    /// device whose FIFO holds `fifo` frames.
    pub fn new(rate: u32, period: u32, periods: u32, fifo: u32) -> Clock {
        let period = u64::from(period.max(1));
        Clock {
            rate: u64::from(rate),
            period,
            ring: period * u64::from(periods.max(1)),
            slack: (u64::from(fifo) + 8).min(period / 2),
            place: 0,
            total: 0,
            periods: 0,
            given: 0,
            given_at: 0,
            running: false,
        }
    }

    pub fn running(&self) -> bool {
        self.running
    }

    /// The device's last known place in the ring, in frames.
    pub fn place(&self) -> u64 {
        self.place
    }

    pub fn start(&mut self, now: u64) {
        self.running = true;
        self.given_at = now;
    }

    /// The device has stopped (and was read once more since).
    pub fn stop(&mut self) {
        self.running = false;
    }

    /// Frames in the time from `from` to `now`, in 2^-FRACTION.
    fn frames(&self, from: u64, now: u64) -> u64 {
        let ns = u128::from(now.saturating_sub(from));
        u64::try_from((ns * u128::from(self.rate) << FRACTION) / 1_000_000_000).unwrap_or(u64::MAX)
    }

    /// A reading: the device was `place` frames into the ring (its whole
    /// length counts as 0, 3.3.37).
    pub fn read(&mut self, place: u64) {
        let place = place % self.ring;
        self.total += (place + self.ring - self.place) % self.ring;
        self.place = place;
    }

    /// The device said (since the last call) that a period ended, and was
    /// read after that: how many have ended that were not reported yet.
    pub fn ended(&mut self) -> u64 {
        let new = ((self.total + self.slack) / self.period).saturating_sub(self.periods);
        self.periods += new;
        new
    }

    /// The position at `now`. It goes on from the last one given at the
    /// stream's rate and 1/64 faster, so that it catches up with a device
    /// whose clock is the faster one, and waits at what the device has
    /// fetched.
    pub fn position(&mut self, now: u64) -> u64 {
        let reported = self.periods * self.period;
        let fetched = self.total.max(reported) << FRACTION;
        let run = self.frames(self.given_at, now);
        let there = if self.running { self.given.saturating_add(run).saturating_add(run / 64) } else { fetched };
        self.given = there.min(fetched).max(reported << FRACTION).max(self.given);
        self.given_at = now;
        self.given >> FRACTION
    }
}

#[cfg(test)]
mod tests {
    use super::Clock;

    /// Numbers that look random and are the same each time.
    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }

    const MS: u64 = 1_000_000;

    /// A device that fetches lumps of `lump` frames at `rate` frames a
    /// second by its own clock.
    fn fetched(rate: u64, lump: u64, now: u64) -> u64 {
        now * rate / 1_000_000_000 / lump * lump
    }

    /// The rules of the module's documentation, for devices with small and
    /// large lumps and clocks a little off, asked at uneven times.
    #[test]
    fn follows_the_device() {
        let mut rng = Rng(0x1234_5678_9ABC_DEF1);
        for case in 0..400 {
            let rate = [44_100, 48_000, 96_000, 192_000][case % 4];
            let (period, periods) = ([441u32, 480, 960, 192][case % 4], 2 + rng.below(15) as u32);
            let (lump, off) = (1 + rng.below(u64::from(period)), rng.below(400));
            // Up to 200 millionths slower or faster than the TSC.
            let device = |now| fetched(rate, lump, now) * (1_000_000 + off - 200) / 1_000_000;
            let ring = u64::from(period * periods);
            let mut c = Clock::new(rate as u32, period, periods, 0);
            c.start(0);
            let (mut now, mut last, mut reported, mut most) = (0, 0, 0, 0);
            while now < 2_000 * MS {
                now += 1 + rng.below(ring * 1_000_000_000 / rate / 3);
                let real = device(now);
                c.read(if real % ring == 0 && real != 0 { ring } else { real % ring });
                if real / u64::from(period) > reported {
                    reported += c.ended();
                }
                let at = c.position(now);
                assert!(at >= last, "case {case}: back from {last} to {at}");
                assert!(at <= real.max(reported * u64::from(period)), "case {case}: {at} is past {real}");
                assert!(at >= reported * u64::from(period), "case {case}: {at} is before period {reported}");
                last = at;
                most = most.max(real - at.min(real));
            }
            // At most a lump behind, and what the first one left.
            assert!(most <= 2 * lump + u64::from(period), "case {case}: {most} frames behind, lumps of {lump}");
            c.read(device(now) % ring);
            c.stop();
            assert_eq!(c.position(now), device(now).max(reported * u64::from(period)), "case {case}");
        }
    }

    #[test]
    fn runs_evenly_between_lumps() {
        // Lumps of 5 ms, asked every 100 us: no step may be much more than
        // 100 us' worth once the first lumps are behind.
        let mut c = Clock::new(48_000, 480, 4, 0);
        c.start(0);
        let mut last = 0;
        for i in 1..20_000u64 {
            let now = i * MS / 10;
            let real = fetched(48_000, 240, now);
            c.read(real % 1920);
            let at = c.position(now);
            if i > 200 {
                assert!(at - last <= 6, "a step of {} frames at {now} ns", at - last);
            }
            last = at;
        }
    }

    #[test]
    fn asked_without_pause_it_still_moves() {
        // Every 50 ns is a 400th of a frame: fractions must add up.
        let mut c = Clock::new(48_000, 480, 4, 0);
        c.start(0);
        c.read(480);
        let mut now = 1;
        while now < 9 * MS {
            now += 50;
            c.position(now);
        }
        let at = c.position(now);
        assert!((430..=440).contains(&at), "{at}");
    }

    #[test]
    fn rounds_nobody_saw_do_not_count() {
        // An hour without a reading, and the device 100 frames further: that
        // is all that is known to have been played.
        let mut c = Clock::new(48_000, 480, 4, 0);
        c.start(0);
        c.read(1_000);
        assert_eq!(c.position(3_600_000 * MS), 1_000);
        c.read(1_100);
        assert_eq!((c.position(7_200_000 * MS), c.ended()), (1_100, 2));
    }

    #[test]
    fn a_period_ends_when_its_last_frames_are_in_the_fifo() {
        let mut c = Clock::new(48_000, 480, 4, 48);
        c.start(0);
        c.read(440);
        assert_eq!(c.ended(), 1);
        assert_eq!(c.position(9 * MS), 480);
        // The device catches up; nothing is reported twice.
        c.read(500);
        assert_eq!(c.ended(), 0);
        c.read(1910);
        assert_eq!(c.ended(), 3);
        c.read(1920);
        assert_eq!((c.ended(), c.total), (0, 1920));
    }

    #[test]
    fn stops_and_goes_on() {
        let mut c = Clock::new(48_000, 480, 4, 0);
        c.start(0);
        c.read(480);
        c.read(700);
        c.stop();
        assert_eq!(c.position(15 * MS), 700);
        assert_eq!(c.position(5_000 * MS), 700);
        // An hour later: the time spent stopped counts for nothing.
        c.start(3_600_000 * MS);
        assert_eq!(c.position(3_600_000 * MS), 700);
        c.read(748);
        assert_eq!(c.total, 748);
        assert!((740..=748).contains(&c.position(3_600_001 * MS)));
    }

    #[test]
    fn nothing_overflows() {
        let mut c = Clock::new(u32::MAX, u32::MAX, u32::MAX, u32::MAX);
        c.start(0);
        c.read(u64::MAX);
        let _ = (c.ended(), c.position(u64::MAX / 4));
        let mut c = Clock::new(0, 0, 0, 0);
        c.start(5);
        c.read(7);
        assert_eq!((c.ended(), c.position(1)), (0, 0));
    }
}
