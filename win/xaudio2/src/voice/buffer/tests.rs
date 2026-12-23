//! Every rule of a buffer, as measured on Windows.

use super::*;
use crate::format::Source;
use core::ptr::null_mut;
use opos_audio::Sample;

const STEREO: Source = Source { channels: 2, rate: 48_000, sample: Sample::I16, mask: 0, block: 4, adpcm: false };
/// 128 samples a block.
const ADPCM: Source = Source { channels: 2, rate: 48_000, sample: Sample::I16, mask: 0, block: 140, adpcm: true };

static BYTES: [u8; 1400] = [0; 1400];

fn buffer(bytes: u32, play: (u32, u32), looped: (u32, u32), loop_count: u32) -> SourceBuffer {
    SourceBuffer { flags: 0, bytes, data: BYTES.as_ptr(), play_begin: play.0, play_length: play.1, loop_begin: looped.0, loop_length: looped.1, loop_count, context: null_mut() }
}

fn taken(format: &Source, b: SourceBuffer) -> bool {
    strict(format, &b).is_ok()
}

#[test]
fn bytes_and_flags() {
    let whole = |bytes| buffer(bytes, (0, 0), (0, 0), 0);
    for (bytes, right) in [(400, true), (0, false), (401, false), (4, true), (0x8000_0000, true), (0x8000_0004, false)] {
        assert_eq!(taken(&STEREO, whole(bytes)), right, "{bytes} bytes");
    }
    for (flags, right) in [(0, true), (0x40, true), (0x41, false), (1, false)] {
        assert_eq!(taken(&STEREO, SourceBuffer { flags, ..whole(400) }), right, "flags {flags:x}");
    }
    assert!(!taken(&STEREO, SourceBuffer { data: core::ptr::null(), ..whole(400) }));
}

#[test]
fn places() {
    // 100 frames.
    for (play, looped, count, right) in [
        ((99, 0), (0, 0), 0, true),
        ((100, 0), (0, 0), 0, false),
        ((50, 50), (0, 0), 0, true),
        ((50, 51), (0, 0), 0, false),
        ((50, u32::MAX), (0, 0), 0, false),
        ((0, 0), (1, 0), 0, false),
        ((0, 0), (0, 1), 0, false),
        ((0, 0), (0, 0), 255, true),
        ((0, 0), (0, 0), 256, false),
        ((10, 20), (0, 10), 1, false),
        ((10, 20), (0, 11), 1, true),
        ((10, 20), (15, 15), 1, true),
        ((10, 20), (15, 16), 1, false),
        ((10, 20), (30, 0), 1, false),
        ((10, 20), (29, 0), 1, true),
    ] {
        assert_eq!(taken(&STEREO, buffer(400, play, looped, count)), right, "play {play:?}, loop {looped:?} x{count}");
    }
}

#[test]
fn adpcm_in_whole_blocks() {
    for (bytes, play, looped, count, right) in [
        (1400, (0, 0), (0, 0), 0, true),
        (1399, (0, 0), (0, 0), 0, false),
        (1400, (128, 256), (128, 128), 2, true),
        (1400, (64, 0), (0, 0), 0, false),
        (1400, (0, 100), (0, 0), 0, false),
        (1400, (0, 0), (1, 0), 1, false),
        (1400, (1280, 0), (0, 0), 0, false),
    ] {
        assert_eq!(taken(&ADPCM, buffer(bytes, play, looped, count)), right, "play {play:?}, loop {looped:?}");
    }
    assert_eq!(decode(&ADPCM, &BYTES).unwrap().len(), 10 * 128 * 2);
}

/// Whatever 2.7 is given, what is left of it is right by 2.9's rules, or
/// has nothing in it.
#[test]
fn lenient_is_always_playable() {
    let numbers = [0, 1, 4, 50, 99, 100, 128, 130, 200, 1280, 0x8000_0000, u32::MAX];
    for format in [&STEREO, &ADPCM] {
        for bytes in [0, 1, 141, 400, 1400] {
            for i in 0..numbers.len().pow(4) {
                let n = |power: u32| numbers[i / numbers.len().pow(power) % numbers.len()];
                for count in [0, 1, 255, 256] {
                    let fit = lenient(format, &buffer(bytes, (n(0), n(1)), (n(2), n(3)), count));
                    let (empty, length) = (fit.bytes == 0 || fit.play_length == 0, fit.play_length);
                    assert!(empty && fit.loop_count == 0 || taken(format, fit), "{bytes} bytes, {length} played");
                }
            }
        }
    }
}
