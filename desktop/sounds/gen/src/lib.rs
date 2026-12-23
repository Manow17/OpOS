//! OpOS's system sounds, made from nothing: `sounds.rs` has the six designs
//! as notes, `synth.rs` plays them, `wav.rs` writes the files.
//!
//! The events and their file names are `opos_winabi::sounds::EVENTS`. The
//! files in `desktop/sounds/media` are committed, and are the same bytes on
//! every host. To change a sound, change its design and run
//! `cargo run -p opos-soundgen --release -- desktop/sounds/media`.

pub mod sounds;
pub mod synth;
pub mod wav;

use opos_winabi::sounds::EVENTS;

/// Samples a second.
pub const RATE: u32 = 48_000;

/// How loud the sounds are: the RMS of each one's loudest 100 ms, in dB
/// below full scale, before its own small trim.
pub const TARGET_DB: f64 = -24.0;

/// No sample goes beyond this part of full scale (-12 dBFS): a system sound
/// stays well below music and speech.
pub const PEAK_MAX: f64 = 0.25;
/// The loudest 100 ms are at most this loud (nobody is startled)...
pub const RMS_MAX_DB: f64 = -20.0;
/// ...and at least this loud (nobody misses it).
pub const RMS_MIN_DB: f64 = -32.0;
/// The loudest and the quietest sound are at most this far apart.
pub const RMS_SPREAD_DB: f64 = 6.0;

/// Every sound's file name and bytes, in the order of the events.
pub fn make() -> Vec<(&'static str, Vec<u8>)> {
    let file = |alias: &str| {
        let design = sounds::DESIGNS.iter().find(|d| d.alias == alias).unwrap_or_else(|| panic!("no design for {alias}"));
        wav::write(&synth::quantize(&synth::render(design, TARGET_DB)))
    };
    EVENTS.iter().map(|e| (e.file, file(e.alias))).collect()
}

/// How long and how loud a sound is, from its file.
pub struct Measure {
    pub ms: usize,
    /// The largest sample, as a part of full scale.
    pub peak: f64,
    /// The RMS of the loudest 100 ms, as a part of full scale.
    pub rms: f64,
}

pub fn measure(file: &[u8]) -> Measure {
    let x: Vec<f64> = wav::samples(file).iter().map(|&s| f64::from(s) / 32768.0).collect();
    Measure { ms: x.len() * 1000 / RATE as usize, peak: x.iter().fold(0.0, |m, v| v.abs().max(m)), rms: synth::loudest_rms(&x) }
}

/// A part of full scale in dBFS. For people and tests only: it uses the
/// host's logarithm, so nothing in the files may depend on it.
pub fn db(x: f64) -> f64 {
    20.0 * x.log10()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::LazyLock;

    /// Made once for all tests.
    static MADE: LazyLock<Vec<(&'static str, Vec<u8>)>> = LazyLock::new(make);

    /// The committed sounds are exactly what the generator makes.
    #[test]
    fn committed_sounds_are_the_generators_output() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../media");
        for (name, data) in MADE.iter() {
            let have = std::fs::read(dir.join(name)).unwrap_or_default();
            assert!(have == *data, "desktop/sounds/media/{name} is not what the generator makes: run `cargo run -p opos-soundgen --release -- desktop/sounds/media`");
        }
    }

    #[test]
    fn every_event_has_its_own_sound() {
        assert_eq!(MADE.len(), EVENTS.len());
        assert_eq!(sounds::DESIGNS.len(), EVENTS.len(), "a design without an event");
        for e in &EVENTS {
            assert_eq!(MADE.iter().filter(|(name, _)| *name == e.file).count(), 1, "{}", e.file);
        }
    }

    #[test]
    fn the_sounds_are_short_and_quiet_but_audible() {
        let mut levels = Vec::new();
        for (name, data) in MADE.iter() {
            let m = measure(data);
            assert!((200..=800).contains(&m.ms), "{name}: {} ms", m.ms);
            assert!(m.peak <= PEAK_MAX, "{name}: peak {:.1} dBFS", db(m.peak));
            assert!((RMS_MIN_DB..=RMS_MAX_DB).contains(&db(m.rms)), "{name}: loudest 100 ms at {:.1} dBFS", db(m.rms));
            levels.push(db(m.rms));
        }
        let (low, high) = levels.iter().fold((f64::MAX, f64::MIN), |(l, h), &v| (l.min(v), h.max(v)));
        assert!(high - low <= RMS_SPREAD_DB, "the sounds are {:.1} dB apart", high - low);
    }

    /// Silent ends, no offset, and no click: a step between neighbouring
    /// samples stays in proportion to the steps in the 5 ms around it (a
    /// pure tone's largest is 1.4 times their RMS, these voices' up to 2.9).
    #[test]
    fn nothing_clicks() {
        const AROUND: usize = 240;
        for (name, data) in MADE.iter() {
            let x = wav::samples(data);
            assert_eq!((x[0], x[x.len() - 1]), (0, 0), "{name} does not start and end in silence");
            let mean = x.iter().map(|&v| f64::from(v)).sum::<f64>() / x.len() as f64;
            assert!(mean.abs() / 32768.0 < 0.0005, "{name}: an offset of {mean:.1}");
            let steps: Vec<f64> = x.windows(2).map(|w| (f64::from(w[1]) - f64::from(w[0])).abs()).collect();
            for (i, step) in steps.iter().enumerate() {
                let near = &steps[i.saturating_sub(AROUND)..(i + AROUND + 1).min(steps.len())];
                let rms = (near.iter().map(|s| s * s).sum::<f64>() / near.len() as f64).sqrt();
                // Two units for the rounding, which is all there is near silence.
                assert!(*step <= 4.0 * rms + 2.0, "{name}: a jump of {step} at sample {i}, where the steps are about {rms:.1}");
            }
        }
    }

    /// How alike two sounds are at the lag where they are most so: 1 is the
    /// same sound, 0 nothing in common.
    fn likeness(a: &[i64], b: &[i64]) -> f64 {
        let dot = |a: &[i64], b: &[i64]| a.iter().zip(b).map(|(x, y)| x * y).sum::<i64>();
        let most = |a: &[i64], b: &[i64]| (0..a.len()).map(|lag| dot(&a[lag..], b).abs()).max().unwrap_or(0);
        most(a, b).max(most(b, a)) as f64 / (dot(a, a) as f64 * dot(b, b) as f64).sqrt()
    }

    #[test]
    fn no_two_sounds_are_alike() {
        // A quarter of the samples is enough: the notes are all below
        // 1.5 kHz. Adding up each four is the low-pass that goes with it.
        let coarse: Vec<Vec<i64>> =
            MADE.iter().map(|(_, data)| wav::samples(data).chunks_exact(4).map(|c| c.iter().map(|&v| i64::from(v)).sum()).collect()).collect();
        assert!(likeness(&coarse[0], &coarse[0][100..]) > 0.5, "a sound is not like itself");
        for i in 0..coarse.len() {
            for j in 0..i {
                let l = likeness(&coarse[i], &coarse[j]);
                assert!(l < 0.5, "{} and {} are alike: {l:.2}", MADE[i].0, MADE[j].0);
            }
        }
    }
}
