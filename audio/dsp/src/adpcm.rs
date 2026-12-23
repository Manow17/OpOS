//! MS ADPCM (format tag 2): four bits a sample, in blocks that stand alone.
//!
//! A block starts with 7 bytes a channel: the predictor's index, the step
//! (`delta`) and the first two samples, newest first; each field for all
//! channels before the next one. Then come nibbles, the high one first,
//! left before right. Each nibble corrects a prediction made from the last
//! two samples, and picks how the step grows or shrinks.
//!
//! Written from Microsoft's public description (Multimedia Data Standards
//! Update, 1994) and measured against Windows's own codec, which this
//! decoder equals bit for bit. What the description leaves open:
//!
//! * the prediction is rounded down (an arithmetic shift), not to zero;
//! * a header's step is used as it is, zero or negative too; only later
//!   steps are at least 16;
//! * steps are 32 bits wide and wrap;
//! * a short last block gives the samples it holds;
//! * a predictor index above 6 makes Windows give nothing for the whole
//!   call. Here only that block is refused, and the caller plays silence.

use crate::wav::WavError;

/// A block's header, in bytes a channel.
pub const HEADER: usize = 7;

/// The seven predictors: how much of the last sample and of the one before
/// it, in 256ths.
pub const COEFFICIENTS: [(i16, i16); 7] = [(256, 0), (512, -256), (0, 0), (192, 64), (240, 0), (460, -208), (392, -232)];

/// The step's next value for each nibble, in 256ths of the last.
const ADAPT: [i32; 16] = [230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230];
const MIN_DELTA: i32 = 16;

/// The frames a block of `bytes` holds: 0 when it is shorter than its
/// header, or when there are not one or two channels.
pub const fn block_frames(channels: u16, bytes: usize) -> usize {
    let ch = channels as usize;
    if !matches!(ch, 1 | 2) || bytes < HEADER * ch {
        return 0;
    }
    (bytes - HEADER * ch).saturating_mul(2 / ch).saturating_add(2)
}

/// One channel's state.
#[derive(Clone, Copy, Default)]
struct Channel {
    predictor: (i32, i32),
    delta: i32,
    last: i32,
    before: i32,
}

impl Channel {
    fn new(predictor: usize, delta: i16, last: i16, before: i16) -> Option<Channel> {
        let &(a, b) = COEFFICIENTS.get(predictor)?;
        Some(Channel { predictor: (a.into(), b.into()), delta: delta.into(), last: last.into(), before: before.into() })
    }

    fn predict(&self) -> i32 {
        (self.last * self.predictor.0 + self.before * self.predictor.1) >> 8
    }

    /// The sample a nibble stands for.
    fn step(&mut self, nibble: u8) -> i16 {
        let nibble = nibble & 15;
        let signed = i32::from((nibble << 4) as i8 >> 4);
        let sample = self.predict().wrapping_add(self.delta.wrapping_mul(signed)).clamp(-32768, 32767);
        self.before = self.last;
        self.last = sample;
        self.delta = (self.delta.wrapping_mul(ADAPT[usize::from(nibble)]) >> 8).max(MIN_DELTA);
        sample as i16
    }

    /// The nibble that comes nearest to `sample`.
    fn nearest(&self, sample: i16) -> u8 {
        let off = i32::from(sample) - self.predict();
        let half = self.delta / 2 * off.signum();
        (((off + half) / self.delta).clamp(-8, 7) & 15) as u8
    }
}

