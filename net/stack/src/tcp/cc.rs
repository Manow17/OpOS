//! Congestion control behind an interface: [`Congestion`] is what a
//! connection asks and tells. [`Cubic`] is RFC 9438's CUBIC (Windows's
//! default) in fixed point, its slow start HyStart++ (RFC 9406); [`Reno`]
//! is RFC 5681's slow start and congestion avoidance, kept for the tests
//! and as the simplest controller behind the interface.
//!
//! The connection keeps the sequence numbers and decides when a loss is
//! detected, when recovery starts and ends, and the window during
//! recovery (proportional rate reduction, RFC 6937, sets it through
//! [`Congestion::set_cwnd`]); the controller keeps the window and the
//! threshold and decides how they grow and how far they fall. Everything
//! is in bytes and microseconds, in integers (the kernel has no floating
//! point).

/// What an acknowledgment of new data tells the controller.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ack {
    pub now: u64,
    /// New bytes acknowledged (cumulatively or by SACK).
    pub acked: u32,
    pub mss: u32,
    /// A round-trip time measured by this ACK (µs), if it gave one.
    pub rtt: Option<u64>,
    /// The smoothed round-trip time (µs), once there is one.
    pub srtt: Option<u64>,
    /// SND.UNA after the ACK, and the highest sequence number sent (the
    /// end of the current round for HyStart++).
    pub snd_una: u32,
    pub snd_max: u32,
}

/// The connection's side of the interface.
pub trait Congestion: Send {
    /// The congestion window (bytes the connection may have in flight).
    fn cwnd(&self) -> u32;
    fn ssthresh(&self) -> u32;
    /// New data was acknowledged outside recovery: the window grows.
    fn on_ack(&mut self, a: &Ack);
    /// A loss was detected and recovery begins: the threshold falls (the
    /// window follows it under PRR, through [`set_cwnd`](Self::set_cwnd)).
    fn on_congestion(&mut self, now: u64, flight: u32, mss: u32);
    /// The window during recovery.
    fn set_cwnd(&mut self, cwnd: u32);
    /// Recovery is over: the window is the threshold.
    fn on_recovery_end(&mut self, now: u64, mss: u32);
    /// The retransmission timer expired with `flight` bytes outstanding.
    fn on_timeout(&mut self, now: u64, flight: u32, mss: u32);
    /// The name, for listings.
    fn name(&self) -> &'static str;
    /// Where it is: "slow start", "conservative slow start" (HyStart++)
    /// or "avoidance".
    fn phase(&self) -> &'static str;
}

/// RFC 6928's initial window: min(10 MSS, max(2 MSS, 14,600 bytes)), the
/// ten segments Windows starts with.
pub fn initial_window(mss: u32) -> u32 {
    (10 * mss).min((2 * mss).max(14_600))
}

/// The window after a timeout: one segment (RFC 5681 3.1's loss window).
fn loss_window(mss: u32) -> u32 {
    mss
}

// ----------------------------------------------------------------- Reno ----

/// RFC 5681: slow start (counting bytes, at most one segment per ACK) and
/// congestion avoidance, ssthresh half the flight on a loss.
pub struct Reno {
    cwnd: u32,
    ssthresh: u32,
    /// Bytes acknowledged towards the next segment of growth in
    /// congestion avoidance (RFC 5681 3.1's byte counting).
    acked_ca: u32,
}

impl Reno {
    pub fn new(mss: u32) -> Reno {
        // The initial ssthresh "may be arbitrarily high" (3.1).
        Reno { cwnd: initial_window(mss), ssthresh: u32::MAX, acked_ca: 0 }
    }
}

fn half_flight(flight: u32, mss: u32) -> u32 {
    // Equation (4): max(FlightSize / 2, 2 * SMSS).
    (flight / 2).max(2 * mss)
}

impl Congestion for Reno {
    fn cwnd(&self) -> u32 {
        self.cwnd
    }

