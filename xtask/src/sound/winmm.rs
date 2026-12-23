//! What waveOut, PlaySound and Beep play (Phase 7 piece 15). The programs
//! are in `audio/tests/sound`. A gap says nothing of whose fault it is: the
//! mixer's count does ([`blame`]), for which the card is stopped at the end.

use super::{Do, Opos, Recording, STOP_CARD, STOPPED, Scenario, blame, unproven};

/// Frames of each sound of `soundplay` and of the one of `waveplay`.
const SOUND: usize = 24_000;
const WAVE: usize = 96_000;
/// `waveplay` ends as soon as its position says that all was heard. QEMU's
/// card has the last milliseconds then, but not yet its WAV file; and the
/// end must be heard although the program is gone. The others leave what
/// is on its way too.
const CARD_MS: u64 = 300;

pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            programs: &["waveplay", "cardstop"],
            expect: &["waveplay: done"],
            ..Scenario::new("waveout", Opos::Shell(&[Do::Run("{waveplay} 1501 96000"), Do::Rest(CARD_MS), STOP_CARD, Do::Wait(STOPPED)]), |r, log| blame(log, waveout(r)))
        },
        Scenario {
            programs: &["soundplay", "cardstop"],
            expect: &["soundplay: done"],
            ..Scenario::new("playsound", Opos::Shell(&[Do::Run("{soundplay} 1511 24000"), Do::Rest(CARD_MS), STOP_CARD, Do::Wait(STOPPED)]), |r, log| blame(log, playsound(r)))
        },
        Scenario {
            programs: &["beeptone", "cardstop"],
            expect: &["beeptone: done"],
            ..Scenario::new("beep", Opos::Shell(&[Do::Run("{beeptone} 1000 500"), Do::Rest(CARD_MS), STOP_CARD, Do::Wait(STOPPED)]), |r, log| blame(log, beep(r)))
        },
    ]
}

/// The samples of the exact tests, stereo: what `noise` of
/// `audio/tests/sound/mmsound.h` gives.
fn noise(seed: u64, frames: usize) -> Vec<i16> {
    let mut x = seed;
    let mut next = || {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 48) as i16
    };
    (0..2 * frames).map(|_| next()).collect()
}

/// Where the seed's sound lies in the recording, sample for sample. If only
/// its beginning is there, the machine's clock and the host's fell apart on
/// the way; if the recording ends in the middle of it, its end was cut off.
fn found(rec: &Recording, what: &str, seed: u64, frames: usize) -> Result<usize, String> {
    const BEGINNING: usize = 480;
    let sound = noise(seed, frames);
    match rec.find_exact(&sound) {
        Some(at) => Ok(at),
        None => match rec.find_exact(&sound[..2 * BEGINNING]) {
            Some(at) if sound.starts_with(&rec.samples[at * rec.channels..]) => Err(format!("{what} lacks its last {} frames", frames - (rec.frames() - at))),
            Some(_) => Err(unproven(&format!("{what} is in the WAV with a gap"))),
            None => Err(format!("{what} is not in the WAV ({} frames)", rec.frames())),
        },
    }
}

fn waveout(rec: &Recording) -> Result<Vec<String>, String> {
    let at = found(rec, "waveOut's sound", 1501, WAVE)?;
    Ok(vec![format!("waveOut: {WAVE} frames found at frame {at}, every sample equal")])
}