/// Decodes one block, its header first, to interleaved samples and gives
/// the frames made: all it holds, or as many as `out` has room for. Nothing
/// is written when it cannot be decoded: `Unsupported` for more than two
/// channels or none, `BadFormat` for a block shorter than its header or a
/// predictor that does not exist.
pub fn adpcm(block: &[u8], channels: usize, out: &mut [i16]) -> Result<usize, WavError> {
    let ch = channels;
    if !matches!(ch, 1 | 2) {
        return Err(WavError::Unsupported);
    }
    let holds = block_frames(ch as u16, block.len());
    if holds == 0 {
        return Err(WavError::BadFormat);
    }
    let frames = holds.min(out.len() / ch);
    let (head, body) = block.split_at(HEADER * ch);
    let field = |k: usize, c: usize| i16::from_le_bytes([head[ch * k + 2 * c], head[ch * k + 2 * c + 1]]);
    let mut state = [Channel::default(); 2];
    for (c, s) in state[..ch].iter_mut().enumerate() {
        *s = Channel::new(head[c].into(), field(1, c), field(3, c), field(5, c)).ok_or(WavError::BadFormat)?;
    }
    let (first, rest) = out[..frames * ch].split_at_mut(frames.min(2) * ch);
    for (i, o) in first.iter_mut().enumerate() {
        *o = field(if i < ch { 5 } else { 3 }, i % ch);
    }
    for (pair, &byte) in rest.chunks_mut(2).zip(body) {
        // Mono: two frames of one channel. Stereo: one frame of two.
        for (i, (o, nibble)) in pair.iter_mut().zip([byte >> 4, byte]).enumerate() {
            *o = state[i % ch].step(nibble);
        }
    }
    Ok(frames)
}

