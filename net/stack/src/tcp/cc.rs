//! Congestion control behind an interface: [`Congestion`] is what a
//! connection asks and tells; [`Reno`] is RFC 5681's slow start and
//! congestion avoidance with fast retransmit and fast recovery, recovery
//! ending as RFC 6582 (NewReno) says. Piece 4 adds CUBIC (RFC 9438) with
//! HyStart++, PRR and RACK-TLP behind the same interface.
//!
//! The connection keeps the sequence numbers (when recovery starts and
//! ends, which segment to send again); the controller keeps the window.
//! Everything is in bytes, in integers (the kernel has no floating point).

/// The connection's side of the interface.
pub trait Congestion: Send {
    /// The congestion window (bytes the connection may have in flight).
    fn cwnd(&self) -> u32;
    fn ssthresh(&self) -> u32;
    /// `acked` new bytes were acknowledged outside recovery.
    fn on_ack(&mut self, acked: u32, mss: u32);
    /// The third duplicate ACK: fast retransmit, then fast recovery with
    /// `flight` bytes outstanding.
    fn on_enter_recovery(&mut self, flight: u32, mss: u32);
    /// Another duplicate ACK during recovery: a segment has left the
    /// network.
    fn on_recovery_dupack(&mut self, mss: u32);
    /// An ACK during recovery that acknowledges `acked` bytes but not all
    /// that was outstanding when it began (RFC 6582 3.2 step 3).
    fn on_partial_ack(&mut self, acked: u32, mss: u32);
    /// The ACK that ends recovery, with `flight` bytes still outstanding.
    fn on_exit_recovery(&mut self, flight: u32, mss: u32);
    /// The retransmission timer expired with `flight` bytes outstanding.
    fn on_timeout(&mut self, flight: u32, mss: u32);
    /// The name, for listings.
    fn name(&self) -> &'static str;
}

/// RFC 5681's initial window (section 3.1): 2 to 4 segments by size.
/// Windows uses ten (RFC 6928), which piece 4 adopts.
pub fn initial_window(mss: u32) -> u32 {
    if mss > 2190 {
        2 * mss
    } else if mss > 1095 {
        3 * mss
    } else {
        4 * mss
    }
}

/// RFC 5681 with NewReno's recovery.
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

    fn on_ack(&mut self, acked: u32, mss: u32) {
        if self.cwnd < self.ssthresh {
            // Slow start: at most one segment per ACK (equation 2).
            self.cwnd = self.cwnd.saturating_add(acked.min(mss));
        } else {
            // Congestion avoidance: one segment per window of bytes.
            self.acked_ca = self.acked_ca.saturating_add(acked);
            if self.acked_ca >= self.cwnd {
                self.acked_ca -= self.cwnd;
                self.cwnd = self.cwnd.saturating_add(mss);
            }
        }
    }

    fn on_enter_recovery(&mut self, flight: u32, mss: u32) {
        self.ssthresh = half_flight(flight, mss);
        self.cwnd = self.ssthresh + 3 * mss;
        self.acked_ca = 0;
    }

    fn on_recovery_dupack(&mut self, mss: u32) {
        self.cwnd = self.cwnd.saturating_add(mss);
    }

    fn on_partial_ack(&mut self, acked: u32, mss: u32) {
        // Deflate by what was acknowledged, add back one segment if that
        // was at least one (RFC 6582 3.2 step 3).
        self.cwnd = self.cwnd.saturating_sub(acked);
        if acked >= mss {
            self.cwnd += mss;
        }
        self.cwnd = self.cwnd.max(mss);
    }

    fn on_exit_recovery(&mut self, flight: u32, mss: u32) {
        // RFC 6582 3.2 step 3, full acknowledgment, the first choice.
        self.cwnd = self.ssthresh.min(flight.max(mss) + mss);
    }

    fn on_timeout(&mut self, flight: u32, mss: u32) {
        // Equation (4), then the loss window of one segment.
        self.ssthresh = half_flight(flight, mss);
        self.cwnd = mss;
        self.acked_ca = 0;
    }

    fn name(&self) -> &'static str {
        "reno"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_start_then_avoidance() {
        let mss = 1000;
        let mut c = Reno::new(mss);
        assert_eq!(c.cwnd(), 4000);
        // One segment per ACK while below ssthresh, however much it acks.
        c.on_ack(5000, mss);
        assert_eq!(c.cwnd(), 5000);
        c.on_timeout(10_000, mss);
        assert_eq!((c.cwnd(), c.ssthresh()), (1000, 5000));
        for _ in 0..4 {
            c.on_ack(1000, mss);
        }
        assert_eq!(c.cwnd(), 5000);
        // Avoidance: a window's worth of bytes grows it by one segment.
        c.on_ack(4000, mss);
        assert_eq!(c.cwnd(), 5000);
        c.on_ack(1000, mss);
        assert_eq!(c.cwnd(), 6000);
    }

    #[test]
    fn fast_recovery() {
        let mss = 1000;
        let mut c = Reno::new(mss);
        c.on_enter_recovery(20_000, mss);
        assert_eq!((c.ssthresh(), c.cwnd()), (10_000, 13_000));
        c.on_recovery_dupack(mss);
        assert_eq!(c.cwnd(), 14_000);
        c.on_partial_ack(3000, mss);
        assert_eq!(c.cwnd(), 12_000);
        c.on_exit_recovery(5000, mss);
        assert_eq!(c.cwnd(), 6000);
        c.on_enter_recovery(1000, mss);
        assert_eq!(c.ssthresh(), 2000);
    }

    #[test]
    fn initial_windows() {
        assert_eq!(initial_window(1460), 4380);
        assert_eq!(initial_window(536), 2144);
        assert_eq!(initial_window(65_495), 130_990);
    }
}
