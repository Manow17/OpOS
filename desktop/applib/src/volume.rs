//! Volumes as the desktop shows them: whole percents of a slider.
//!
//! A program's volume is the slider's place itself, as ISimpleAudioVolume's
//! is. The system's is a factor on a curve, which `opos_audioclient`'s
//! `factor` and `slider` know.

use alloc::string::String;

/// A volume key's step, in percent (Windows's).
pub const STEP: u32 = 2;

/// The slider's place, 0 to 1, at `percent`.
pub fn place(percent: u32) -> f32 {
    percent.min(100) as f32 / 100.0
}

/// The nearest percent to a slider's `place` (what is not a number is 0).
pub fn percent(place: f32) -> u32 {
    // (`as` makes what is not a number 0 and clamps the rest.)
    ((place * 100.0 + 0.5) as u32).min(100)
}

/// The percent after a volume key: the next multiple of [`STEP`].
pub fn step(percent: u32, up: bool) -> u32 {
    let p = percent.min(100);
    if up { ((p / STEP + 1) * STEP).min(100) } else { (p.div_ceil(STEP) * STEP).saturating_sub(STEP) }
}

/// How many of the speaker's three waves are lit at `percent`.
pub fn waves(percent: u32) -> u32 {
    percent.min(100).div_ceil(34).min(3)
}

/// Where item `at` of `old` is in `new`, told by what `who` gives; None if
/// it is gone. The programs that play move up when one before them ends.
pub fn moved_to<T, K: PartialEq>(old: &[T], new: &[T], at: usize, who: impl Fn(&T) -> K) -> Option<usize> {
    let wanted = who(old.get(at)?);
    new.iter().position(|item| who(item) == wanted)
}

/// What a program is called when nothing better is known: its file name
/// without the path and `.exe`, its first letter a capital.
pub fn program_label(file: &str) -> String {
    let name = file.rsplit(['\\', '/']).next().unwrap_or(file);
    let stem = match name.len().checked_sub(4).and_then(|n| name.split_at_checked(n)) {
        Some((stem, ext)) if ext.eq_ignore_ascii_case(".exe") && !stem.is_empty() => stem,
        _ => name,
    };
    let mut chars = stem.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::from("Program"),
    }
}

/// The text of a zero-terminated UTF-16 field.
pub fn field_text(field: &[u16]) -> String {
    let n = field.iter().position(|&c| c == 0).unwrap_or(field.len());
    String::from_utf16_lossy(&field[..n])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_percent_survives_its_place() {
        for p in 0..=100 {
            assert_eq!(percent(place(p)), p);
        }
        assert_eq!((place(0), place(50), place(100), place(900)), (0.0, 0.5, 1.0, 1.0));
        assert_eq!((percent(0.333), percent(0.337)), (33, 34));
    }

    #[test]
    fn a_program_is_found_again_when_another_ends() {
        // (session, process): the second and the third share a session.
        let (a, b, c) = ((1, 40), (2, 41), (2, 42));
        let find = |new: &[(u32, u32)], at| moved_to(&[a, b, c], new, at, |p| *p);
        assert_eq!(find(&[b, c], 1), Some(0));
        assert_eq!(find(&[c], 2), Some(0));
        assert_eq!(find(&[a, c], 1), None);
        assert_eq!(find(&[a, b, c, (9, 9)], 2), Some(2));
        assert_eq!((find(&[a], 3), find(&[], 0)), (None, None));
    }

    #[test]
    fn hostile_places_are_clamped() {
        let hostile = [f32::NAN, -1.0, f32::NEG_INFINITY, f32::INFINITY, 7.0];
        assert_eq!(hostile.map(percent), [0, 0, 0, 100, 100]);
    }

    #[test]
    fn keys_go_to_multiples_of_the_step_and_stop_at_the_ends() {
        assert_eq!((step(33, true), step(33, false)), (34, 32));
        assert_eq!((step(34, true), step(34, false)), (36, 32));
        assert_eq!((step(99, true), step(100, true)), (100, 100));
        assert_eq!((step(1, false), step(0, false)), (0, 0));
        let mut p = 0;
        for _ in 0..50 {
            p = step(p, true);
        }
        assert_eq!(p, 100);
    }

    #[test]
    fn the_waves_follow_the_level() {
        assert_eq!([0, 1, 34, 35, 68, 69, 100].map(waves), [0, 1, 1, 2, 2, 3, 3]);
    }

    #[test]
    fn programs_are_named_after_their_files() {
        assert_eq!(program_label("C:\\Games\\pinball.EXE"), "Pinball");
        assert_eq!(program_label("player.exe"), "Player");
        assert_eq!(program_label("tool"), "Tool");
        assert_eq!(program_label(".exe"), ".exe");
        assert_eq!(program_label("ämter.exe"), "Ämter");
        assert_eq!(program_label("日本"), "日本");
        assert_eq!(program_label(""), "Program");
    }

    #[test]
    fn fields_end_at_their_zero() {
        assert_eq!(field_text(&[0x41, 0x42, 0, 0x43]), "AB");
        assert_eq!(field_text(&[0x41, 0x42]), "AB");
        assert_eq!(field_text(&[0; 4]), "");
    }
}
