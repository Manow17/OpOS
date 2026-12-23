//! The WAV reader's target (`opos-audio`): files of every format it takes
//! with chunks in any order and lengths that lie, then what a player does
//! with one: the samples to float, ADPCM blocks decoded. The reader
//! allocates nothing, so the memory limit is what this file itself takes.

use crate::engine::{Memory, Target, bucket, features, variant};
use crate::rng::Rng;
use opos_audio::{Sample, Wav as File, WavFormat, adpcm, to_f32, wav};

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![Box::new(Wav)]
}

struct Wav;

/// The end of every subformat that stands for a format tag.
const SUBFORMAT: [u8; 14] = [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71];

fn words(out: &mut Vec<u8>, v: &[u16]) {
    out.extend(v.iter().flat_map(|w| w.to_le_bytes()));
}

/// A `fmt ` chunk's bytes, its channels and the bytes of a block.
/// `wild`: now and then a wrong field.
fn gen_format(r: &mut Rng, wild: bool) -> (Vec<u8>, usize, usize) {
    let odd = |v: u16, r: &mut Rng| if wild && r.one_in(12) { r.edgy(16) as u16 } else { v };
    let (tag, bits) = *r.pick(&[(1u16, 8u16), (1, 16), (1, 24), (1, 32), (3, 32), (2, 4), (2, 4), (2, 4)]);
    let channels = 1 + r.below(if tag == 2 { 2 } else { 8 }) as u16;
    let block = if tag == 2 { channels * (7 + r.size(1017) as u16) } else { channels * bits / 8 };
    let samples = adpcm::block_frames(channels, block.into()) as u16;
    let extensible = r.one_in(3);
    let rate = if wild && r.one_in(12) { r.edgy(32) as u32 } else { *r.pick(&[8000, 11025, 22050, 44100, 48000, 96000, 192_000]) };
    let mut f = Vec::new();
    words(&mut f, &[odd(if extensible { 0xFFFE } else { tag }, r), odd(channels, r)]);
    f.extend(rate.to_le_bytes());
    f.extend(rate.wrapping_mul(block.into()).to_le_bytes());
    words(&mut f, &[odd(block, r), odd(bits, r)]);
    if extensible {
        words(&mut f, &[odd(22, r), odd(if tag == 2 { samples } else { bits }, r), 3, 0, odd(tag, r)]);
        f.extend(SUBFORMAT);
    } else if tag == 2 {
        words(&mut f, &[odd(32, r), odd(samples, r), odd(7, r)]);
        for (a, b) in adpcm::COEFFICIENTS {
            words(&mut f, &[a as u16, b as u16]);
        }
    } else if r.one_in(2) {
        words(&mut f, &[odd(0, r)]);
    }
    if wild && r.one_in(10) {
        f.truncate(r.below(f.len() + 1));
    }
    (f, channels.into(), block.into())
}

/// Appends a chunk; `wild`: its length sometimes lies, its padding is
/// sometimes missing.
fn chunk(r: &mut Rng, wild: bool, out: &mut Vec<u8>, id: &[u8], body: &[u8]) {
    let n = body.len() as u32;
    let len = match if wild { r.below(16) } else { 15 } {
        0 => 0,
        1 => u32::MAX - r.below(9) as u32,
        2 => r.edgy(32) as u32,
        3 => n + 1 + r.below(300) as u32,
        4 => n - r.below(9).min(body.len()) as u32,
        _ => n,
    };
    out.extend(id);
    out.extend(len.to_le_bytes());
    out.extend(body);
    if n % 2 == 1 && !(wild && r.one_in(6)) {
        out.push(0);
    }
}

fn gen_wav(r: &mut Rng) -> Vec<u8> {
    let wild = r.one_in(2);
    let (format, channels, block) = gen_format(r, wild);
    let mut data = r.bytes_upto(6000);
    if format[..2.min(format.len())] != [1, 0] && !(wild && r.one_in(4)) {
        // Predictors that exist, in case these are ADPCM blocks.
        for b in data.chunks_mut(block) {
            b.iter_mut().take(channels).for_each(|p| *p %= 7);
        }
    }
    let mut order = vec![0, 1];
    for _ in 0..r.below(4) {
        order.insert(r.below(order.len() + 1), 2);
    }
    if wild && r.one_in(4) {
        // Once more, or in another order.
        order.insert(r.below(order.len() + 1), r.below(2));
        let (a, b) = (r.below(order.len()), r.below(order.len()));
        order.swap(a, b);
    }
    let mut body = Vec::new();
    for what in order {
        let lies = wild && r.one_in(4);
        match what {
            0 => chunk(r, lies, &mut body, b"fmt ", &format),
            1 => chunk(r, wild, &mut body, b"data", &data),
            _ => {
                let (id, junk) = (*r.pick(&[b"LIST", b"fact", b"cue ", b"RIFF"]), r.bytes_upto(80));
                chunk(r, lies, &mut body, id, &junk);
            }
        }
    }
    let mut out = b"RIFF".to_vec();
    let len = if wild && r.one_in(3) { r.edgy(32) as u32 } else { body.len() as u32 + 4 };
    out.extend(len.to_le_bytes());
    out.extend(if wild && r.one_in(30) { b"AVI " } else { b"WAVE" });
    out.extend(body);
    if wild && r.one_in(6) {
        out.truncate(r.below(out.len() + 1));
    }
    out
}

