//! The six designs. They are one family: the same struck bars, wooden or
//! of glass, playing notes of D major. Melody and rhythm tell them apart,
//! and no two share a note.

use crate::synth::{Design, Note, Partial, Voice};

/// A soft mallet on wood: short, with the marimba's partial two octaves up.
static WOOD: Voice = Voice {
    attack_ms: 4,
    partials: &[partial(1.0, 1.0, 1.0), partial(2.02, 0.10, 0.40), partial(3.93, 0.20, 0.22), partial(9.2, 0.03, 0.08)],
};

/// Struck glass: rounder, and its partials ring on for longer.
static GLASS: Voice = Voice {
    attack_ms: 5,
    partials: &[partial(1.0, 1.0, 1.0), partial(2.01, 0.16, 0.55), partial(3.98, 0.10, 0.28), partial(6.7, 0.03, 0.12)],
};

const fn partial(ratio: f64, level: f64, ring: f64) -> Partial {
    Partial { ratio, level, ring }
}

const fn note(at_ms: u32, key: i32, ring_ms: u32, level: f64) -> Note {
    Note { at_ms, key, ring_ms, level }
}

pub static DESIGNS: [Design; 6] = [
    // One soft wooden note: D4.
    Design { alias: ".Default", voice: &WOOD, ms: 250, trim_db: 0.0, notes: &[note(0, 62, 60, 1.0)] },
    // Two notes, up a fifth: D5, A5.
    Design { alias: "SystemAsterisk", voice: &GLASS, ms: 480, trim_db: 0.0, notes: &[note(0, 74, 90, 0.8), note(120, 81, 130, 1.0)] },
    // The same note twice: A4, A4.
    Design { alias: "SystemExclamation", voice: &WOOD, ms: 440, trim_db: 1.0, notes: &[note(0, 69, 65, 0.9), note(140, 69, 90, 1.0)] },
    // Two low notes, down a fourth: B3, F#3.
    Design { alias: "SystemHand", voice: &WOOD, ms: 620, trim_db: 2.0, notes: &[note(0, 59, 110, 0.9), note(190, 54, 150, 1.0)] },
    // Up, and left on the note below the keynote: F#4, B4, C#5.
    Design {
        alias: "SystemQuestion",
        voice: &GLASS,
        ms: 640,
        trim_db: 0.0,
        notes: &[note(0, 66, 80, 0.75), note(120, 71, 80, 0.85), note(240, 73, 140, 1.0)],
    },
    // High and light, a dip and a leap: E6, B5, F#6.
    Design {
        alias: "Notification.Default",
        voice: &GLASS,
        ms: 700,
        trim_db: -2.0,
        notes: &[note(0, 88, 70, 0.8), note(100, 83, 90, 0.75), note(210, 90, 150, 1.0)],
    },
];