fn playsound(rec: &Recording) -> Result<Vec<String>, String> {
    let file = found(rec, "the sound of a file", 1511, SOUND)?;
    let memory = found(rec, "the sound in memory", 1512, SOUND)?;
    let looped = found(rec, "the looped sound", 1513, SOUND)?;
    if !(file + SOUND <= memory && memory + SOUND <= looped) {
        return Err(format!("the sounds are not one after the other: frames {file}, {memory}, {looped}"));
    }
    // The loop has no gap: its second turn follows on the first.
    let twice = noise(1513, SOUND).repeat(2);
    if rec.find_exact(&twice).is_none() {
        return Err(unproven("the loop's second turn does not follow on its first"));
    }
    // Stopped after three turns and half a second, which is a fourth one. More
    // than a quarter of a second after that it is late.
    let end = rec.samples.iter().rposition(|&s| s != 0).unwrap_or(0) / rec.channels;
    if end > looped + 4 * SOUND + SOUND / 2 {
        return Err(unproven(&format!("the loop went on after it was stopped: from frame {looped} to {end}")));
    }
    Ok(vec![format!("PlaySound: a file at frame {file}, memory at {memory}, a loop at {looped} to {end}, every sample equal")])
}

/// A tone of 1000 Hz for half a second, a quarter of full scale.
fn beep(rec: &Recording) -> Result<Vec<String>, String> {
    let left: Vec<i32> = rec.samples.iter().step_by(rec.channels).map(|&s| i32::from(s)).collect();
    let first = left.iter().position(|&s| s != 0).ok_or("the WAV is silent")?;
    let last = left.iter().rposition(|&s| s != 0).unwrap_or(first);
    let tone = &left[first..=last];
    let ms = tone.len() as f64 * 1000.0 / f64::from(rec.rate);
    let turns = tone.windows(2).filter(|w| w[0] <= 0 && w[1] > 0).count();
    let hertz = turns as f64 * 1000.0 / ms;
    let peak = tone.iter().map(|s| s.abs()).max().unwrap_or(0);
    let report = format!("Beep(1000, 500): {hertz:.0} Hz for {ms:.0} ms, peak {peak}");
    if ms > 510.0 {
        return Err(unproven(&report));
    }
    if (hertz - 1000.0).abs() > 10.0 || ms < 490.0 || !(8_000..=8_192).contains(&peak) {
        return Err(report);
    }
    Ok(vec![report])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording(samples: Vec<i16>) -> Recording {
        Recording { channels: 2, rate: 48_000, samples }
    }

    /// Ten frames that are not there are not the host's fault by themselves.
    #[test]
    fn the_sounds_are_found_and_a_gap_proves_nothing() {
        let mut samples = vec![0; 200];
        samples.extend(noise(1501, WAVE));
        assert!(waveout(&recording(samples.clone())).unwrap()[0].contains("at frame 100,"));
        samples.drain(5_000..5_010);
        assert!(waveout(&recording(samples)).unwrap_err().starts_with(&unproven("waveOut's sound is in the WAV with a gap")));
        assert!(waveout(&recording(noise(1501, WAVE - 644))).unwrap_err().contains("lacks its last 644 frames"));
        assert!(waveout(&recording(vec![0; 4_000])).unwrap_err().contains("not in the WAV"));
    }

    #[test]
    fn a_loop_must_stop_and_follow_on_itself() {
        let sounds = |turns: usize| {
            let mut all = noise(1511, SOUND);
            all.extend(noise(1512, SOUND));
            all.extend(noise(1513, SOUND).repeat(turns));
            recording(all)
        };
        playsound(&sounds(4)).unwrap();
        assert!(playsound(&sounds(5)).unwrap_err().contains("went on"));
        assert!(playsound(&sounds(1)).unwrap_err().contains("second turn"));
    }

    #[test]
    fn a_tone_is_measured() {
        let tone = |hertz: f64, frames: usize| {
            let sample = |i: usize| ((i as f64 * hertz / 48_000.0 * std::f64::consts::TAU).sin() * 8192.0) as i16;
            recording((0..frames).flat_map(|i| [sample(i); 2]).collect())
        };
        beep(&tone(1000.0, 24_000)).unwrap();
        assert!(beep(&tone(1100.0, 24_000)).is_err());
        assert!(beep(&tone(1000.0, 12_000)).is_err());
        assert!(beep(&recording(vec![0; 100])).is_err());
    }
}
