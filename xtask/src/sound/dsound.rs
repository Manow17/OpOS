//! DirectSound heard: a streaming buffer's samples in the recording bit for
//! bit, and two buffers at once, each on its own side.
//! Piece 16 owns this file.
//!
//! `audio/tests/sound/dsstream.c` plays; its samples are [`noise`], made
//! here a second time. A part refilled too late, which it reports itself,
//! may be the host's fault, and the mixer's count may prove it ([`blame`]).

use super::{Check, Do, Log, Opos, Recording, STOP_CARD, STOPPED, Scenario, blame, unproven};

type Checked = Result<Vec<String>, String>;

const RATE: usize = 48_000;

pub fn scenarios() -> Vec<Scenario> {
    vec![
        played("stream", &[Do::Run("{dsstream} stream"), Do::Rest(500), STOP_CARD, Do::Wait(STOPPED)], |r, log| blame(log, late(log, stream(r)))),
        played("sides", &[Do::Run("{dsstream} sides"), Do::Rest(500), STOP_CARD, Do::Wait(STOPPED)], |r, log| blame(log, late(log, sides(r)))),
    ]
}

fn played(name: &'static str, steps: &'static [Do], check: Check) -> Scenario {
    Scenario { programs: &["dsstream", "cardstop"], expect: &["dsstream: done"], ..Scenario::new(name, Opos::Shell(steps), check) }
}

fn stream(r: &Recording) -> Checked {
    let want = noise(21, 2 * 3 * RATE);
    let at = r.find_exact(&want).ok_or("the stream's samples are not in the recording in one piece")?;
    Ok(vec![format!("a streaming buffer: {} frames exact, from frame {at} of the WAV", want.len() / 2)])
}

/// Each buffer is alone on its side, at full volume.
fn sides(r: &Recording) -> Checked {
    let mut report = Vec::new();
    for (side, name) in ["left", "right"].into_iter().enumerate() {
        let heard: Vec<i16> = r.samples.iter().skip(side).step_by(r.channels).copied().collect();
        let want = noise(22 + side as u64, RATE);
        let at = heard.windows(want.len()).position(|w| w == want).ok_or(format!("the {name} buffer's samples are not on the {name} in one piece"))?;
        if heard[..at].iter().chain(&heard[at + want.len()..]).any(|&s| s != 0) {
            return Err(format!("something else is heard on the {name}"));
        }
        report.push(format!("the buffer on the {name}: {} frames exact, from frame {at}", want.len()));
    }
    Ok(report)
}

/// A program that was late, perhaps on a PC that did not let it run, proves
/// nothing.
fn late(log: &Log, found: Checked) -> Checked {
    match (found, log.after("dsstream: late: ")) {
        (Err(e), Some(late)) => Err(unproven(&format!("{late}; {e}"))),
        (found, _) => found,
    }
}

/// The noise of the exact tests, as in `dsstream.c`.
fn noise(seed: u64, samples: usize) -> Vec<i16> {
    let mut x = seed;
    let step = |_| {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 48) as i16
    };
    (0..samples).map(step).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorded(samples: Vec<i16>) -> Recording {
        Recording { channels: 2, rate: RATE as u32, samples }
    }

    #[test]
    fn the_stream_is_found_only_whole() {
        let mut samples = [vec![0; 20], noise(21, 2 * 3 * RATE), vec![0; 8]].concat();
        assert!(stream(&recorded(samples.clone())).unwrap()[0].contains("144000 frames exact, from frame 10 "));
        samples[1000] ^= 1;
        assert!(stream(&recorded(samples)).is_err());
    }

    #[test]
    fn each_side_has_its_own_buffer() {
        let (left, right) = (noise(22, RATE), noise(23, RATE));
        let mut samples: Vec<i16> = [0, 0].into_iter().chain(left.iter().zip(&right).flat_map(|(&l, &r)| [l, r])).collect();
        assert!(sides(&recorded(samples.clone())).is_ok());
        samples[1] = 3;
        assert!(sides(&recorded(samples)).unwrap_err().contains("else is heard on the right"));
    }

    #[test]
    fn a_late_program_proves_nothing() {
        let log = Log { lines: vec!["dsstream: late: quarter 3, the cursor at 0".into()] };
        assert_eq!(late(&log, Err("wrong".into())), Err(unproven("quarter 3, the cursor at 0; wrong")));
        assert!(late(&log, Ok(Vec::new())).is_ok());
    }
}