/// Encodes interleaved samples into one block and gives the bytes written:
/// all of `block`, or fewer when the samples end before it is full (a
/// missing one counts as 0). 0 when there are not one or two channels or
/// `block` is shorter than a header. Each channel gets the predictor with
/// the smallest error.
pub fn encode(channels: u16, samples: &[i16], block: &mut [u8]) -> usize {
    let ch = usize::from(channels);
    let room = block_frames(channels, block.len());
    if room == 0 {
        return 0;
    }
    let frames = samples.len().div_ceil(ch).clamp(2, room);
    let used = HEADER * ch + ((frames - 2) * ch).div_ceil(2);
    let block = &mut block[..used];
    block.fill(0);
    for c in 0..ch {
        let at = |frame: usize| samples.get(frame * ch + c).copied().unwrap_or(0);
        // The squared error of one predictor; `put` gets every nibble.
        let run = |mut s: Channel, put: &mut dyn FnMut(usize, u8)| {
            (2..frames).fold(0u64, |sum, f| {
                let nibble = s.nearest(at(f));
                put(f - 2, nibble);
                sum + u64::from(at(f).abs_diff(s.step(nibble))).pow(2)
            })
        };
        // The step starts at a quarter of the first errors' mean.
        let start = |p: usize| {
            let mut s = Channel::new(p, 0, at(1), at(0))?;
            let n = (frames - 2).min(4);
            let mut sum = 0;
            for f in 2..2 + n {
                sum += (i32::from(at(f)) - s.predict()).abs();
                (s.before, s.last) = (s.last, at(f).into());
            }
            let delta = (sum / (4 * n.max(1)) as i32).clamp(MIN_DELTA, i16::MAX.into());
            Channel::new(p, delta as i16, at(1), at(0))
        };
        let best = (0..COEFFICIENTS.len()).filter_map(|p| Some((p, start(p)?))).min_by_key(|&(_, s)| run(s, &mut |_, _| ()));
        let Some((p, s)) = best else { return 0 };
        block[c] = p as u8;
        for (k, v) in [(1, s.delta), (3, s.last), (5, s.before)] {
            block[ch * k + 2 * c..][..2].copy_from_slice(&(v as i16).to_le_bytes());
        }
        run(s, &mut |f, nibble| {
            let i = f * ch + c;
            block[HEADER * ch + i / 2] |= if i.is_multiple_of(2) { nibble << 4 } else { nibble };
        });
    }
    used
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;
    use std::vec::Vec;

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 16) as u32
        }
    }

    /// Blocks of every kind: random ones of all predictors, small and any
    /// first steps, one byte repeated until the step wraps, short ones.
    fn blocks(channels: u16, size: usize, mut each: impl FnMut(&[u8])) {
        let ch = usize::from(channels);
        let mut r = Rng(0x9E37_79B9_7F4A_7C15 ^ (size as u64) << 8 ^ u64::from(channels));
        for i in 0..280 {
            let mut b: Vec<u8> = (0..size).map(|_| r.next() as u8).collect();
            if i % 4 == 1 {
                b[ch * 7..].fill(if i % 8 == 1 { 0x88 } else { r.next() as u8 });
            }
            for c in 0..ch {
                b[c] = ((i / 4 + c) % 7) as u8;
                if i % 2 == 0 {
                    b[ch + 2 * c + 1] = 0;
                }
            }
            let cut = if i % 4 == 3 { 7 * ch + r.next() as usize % (size - 7 * ch + 1) } else { size };
            each(&b[..cut]);
        }
    }

    const SIZES: [usize; 8] = [7, 8, 9, 32, 70, 256, 1024, 2048];

    fn decoded(channels: u16, block: &[u8]) -> Vec<i16> {
        let mut out = vec![0; block_frames(channels, block.len()) * usize::from(channels)];
        assert_eq!(adpcm(block, channels.into(), &mut out), Ok(out.len() / usize::from(channels)));
        out
    }

    /// The same blocks go through Windows's codec below, so these hashes
    /// are Windows's too.
    #[test]
    fn it_gives_what_windows_gives() {
        let hash = |channels: u16| {
            let mut h = 0xCBF2_9CE4_8422_2325u64;
            for size in SIZES {
                blocks(channels, size * usize::from(channels), |b| {
                    for s in decoded(channels, b) {
                        h = (h ^ u64::from(s as u16)).wrapping_mul(0x100_0000_01B3);
                    }
                });
            }
            h
        };
        assert_eq!((hash(1), hash(2)), (0x1342_91C3_DC84_70D1, 0xEF1C_C5E6_509E_491B));
    }

    #[test]
    fn a_block_by_hand() {
        // Predictor 1, step 16, 100 then 90: 2 * 90 - 100 = 80, +1 * 16.
        let mono = [1, 16, 0, 90, 0, 100, 0, 0x1F];
        assert_eq!(decoded(1, &mono), [100, 90, 96, (2 * 96 - 90) - 16]);
        // Two channels: fields side by side, left in the high nibble.
        let stereo = [2, 0, 16, 0, 32, 0, 1, 0, 2, 0, 3, 0, 4, 0, 0x2E];
        assert_eq!(decoded(2, &stereo), [3, 4, 1, 2, 32, 2 - 64]);
        // Negative predictions round down: -1 * 192 / 256 is -1.
        assert_eq!(decoded(1, &[3, 16, 0, 255, 255, 0, 0, 0])[2], -1);
    }

    #[test]
    fn the_size_of_a_block() {
        for (channels, bytes, frames) in [(1, 6, 0), (1, 7, 2), (1, 256, 500), (2, 13, 0), (2, 14, 2), (2, 15, 3), (2, 512, 500), (0, 64, 0), (3, 64, 0)] {
            assert_eq!(block_frames(channels, bytes), frames, "{channels} {bytes}");
        }
        assert_eq!(block_frames(1, usize::MAX), usize::MAX);
    }

    #[test]
    fn what_cannot_be_decoded_is_refused() {
        use WavError::{BadFormat, Unsupported};
        let mut out = [7i16; 64];
        let good = [0u8; 32];
        assert_eq!(adpcm(&good, 0, &mut out), Err(Unsupported));
        assert_eq!(adpcm(&good, 3, &mut out), Err(Unsupported));
        assert_eq!(adpcm(&good, usize::MAX, &mut out), Err(Unsupported));
        assert_eq!(adpcm(&good[..6], 1, &mut out), Err(BadFormat));
        assert_eq!(adpcm(&good[..13], 2, &mut out), Err(BadFormat));
        for p in 7..=255 {
            let mut b = good;
            b[1] = p;
            assert_eq!(adpcm(&b, 2, &mut out), Err(BadFormat));
            b[0] = p;
            assert_eq!(adpcm(&b, 1, &mut out), Err(BadFormat));
        }
        assert_eq!(out, [7; 64]);
        // Little room: whole frames only, and nothing behind them.
        assert_eq!(adpcm(&good, 2, &mut out[..7]), Ok(3));
        assert_eq!(out[..7], [0, 0, 0, 0, 0, 0, 7]);
        assert_eq!(adpcm(&good, 1, &mut out[..1]), Ok(1));
        assert_eq!(adpcm(&good, 2, &mut []), Ok(0));
    }

    fn music(channels: u16, frames: usize) -> Vec<i16> {
        let step = |c: usize| if c == 0 { 0.05 } else { 0.11 };
        (0..frames).flat_map(|f| (0..channels.into()).map(move |c| ((f as f64 * step(c)).sin() * 12000.0) as i16)).collect()
    }

    #[test]
    fn what_it_encodes_comes_back() {
        for channels in [1u16, 2] {
            let ch = usize::from(channels);
            let mut block = vec![0; 256 * ch];
            let pcm = music(channels, 500);
            assert_eq!(encode(channels, &pcm, &mut block), 256 * ch);
            let out = decoded(channels, &block);
            let noise: f64 = pcm.iter().zip(&out).map(|(a, b)| f64::from(a.abs_diff(*b)).powi(2)).sum();
            let power: f64 = pcm.iter().map(|&a| f64::from(a).powi(2)).sum();
            assert!(power / noise > 1000.0, "{channels} channels: {} to 1", power / noise);
        }
    }

    #[test]
    fn the_encoder_takes_anything() {
        // Too few samples: a short block, at least a header.
        let mut block = [0xAA; 64];
        assert_eq!(encode(1, &[], &mut block), 7);
        assert_eq!(encode(1, &[5, 6, 7], &mut block), 8);
        assert_eq!(decoded(1, &block[..8])[..2], [5, 6]);
        assert_eq!(encode(2, &[1, 2, 3, 4, 5], &mut block), 15);
        assert_eq!(block[15..], [0xAA; 49]);
        assert_eq!(encode(2, &[1; 64], &mut block[..13]), 0);
        assert_eq!(encode(0, &[1; 64], &mut block), 0);
        assert_eq!(encode(3, &[1; 64], &mut block), 0);
        // Noise at full scale, and square waves of it.
        let mut r = Rng(5);
        for channels in [1, 2] {
            for i in 0..200 {
                let pcm: Vec<i16> = (0..300).map(|k| if i % 2 == 0 { r.next() as i16 } else if k / 10 % 2 == 0 { i16::MAX } else { i16::MIN }).collect();
                let n = encode(channels, &pcm, &mut block);
                assert_eq!(n, 64);
                decoded(channels, &block);
            }
        }
    }

    /// Windows's own codec, from the Audio Compression Manager: offline,
    /// nothing is played.
    #[cfg(windows)]
    mod windows {
        use super::*;
        use core::ffi::c_void;
        use core::ptr::{null, null_mut};

        #[repr(C)]
        struct Header {
            size: u32,
            status: u32,
            user: usize,
            src: *const u8,
            src_len: u32,
            src_used: u32,
            src_user: usize,
            dst: *mut u8,
            dst_len: u32,
            dst_used: u32,
            dst_user: usize,
            driver: [u32; 16],
        }

        #[link(name = "msacm32", kind = "raw-dylib")]
        unsafe extern "system" {
            fn acmStreamOpen(stream: *mut *mut c_void, driver: *const c_void, from: *const u8, to: *const u8, filter: *const c_void, callback: usize, instance: usize, flags: u32) -> u32;
            fn acmStreamPrepareHeader(stream: *mut c_void, header: *mut Header, flags: u32) -> u32;
            fn acmStreamConvert(stream: *mut c_void, header: *mut Header, flags: u32) -> u32;
            fn acmStreamUnprepareHeader(stream: *mut c_void, header: *mut Header, flags: u32) -> u32;
            fn acmStreamClose(stream: *mut c_void, flags: u32) -> u32;
        }

        /// WAVEFORMATEX, and behind it what ADPCM adds.
        fn format(tag: u16, channels: u16, block: u16) -> Vec<u8> {
            let bits = if tag == 1 { 16 } else { 4 };
            let mut f: Vec<u8> = [tag, channels].iter().flat_map(|v| v.to_le_bytes()).collect();
            f.extend(22050u32.to_le_bytes());
            f.extend((22050 * u32::from(block)).to_le_bytes());
            f.extend([block, bits].iter().flat_map(|v| v.to_le_bytes()));
            if tag == 1 {
                f.extend([0; 2]);
            } else {
                f.extend([32, block_frames(channels, block.into()) as u16, 7].iter().flat_map(|v: &u16| v.to_le_bytes()));
                f.extend(COEFFICIENTS.iter().flat_map(|c| [c.0, c.1]).flat_map(i16::to_le_bytes));
            }
            f
        }

        struct Stream(*mut c_void);

        impl Stream {
            fn open(from: &[u8], to: &[u8]) -> Option<Stream> {
                let mut s = null_mut();
                // SAFETY: both formats are complete, and `s` takes the handle.
                let r = unsafe { acmStreamOpen(&mut s, null(), from.as_ptr(), to.as_ptr(), null(), 0, 0, 4) };
                (r == 0).then_some(Stream(s))
            }

            fn convert(&self, src: &[u8], room: usize) -> Vec<u8> {
                let mut out = vec![0u8; room];
                let mut h = Header {
                    size: size_of::<Header>() as u32,
                    status: 0,
                    user: 0,
                    src: src.as_ptr(),
                    src_len: src.len() as u32,
                    src_used: 0,
                    src_user: 0,
                    dst: out.as_mut_ptr(),
                    dst_len: room as u32,
                    dst_used: 0,
                    dst_user: 0,
                    driver: [0; 16],
                };
                // SAFETY: the header names buffers that outlive all three
                // calls, and the stream is open.
                let r = unsafe { [acmStreamPrepareHeader(self.0, &mut h, 0), acmStreamConvert(self.0, &mut h, 0), acmStreamUnprepareHeader(self.0, &mut h, 0)] };
                assert_eq!((r, h.src_used), ([0; 3], src.len() as u32));
                out.truncate(h.dst_used as usize);
                out
            }
        }

        impl Drop for Stream {
            fn drop(&mut self) {
                // SAFETY: the stream is open and nothing is under way.
                unsafe { acmStreamClose(self.0, 0) };
            }
        }

        fn bytes(samples: &[i16]) -> Vec<u8> {
            samples.iter().flat_map(|s| s.to_le_bytes()).collect()
        }

        #[test]
        fn windows_decodes_the_same() {
            if Stream::open(&format(2, 1, 256), &format(1, 1, 2)).is_none() {
                std::eprintln!("skipped: this Windows has no MS ADPCM codec");
                return;
            }
            for channels in [1u16, 2] {
                for size in SIZES.map(|s| s * usize::from(channels)) {
                    let (adpcm, pcm) = (format(2, channels, size as u16), format(1, channels, 2 * channels));
                    let s = Stream::open(&adpcm, &pcm).expect("the codec takes the format");
                    blocks(channels, size, |b| {
                        // Windows takes a short block only behind a whole one.
                        let mut src = vec![0; size];
                        src.extend_from_slice(b);
                        let ours = [decoded(channels, &src[..size]), decoded(channels, b)].concat();
                        assert!(s.convert(&src, ours.len() * 2 + 64) == bytes(&ours), "{channels} channels, {} of {size} bytes", b.len());
                    });
                    // Its encoder's blocks, and ours.
                    let sound = music(channels, block_frames(channels, size) * 5);
                    let e = Stream::open(&pcm, &adpcm).expect("the codec encodes too");
                    let theirs = e.convert(&bytes(&sound), size * 6);
                    let mut ours = vec![0; size * 5];
                    for (pcm, block) in sound.chunks(sound.len() / 5).zip(ours.chunks_mut(size)) {
                        assert_eq!(encode(channels, pcm, block), size);
                    }
                    for data in [theirs, ours] {
                        assert_eq!(data.len(), size * 5);
                        let out: Vec<i16> = data.chunks(size).flat_map(|b| decoded(channels, b)).collect();
                        assert!(s.convert(&data, out.len() * 2 + 64) == bytes(&out));
                    }
                }
            }
        }
    }
}