    fn ssthresh(&self) -> u32 {
        self.ssthresh
    }

    fn on_ack(&mut self, a: &Ack) {
        if self.cwnd < self.ssthresh {
            // Slow start: at most one segment per ACK (equation 2).
            self.cwnd = self.cwnd.saturating_add(a.acked.min(a.mss));
        } else {
            // Congestion avoidance: one segment per window of bytes.
            self.acked_ca = self.acked_ca.saturating_add(a.acked);
            if self.acked_ca >= self.cwnd {
                self.acked_ca -= self.cwnd;
                self.cwnd = self.cwnd.saturating_add(a.mss);
            }
        }
    }

    fn on_congestion(&mut self, _now: u64, flight: u32, mss: u32) {
        self.ssthresh = half_flight(flight, mss);
        self.acked_ca = 0;
    }

    fn set_cwnd(&mut self, cwnd: u32) {
        self.cwnd = cwnd;
    }

    fn on_recovery_end(&mut self, _now: u64, mss: u32) {
        self.cwnd = self.ssthresh.max(mss);
    }

    fn on_timeout(&mut self, _now: u64, flight: u32, mss: u32) {
        self.ssthresh = half_flight(flight, mss);
        self.cwnd = loss_window(mss);
        self.acked_ca = 0;
    }

    fn name(&self) -> &'static str {
        "reno"
    }

    fn phase(&self) -> &'static str {
        if self.cwnd < self.ssthresh { "slow start" } else { "avoidance" }
    }
}

// ------------------------------------------------------------ HyStart++ ----

/// RFC 9406's constants (section 4.3), in µs.
pub const MIN_RTT_THRESH: u64 = 4_000;
pub const MAX_RTT_THRESH: u64 = 16_000;
pub const MIN_RTT_DIVISOR: u64 = 8;
pub const N_RTT_SAMPLE: u32 = 8;
pub const CSS_GROWTH_DIVISOR: u32 = 4;
pub const CSS_ROUNDS: u32 = 5;
/// The largest growth per ACK in segments: L, 8 without pacing.
pub const L_SEGMENTS: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hy {
    /// Slow start, watching each round's smallest RTT.
    SlowStart,
    /// Conservative slow start: a quarter of the growth, CSS_ROUNDS rounds.
    Css { rounds: u32, baseline: u64 },
    /// Done (a loss, or CSS ran its rounds): HyStart++ is not used again
    /// in this connection (RFC 9406 4.2: only the initial slow start).
    Off,
}

/// HyStart++'s state (RFC 9406 4.2).
#[derive(Clone, Copy, Debug)]
pub struct HyStart {
    pub state: Hy,
    /// The round ends when SND.UNA reaches this.
    window_end: Option<u32>,
    last_round_min: u64,
    current_round_min: u64,
    samples: u32,
}

impl Default for HyStart {
    fn default() -> HyStart {
        HyStart { state: Hy::SlowStart, window_end: None, last_round_min: u64::MAX, current_round_min: u64::MAX, samples: 0 }
    }
}

