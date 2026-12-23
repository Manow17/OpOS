//! The law against every matrix recorded on Windows.

use super::*;

/// Each recorded line: mask, channels, the send's channels, the gains.
fn recorded(text: &str) -> impl Iterator<Item = (u32, u32, u32, Vec<f32>)> {
    text.lines().filter(|l| !l.starts_with('#')).map(|l| {
        let (what, gains) = l.split_once(": ").unwrap();
        let mut what = what.split(' ');
        let mask = u32::from_str_radix(what.next().unwrap(), 16).unwrap();
        let mut number = || what.next().unwrap().parse().unwrap();
        (mask, number(), number(), gains.split([' ', '/']).filter(|g| !g.is_empty()).map(|g| g.parse().unwrap()).collect())
    })
}

#[test]
fn as_recorded() {
    for (version, text, lines) in [(Version::V9, include_str!("2_9.txt"), 242), (Version::V7, include_str!("2_7.txt"), 129)] {
        let mut seen = 0;
        for (mask, from, to, gains) in recorded(text) {
            let ours = default(version, from, mask, to);
            assert_eq!(ours, gains, "mask {mask:x}, {from} to {to}");
            seen += 1;
        }
        assert_eq!(seen, lines);
    }
}

#[test]
fn no_speaker_layout_goes_wrong() {
    for mask in 0..0x4_0000u32 {
        let from = mask.count_ones();
        if (1..=8).contains(&from) {
            for to in 1..=9 {
                let gains = default(Version::V9, from, mask, to);
                assert!(gains.len() == (from * to) as usize && gains.iter().all(|g| (0.0..=1.0).contains(g)));
            }
        }
    }
    assert_eq!(default(Version::V9, 64, 0, 64).iter().sum::<f32>(), 64.0);
}
