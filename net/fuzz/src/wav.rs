//! WAV files (`opos-audio`): a file made of chunks, its samples read as
//! PlaySound reads them.

use crate::engine::{Memory, Target, bucket, features, variant};
use crate::rng::Rng;
use opos_audio::{WavFormat, to_f32, wav};

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![Box::new(Wav)]
}

struct Wav;

/// A `fmt ` chunk's body: PCM, floats, ADPCM or WAVEFORMATEXTENSIBLE;
/// `wild`: with a field that does not fit the others.
fn format(r: &mut Rng, wild: bool) -> Vec<u8> {
    let (tag, bits) = *r.pick(&[(1u16, 8u16), (1, 16), (1, 24), (1, 32), (3, 32), (2, 4)]);
    let channels = 1 + r.below(8) as u16;
    let rate = *r.pick(&[8_000u32, 11_025, 22_050, 44_100, 48_000, 192_000]);
    let extensible = r.one_in(3);
    let block = if tag == 2 { 256 * channels } else { channels * (bits / 8) };
    let mut fields = [if extensible { 0xFFFE } else { tag }, channels, rate as u16, (rate >> 16) as u16, 0, 0, block, bits];
    if wild {
        let i = r.below(fields.len());
        fields[i] = r.edgy(16) as u16;
    }
    let mut b: Vec<u8> = fields.iter().flat_map(|f| f.to_le_bytes()).collect();
    if extensible {
        b.extend([22, 0]);
        b.extend(bits.to_le_bytes());
        b.extend(r.u32().to_le_bytes());
        b.extend(tag.to_le_bytes());
        b.extend([0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
    } else if tag == 2 {
        b.extend([32, 0]);
        b.extend(r.bytes(32));
    }
    b
}

impl Target for Wav {
    fn name(&self) -> &'static str {
        "wav"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        let wild = r.one_in(3);
        let mut chunks = Vec::new();
        if r.one_in(4) {
            chunks.push((*b"LIST", r.bytes_upto(40)));
        }
        chunks.push((*b"fmt ", format(r, wild)));
        if r.one_in(4) {
            chunks.push((*b"fact", r.bytes(4)));
        }
        chunks.push((*b"data", r.bytes_upto(600)));
        let mut f = b"RIFF\0\0\0\0WAVE".to_vec();
        for (id, body) in chunks {
            f.extend(id);
            let len = if wild && r.one_in(4) { r.edgy(32) as u32 } else { body.len() as u32 };
            f.extend(len.to_le_bytes());
            f.extend(&body);
            f.resize(f.len().next_multiple_of(2), 0);
        }
        let len = f.len() as u32 - 8;
        f[4..8].copy_from_slice(&len.to_le_bytes());
        f
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let w = match wav(input) {
            Ok(w) => w,
            Err(e) => return features(&[variant(&format!("{e:?}"))]),
        };
        let kind = match w.format {
            WavFormat::Pcm(kind) => {
                let mut samples = vec![0.0; w.data.len() / kind.bytes()];
                to_f32(kind, w.data, &mut samples);
                variant(&format!("{kind:?}"))
            }
            WavFormat::Adpcm { .. } => 1,
        };
        features(&[0, kind, u64::from(w.channels), bucket(w.data.len())])
    }

    fn max_input(&self) -> usize {
        65_535
    }

    fn memory(&self) -> Memory {
        // Bytes become samples of four.
        Memory::PerInput(512 << 10)
    }
}
