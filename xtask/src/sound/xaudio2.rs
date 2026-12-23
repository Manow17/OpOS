//! XAudio2 heard: a graph's output in the recording bit for bit, played
//! through each of the three DLLs.
//! Piece 18 owns this file.
//!
//! `audio/tests/sound/xa2play.cpp` (2.9 and 2.8) and `xa27play.cpp` (2.7,
//! through COM) play the graph of `xa2graph.h`; [`graph`] is what must come
//! out of it. A pass that came too late, which the engine counts itself, is
//! the host's fault: the scenario is then played again.

use super::{Do, Log, Opos, Recording, Scenario, host_stall, waits};

type Checked = Result<Vec<String>, String>;

/// Two seconds.
const FRAMES: usize = 2 * 48_000;

/// What the mixer writes when the card stops.
const STOPPED: &str = "audiodg: stopped after";

pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            programs: &["xa2play"],
            expect: &["xa2play: done"],
            ..Scenario::new("newer", Opos::Shell(&[Do::Run("{xa2play} 9"), Do::Run("{xa2play} 8"), Do::Rest(500)]), |r, log| {
                heard(r, log, &[(31, "xaudio2_9.dll"), (33, "xaudio2_8.dll")])
            })
        },
        Scenario {
            programs: &["xa27play"],
            expect: &["xa27play: done"],
            ..Scenario::new("older", Opos::Shell(&[Do::Run("{xa27play}"), Do::Rest(500)]), |r, log| heard(r, log, &[(35, "xaudio2_7.dll")]))
        },
    ]
}

/// The graphs with these seeds are in the recording, each in one piece.
fn heard(r: &Recording, log: &Log, graphs: &[(u64, &str)]) -> Checked {
    if r.is_silent() && !log.has("audiodg: ") {
        return Err(waits("the kernel's audio, its driver and the mixer (pieces 4 to 6)"));
    }
    let found = graphs.iter().map(|&(seed, dll)| {
        let at = r.find_exact(&graph(seed)).ok_or(format!("the graph played through {dll} is not in the recording in one piece"))?;
        Ok(format!("{dll}: {FRAMES} frames of a graph exact, from frame {at} of the WAV"))
    });
    found.collect::<Checked>().map_err(|e| if late(log) { host_stall(&e) } else { e })
}

/// Whether a pass came too late, to the mixer or from it.
fn late(log: &Log) -> bool {
    let engine = |l: &String| l.split_once("play: glitches ").is_some_and(|(_, n)| n.trim() != "0");
    let mixer = |l: &String| l.contains(STOPPED) && !l.contains("missed host=0");
    log.lines.iter().any(|l| engine(l) || mixer(l))
}

/// What the graph of `xa2graph.h` gives: stereo noise and mono noise, each
/// a quarter as loud as it could be, added up.
fn graph(seed: u64) -> Vec<i16> {
    let (stereo, mono) = (noise(seed, 2 * FRAMES), noise(seed + 1, FRAMES));
    stereo.iter().enumerate().map(|(i, s)| s + mono[i / 2]).collect()
}

/// The noise of the exact tests, as in `xa2graph.h`.
fn noise(seed: u64, samples: usize) -> Vec<i16> {
    let mut x = seed;
    let step = |_| {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 48) as i16 >> 2
    };
    (0..samples).map(step).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(samples: Vec<i16>, lines: &[&str]) -> Checked {
        let log = Log { lines: lines.iter().map(|l| l.to_string()).collect() };
        heard(&Recording { channels: 2, rate: 48_000, samples }, &log, &[(31, "a.dll")])
    }

    #[test]
    fn a_graph_is_found_only_whole() {
        let mut samples = [vec![0; 20], graph(31), vec![0; 8]].concat();
        assert!(run(samples.clone(), &[]).unwrap()[0].contains("from frame 10 "));
        samples[1000] ^= 1;
        assert!(!run(samples.clone(), &["xa2play: glitches 0"]).unwrap_err().contains("HOST-STALL"));
        assert!(run(samples, &["xa2play: glitches 3"]).unwrap_err().contains("HOST-STALL"));
    }

    #[test]
    fn silence_waits_only_without_a_mixer() {
        assert!(run(vec![0; 64], &[]).unwrap_err().contains("OPOS-WAITS"));
        assert!(!run(vec![0; 64], &["audiodg: stopped after 9 passes, missed host=0 own=0"]).unwrap_err().contains("WAITS"));
    }
}