impl HyStart {
    /// One ACK in slow start: returns the growth to apply (bytes), and
    /// whether slow start should end now (CSS ran its rounds).
    fn on_ack(&mut self, a: &Ack) -> (u32, bool) {
        let full = a.acked.min(L_SEGMENTS * a.mss);
        if self.state == Hy::Off {
            return (full, false);
        }
        // A new round: SND.UNA has passed the end of the last one.
        let new_round = self.window_end.is_none_or(|e| super::seg::ge(a.snd_una, e));
        if new_round {
            self.last_round_min = self.current_round_min;
            self.current_round_min = u64::MAX;
            self.samples = 0;
            self.window_end = Some(a.snd_max);
            if let Hy::Css { rounds, baseline } = self.state {
                if rounds + 1 >= CSS_ROUNDS {
                    self.state = Hy::Off;
                    return (full / CSS_GROWTH_DIVISOR, true);
                }
                self.state = Hy::Css { rounds: rounds + 1, baseline };
            }
        }
        if let Some(r) = a.rtt {
            self.current_round_min = self.current_round_min.min(r);
            self.samples += 1;
        }
        let enough = self.samples >= N_RTT_SAMPLE && self.current_round_min != u64::MAX;
        match self.state {
            Hy::SlowStart => {
                if enough && self.last_round_min != u64::MAX {
                    let thresh = (self.last_round_min / MIN_RTT_DIVISOR).clamp(MIN_RTT_THRESH, MAX_RTT_THRESH);
                    if self.current_round_min >= self.last_round_min.saturating_add(thresh) {
                        self.state = Hy::Css { rounds: 0, baseline: self.current_round_min };
                        return (full / CSS_GROWTH_DIVISOR, false);
                    }
                }
                (full, false)
            }
            Hy::Css { baseline, .. } => {
                if enough && self.current_round_min < baseline {
                    // The RTT went down again: a false alarm, back to slow
                    // start.
                    self.state = Hy::SlowStart;
                    return (full, false);
                }
                (full / CSS_GROWTH_DIVISOR, false)
            }
            Hy::Off => (full, false),
        }
    }
}

// ---------------------------------------------------------------- CUBIC ----

/// β_cubic = 0.7 and C = 0.4 (RFC 9438 4.6 and 5), as fractions.
const BETA_NUM: u64 = 7;
const BETA_DEN: u64 = 10;
const C_NUM: i128 = 4;
const C_DEN: i128 = 10;
/// α_cubic = 3 (1 - β) / (1 + β) = 9/17 (4.3).
const ALPHA_NUM: u64 = 9;
const ALPHA_DEN: u64 = 17;
const US: i128 = 1_000_000;