/// Plays a PCM file: every sample to float. The loudest, for a feature.
fn play_pcm(w: &File, kind: Sample) -> u64 {
    let width = kind.bytes();
    assert_eq!(w.data.len(), w.frames() * usize::from(w.channels) * width, "whole frames");
    let (mut buf, mut peak) = ([0f32; 512], 0f32);
    for bytes in w.data.chunks(512 * width) {
        let out = &mut buf[..bytes.len() / width];
        to_f32(kind, bytes, out);
        assert!(out.iter().all(|s| !s.is_nan()), "a sample that is no number");
        assert!(kind == Sample::F32 || out.iter().all(|s| s.abs() <= 1.0), "a sample beyond full scale");
        peak = out.iter().fold(peak, |p, s| p.max(s.abs()));
    }
    (peak * 4.0).min(5.0) as u64
}

/// Plays an ADPCM file: every block decoded, and the first samples encoded
/// again. The blocks refused, for a feature.
fn play_adpcm(w: &File, block: u16, samples: u16) -> u64 {
    assert!(matches!(w.channels, 1 | 2), "ADPCM channels");
    assert_eq!(adpcm::block_frames(w.channels, block.into()), samples.into(), "a block's frames");
    let ch = usize::from(w.channels);
    let (mut buf, mut again) = ([0i16; 4096], [0u8; 256]);
    let (mut frames, mut refused) = (0, 0);
    for b in w.data.chunks(block.into()) {
        let holds = adpcm::block_frames(w.channels, b.len());
        assert!(holds >= 2, "a block shorter than its header");
        frames += holds;
        match adpcm(b, ch, &mut buf) {
            Ok(n) => {
                assert_eq!(n, holds.min(buf.len() / ch), "frames decoded");
                let used = adpcm::encode(w.channels, &buf[..n * ch], &mut again);
                assert!(adpcm(&again[..used], ch, &mut buf).is_ok(), "our own block refused");
            }
            Err(_) => {
                assert!(b[..ch].iter().any(|&p| p > 6), "a good block refused");
                refused += 1;
            }
        }
    }
    assert_eq!(w.frames(), frames, "the file's frames");
    bucket(refused)
}

impl Target for Wav {
    fn name(&self) -> &'static str {
        "wav"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        gen_wav(r)
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let w = match wav(input) {
            Ok(w) => w,
            Err(e) => return features(&[variant(&format!("{e:?}"))]),
        };
        let (file, data) = (input.as_ptr_range(), w.data.as_ptr_range());
        assert!(file.start <= data.start && data.end <= file.end, "samples outside the file");
        assert!((1..=8).contains(&w.channels) && (1..=768_000).contains(&w.rate), "{} channels at {} Hz", w.channels, w.rate);
        let (format, heard) = match w.format {
            WavFormat::Pcm(kind) => (variant(&format!("{kind:?}")), play_pcm(&w, kind)),
            WavFormat::Adpcm { block, samples } => (bucket(block.into()), play_adpcm(&w, block, samples)),
        };
        let behind = (file.end as usize - data.end as usize).min(2) as u64;
        features(&[1, w.channels.into(), format, bucket(w.data.len()) / 2, heard, behind])
    }

    fn max_input(&self) -> usize {
        64 * 1024
    }

    fn memory(&self) -> Memory {
        // The features and their names.
        Memory::PerInput(4 * 1024)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_generator_makes_files_of_every_format() {
        let mut r = Rng::new(11);
        let mut seen = std::collections::BTreeMap::new();
        for _ in 0..4000 {
            let file = gen_wav(&mut r);
            Wav.run(&file);
            let what = match wav(&file) {
                Ok(File { format: WavFormat::Adpcm { .. }, .. }) => "Adpcm".to_string(),
                Ok(w) => format!("{:?}", w.format),
                Err(e) => format!("{e:?}"),
            };
            *seen.entry(what).or_insert(0) += 1;
        }
        // Six formats and five errors, none of them rare.
        assert!(seen.len() == 11 && seen.values().all(|&n| n >= 20), "{seen:?}");
    }
}