/// The integer cube root of `x` (the largest r with r³ <= x).
pub fn cbrt(x: u128) -> u64 {
    let (mut lo, mut hi) = (0u64, 1u64 << 42);
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let m = u128::from(mid);
        if m * m * m <= x {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

/// CUBIC (RFC 9438) with HyStart++ (RFC 9406) as its slow start.
pub struct Cubic {
    cwnd: u32,
    ssthresh: u32,
    /// W_max: the window before the last reduction (bytes).
    w_max: u32,
    /// K (µs): when W_cubic reaches W_max again.
    k_us: u64,
    /// t_epoch: when this stage of congestion avoidance began.
    epoch: Option<u64>,
    cwnd_epoch: u32,
    /// W_est, the Reno-friendly window (4.3), and its remainder.
    w_est: u32,
    est_rem: u64,
    /// The remainder of growth towards the target (bytes x cwnd).
    grow_rem: u64,
    /// The next stage starts after a timeout (4.8: K = 0, W_max = cwnd).
    after_timeout: bool,
    pub hystart: HyStart,
}

impl Cubic {
    pub fn new(mss: u32) -> Cubic {
        Cubic {
            cwnd: initial_window(mss),
            ssthresh: u32::MAX,
            w_max: 0,
            k_us: 0,
            epoch: None,
            cwnd_epoch: 0,
            w_est: 0,
            est_rem: 0,
            grow_rem: 0,
            after_timeout: false,
            hystart: HyStart::default(),
        }
    }

    pub fn w_max(&self) -> u32 {
        self.w_max
    }

    pub fn k_us(&self) -> u64 {
        self.k_us
    }

    /// W_cubic(t) (Figure 1) in bytes, `t` µs into the epoch:
    /// C (t - K)³ + W_max, with W in segments of `mss` and t in seconds.
    pub fn w_cubic(&self, t_us: u64, mss: u32) -> u64 {
        let d = (i128::from(t_us) - i128::from(self.k_us)).clamp(-(1 << 34), 1 << 34);
        let w = i128::from(self.w_max) + C_NUM * d * d * d * i128::from(mss) / (C_DEN * US * US * US);
        w.clamp(0, i128::from(u32::MAX)) as u64
    }

    /// The start of a stage of congestion avoidance (4.2, 4.3, 4.8).
    fn start_epoch(&mut self, now: u64, mss: u32) {
        self.epoch = Some(now);
        self.cwnd_epoch = self.cwnd;
        self.w_est = self.cwnd;
        self.est_rem = 0;
        self.grow_rem = 0;
        if self.after_timeout || self.cwnd >= self.w_max {
            // K = 0 and W_max the window now (after a timeout, or above
            // the last maximum).
            self.after_timeout = false;
            self.w_max = self.cwnd;
            self.k_us = 0;
        } else {
            // K = cbrt((W_max - cwnd_epoch) / C) (equation 2), in µs.
            let segs_x_c = u128::from(self.w_max - self.cwnd_epoch) * (C_DEN as u128) * (US as u128).pow(3) / (u128::from(mss.max(1)) * C_NUM as u128);
            self.k_us = cbrt(segs_x_c);
        }
    }

    fn avoidance(&mut self, a: &Ack) {
        let epoch = match self.epoch {
            Some(e) => e,
            None => {
                self.start_epoch(a.now, a.mss);
                a.now
            }
        };
        let cwnd = u64::from(self.cwnd.max(1));
        // The Reno-friendly window grows by α per window of bytes (α 1
        // once it passes W_max, 4.3).
        let (an, ad) = if self.w_est >= self.w_max { (1, 1) } else { (ALPHA_NUM, ALPHA_DEN) };
        self.est_rem += an * u64::from(a.acked) * u64::from(a.mss);
        let inc = self.est_rem / (ad * cwnd);
        self.est_rem -= inc * ad * cwnd;
        self.w_est = self.w_est.saturating_add(inc.min(u64::from(u32::MAX)) as u32);
        // The target is W_cubic one RTT ahead, between cwnd and 1.5 cwnd
        // (4.2).
        let t = a.now.saturating_sub(epoch) + a.srtt.or(a.rtt).unwrap_or(0);
        let w_cubic_now = self.w_cubic(a.now.saturating_sub(epoch), a.mss);
        if w_cubic_now < u64::from(self.w_est) {
            // The Reno-friendly region.
            self.cwnd = self.cwnd.max(self.w_est);
            return;
        }
        let target = self.w_cubic(t, a.mss).clamp(cwnd, cwnd * 3 / 2);
        // cwnd += (target - cwnd) / cwnd for each segment acknowledged,
        // in bytes.
        self.grow_rem += (target - cwnd) * u64::from(a.acked);
        let inc = self.grow_rem / cwnd;
        self.grow_rem -= inc * cwnd;
        self.cwnd = self.cwnd.saturating_add(inc.min(u64::from(u32::MAX)) as u32);
    }
}

impl Congestion for Cubic {
    fn cwnd(&self) -> u32 {
        self.cwnd
    }

    fn ssthresh(&self) -> u32 {
        self.ssthresh
    }

    fn on_ack(&mut self, a: &Ack) {
        if self.cwnd < self.ssthresh {
            let (grow, done) = if self.ssthresh == u32::MAX {
                self.hystart.on_ack(a)
            } else {
                // Slow start after a timeout: RFC 5681's, with L.
                (a.acked.min(L_SEGMENTS * a.mss), false)
            };
            self.cwnd = self.cwnd.saturating_add(grow);
            if done {
                // CSS ran its rounds: congestion avoidance from here.
                self.ssthresh = self.cwnd;
            }
            return;
        }
        self.avoidance(a);
    }

    fn on_congestion(&mut self, _now: u64, flight: u32, mss: u32) {
        // 4.6 and 4.7: fast convergence lowers W_max when the window is
        // below the last maximum; ssthresh = cwnd * β (the flight when the
        // window was not used, RFC 7661's caution).
        let w = self.cwnd.min(flight.max(mss));
        self.w_max = if w < self.w_max { (u64::from(w) * (BETA_DEN + BETA_NUM) / (2 * BETA_DEN)) as u32 } else { w };
        self.ssthresh = ((u64::from(w) * BETA_NUM / BETA_DEN) as u32).max(2 * mss);
        self.epoch = None;
        self.hystart.state = Hy::Off;
    }

    fn set_cwnd(&mut self, cwnd: u32) {
        self.cwnd = cwnd;
    }

    fn on_recovery_end(&mut self, _now: u64, mss: u32) {
        self.cwnd = self.ssthresh.max(mss);
        self.epoch = None;
    }

    fn on_timeout(&mut self, _now: u64, flight: u32, mss: u32) {
        // 4.8: ssthresh by β as for a loss; the window is one segment; the
        // next stage of avoidance starts with K = 0.
        let w = self.cwnd.min(flight.max(mss));
        self.ssthresh = ((u64::from(w) * BETA_NUM / BETA_DEN) as u32).max(2 * mss);
        self.cwnd = loss_window(mss);
        self.epoch = None;
        self.after_timeout = true;
        self.hystart.state = Hy::Off;
    }

    fn name(&self) -> &'static str {
        "cubic"
    }

    fn phase(&self) -> &'static str {
        match self.hystart.state {
            _ if self.cwnd >= self.ssthresh => "avoidance",
            Hy::Css { .. } => "conservative slow start",
            _ => "slow start",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ack(now: u64, acked: u32, mss: u32) -> Ack {
        Ack { now, acked, mss, ..Ack::default() }
    }

    #[test]
    fn reno_slow_start_then_avoidance() {
        let mss = 1000;
        let mut c = Reno::new(mss);
        assert_eq!(c.cwnd(), 10_000);
        // One segment per ACK while below ssthresh, however much it acks.
        c.on_ack(&ack(0, 5000, mss));
        assert_eq!(c.cwnd(), 11_000);
        c.on_timeout(0, 10_000, mss);
        assert_eq!((c.cwnd(), c.ssthresh()), (1000, 5000));
        for _ in 0..4 {
            c.on_ack(&ack(0, 1000, mss));
        }
        assert_eq!(c.cwnd(), 5000);
        // Avoidance: a window's worth of bytes grows it by one segment.
        c.on_ack(&ack(0, 4000, mss));
        assert_eq!(c.cwnd(), 5000);
        c.on_ack(&ack(0, 1000, mss));
        assert_eq!(c.cwnd(), 6000);
        // A loss halves the flight; recovery's end sets the window to it.
        c.on_congestion(0, 20_000, mss);
        assert_eq!(c.ssthresh(), 10_000);
        c.on_recovery_end(0, mss);
        assert_eq!(c.cwnd(), 10_000);
        c.on_congestion(0, 1000, mss);
        assert_eq!(c.ssthresh(), 2000);
    }

    #[test]
    fn initial_windows_are_rfc_6928s() {
        assert_eq!(initial_window(1460), 14_600);
        assert_eq!(initial_window(1000), 10_000);
        assert_eq!(initial_window(536), 5360);
        assert_eq!(initial_window(4000), 14_600);
        assert_eq!(initial_window(9000), 18_000);
        assert_eq!(initial_window(65_495), 130_990);
    }

    #[test]
    fn cube_roots() {
        for x in [0u64, 1, 2, 7, 8, 26, 27, 1000, 999_999, 1_000_000, 123_456_789] {
            let r = cbrt(u128::from(x));
            assert!(u128::from(r).pow(3) <= u128::from(x) && u128::from(r + 1).pow(3) > u128::from(x), "{x}: {r}");
        }
        assert_eq!(cbrt(10u128.pow(27)), 1_000_000_000);
    }

    /// RFC 9438's equations in floating point, for comparison.
    fn k_float(w_max: f64, cwnd_epoch: f64) -> f64 {
        ((w_max - cwnd_epoch) / 0.4).cbrt()
    }

    #[test]
    fn cubic_follows_the_rfcs_equation() {
        let mss = 1460u32;
        let mut c = Cubic::new(mss);
        // A loss at 100 segments: W_max 100, ssthresh 70.
        c.set_cwnd(100 * mss);
        c.on_congestion(0, 100 * mss, mss);
        assert_eq!((c.w_max(), c.ssthresh()), (100 * mss, 70 * mss));
        c.on_recovery_end(0, mss);
        assert_eq!(c.cwnd(), 70 * mss);
        // The epoch starts with the first ACK after recovery: K from
        // equation 2.
        let srtt = 100_000;
        let mut now = 1_000_000;
        c.on_ack(&Ack { now, acked: mss, mss, rtt: Some(srtt), srtt: Some(srtt), ..Ack::default() });
        let k = k_float(100.0, 70.0);
        assert!((c.k_us() as f64 / 1e6 - k).abs() < 1e-6, "K {} against {k}", c.k_us());
        // W_cubic(t) against the equation, every 100 ms for 8 s.
        for step in 0..80u64 {
            let t = step * 100_000;
            let want = 0.4 * (t as f64 / 1e6 - k).powi(3) + 100.0;
            let got = c.w_cubic(t, mss) as f64 / f64::from(mss);
            assert!((got - want).abs() < 0.01 || want < 0.0, "t {t}: {got} against {want}");
        }
        // The window driven by ACKs (one per segment, every RTT a window's
        // worth) follows W_cubic(t + RTT) within a segment or two, and
        // passes W_max near K.
        let mut at_k = 0.0;
        while now < 1_000_000 + 8_000_000 {
            let segs = c.cwnd() / mss;
            for _ in 0..segs {
                now += srtt / u64::from(segs.max(1));
                c.on_ack(&Ack { now, acked: mss, mss, rtt: Some(srtt), srtt: Some(srtt), ..Ack::default() });
            }
            let t = (now - 1_000_000) as f64 / 1e6;
            let w = f64::from(c.cwnd()) / f64::from(mss);
            let cubic = 0.4 * (t + 0.1 - k).powi(3) + 100.0;
            if (t - k).abs() < 0.1 {
                at_k = w;
            }
            // Between W_cubic(t) (the window cannot run ahead of the
            // target) and the target, or the Reno-friendly window.
            assert!(w <= cubic.max(70.0) * 1.5 + 2.0, "t {t}: window {w} past the target {cubic}");
        }
        assert!((at_k - 100.0).abs() < 3.0, "at K the window is {at_k} segments");
        assert_eq!(c.phase(), "avoidance");
    }

    #[test]
    fn cubic_fast_convergence_and_timeouts() {
        let mss = 1000;
        let mut c = Cubic::new(mss);
        c.set_cwnd(100_000);
        c.on_congestion(0, 100_000, mss);
        assert_eq!(c.w_max(), 100_000);
        // A second loss below the last maximum: W_max = cwnd (1 + β) / 2.
        c.set_cwnd(80_000);
        c.on_congestion(0, 80_000, mss);
        assert_eq!((c.w_max(), c.ssthresh()), (68_000, 56_000));
        // A timeout: one segment, ssthresh by β, then slow start and an
        // epoch with K = 0.
        c.on_recovery_end(0, mss);
        c.on_timeout(0, 56_000, mss);
        assert_eq!((c.cwnd(), c.ssthresh()), (1000, 39_200));
        while c.cwnd() < c.ssthresh() {
            c.on_ack(&ack(0, 1000, mss));
        }
        assert_eq!(c.cwnd(), 40_000);
        c.on_ack(&Ack { now: 5, acked: 1000, mss, srtt: Some(10_000), ..Ack::default() });
        assert_eq!((c.k_us(), c.w_max()), (0, 40_000));
    }

    #[test]
    fn cubic_is_reno_friendly_at_short_rtts() {
        // At 1 ms the cubic curve is flat for seconds; W_est grows by α per
        // window and wins.
        let mss = 1000;
        let mut c = Cubic::new(mss);
        c.set_cwnd(100_000);
        c.on_congestion(0, 100_000, mss);
        c.on_recovery_end(0, mss);
        let mut now = 0;
        for _ in 0..200 {
            for _ in 0..c.cwnd() / mss {
                now += 10;
                c.on_ack(&Ack { now, acked: mss, mss, rtt: Some(1000), srtt: Some(1000), ..Ack::default() });
            }
        }
        // 200 windows at α = 9/17 a window (then 1 past W_max): well past
        // 70 + 9/17 * 30 ~ 86 and on towards W_max and beyond.
        assert!(c.cwnd() > 100_000, "{}", c.cwnd());
    }

    #[test]
    fn hystart_leaves_slow_start_when_the_rtt_grows() {
        let mss = 1000;
        let mut c = Cubic::new(mss);
        let mut una = 0u32;
        let mut now = 0;
        // Round after round: a window's worth of ACKs, one per segment;
        // the round ends with the last of them (SND.NXT at its start just
        // beyond them).
        let round = |c: &mut Cubic, rtt: u64, una: &mut u32, now: &mut u64| {
            let segs = c.cwnd() / mss;
            let end = *una + segs * mss + 1;
            for _ in 0..segs {
                *una += mss;
                *now += 100;
                c.on_ack(&Ack { now: *now, acked: mss, mss, rtt: Some(rtt), srtt: Some(rtt), snd_una: *una, snd_max: end });
            }
        };
        for _ in 0..3 {
            round(&mut c, 10_000, &mut una, &mut now);
        }
        assert_eq!(c.hystart.state, Hy::SlowStart);
        assert_eq!(c.cwnd(), 80_000);
        // The RTT rises by more than max(4 ms, 10/8 ms): conservative slow
        // start, a quarter of the growth.
        round(&mut c, 15_000, &mut una, &mut now);
        assert!(matches!(c.hystart.state, Hy::Css { .. }), "{:?}", c.hystart.state);
        let before = c.cwnd();
        round(&mut c, 15_000, &mut una, &mut now);
        assert!(c.cwnd() - before <= before / 4 + mss, "{} to {}", before, c.cwnd());
        // Five rounds of CSS: avoidance, ssthresh the window.
        for _ in 0..5 {
            round(&mut c, 15_000, &mut una, &mut now);
        }
        assert_eq!(c.hystart.state, Hy::Off);
        assert_eq!(c.ssthresh(), c.cwnd().min(c.ssthresh()));
        assert_eq!(c.phase(), "avoidance");
    }

    #[test]
    fn hystart_goes_back_to_slow_start_after_a_false_alarm() {
        let mut h = HyStart::default();
        let mss = 1000;
        let mut una = 0;
        // One round of `n` ACKs at `rtt`.
        let mut feed = |h: &mut HyStart, rtt: u64, n: u32| {
            let end = una + n * mss + 1;
            for _ in 0..n {
                una += mss;
                h.on_ack(&Ack { now: 0, acked: mss, mss, rtt: Some(rtt), srtt: None, snd_una: una, snd_max: end });
            }
        };
        feed(&mut h, 20_000, 9);
        feed(&mut h, 20_000, 9);
        feed(&mut h, 25_000, 9);
        assert!(matches!(h.state, Hy::Css { .. }));
        feed(&mut h, 19_000, 9);
        assert_eq!(h.state, Hy::SlowStart);
        // Growth per ACK is at most L segments.
        let (g, _) = h.on_ack(&Ack { now: 0, acked: 20 * mss, mss, rtt: None, srtt: None, snd_una: una, snd_max: una });
        assert_eq!(g, 8 * mss);
    }
}
