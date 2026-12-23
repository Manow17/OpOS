//! XAUDIO2_BUFFER: what 2.9 refuses, what 2.7 makes of the same, and ADPCM.

use crate::abi::{END_OF_STREAM, E_INVALID_CALL, MAX_BUFFER_BYTES, SourceBuffer};
use crate::format::Source;
use alloc::vec;
use alloc::vec::Vec;
use opos_audio::adpcm::{adpcm, block_frames};
use opos_xaudio::LOOP_FOREVER;

/// The frames in one block (PCM: 1), the unit of every place in a buffer.
pub fn unit(format: &Source) -> u32 {
    if format.adpcm { block_frames(format.channels as u16, format.block as usize) as u32 } else { 1 }
}

/// 2.9's rules: the buffer as it is, or refused.
pub fn strict(format: &Source, b: &SourceBuffer) -> Result<SourceBuffer, i32> {
    let SourceBuffer { flags, bytes, data, play_begin, play_length, loop_begin, loop_length, loop_count, .. } = *b;
    let unit = unit(format);
    let frames = u64::from(bytes / format.block) * u64::from(unit);
    let end = |begin: u32, length: u32, last: u64| if length == 0 { last } else { u64::from(begin) + u64::from(length) };
    let played = end(play_begin, play_length, frames);
    let looped = end(loop_begin, loop_length, played);
    let whole = bytes != 0 && bytes <= MAX_BUFFER_BYTES && bytes % format.block == 0;
    let play = u64::from(play_begin) < frames && played <= frames;
    let repeat = match loop_count {
        0 => loop_begin == 0 && loop_length == 0,
        1..=LOOP_FOREVER => u64::from(loop_begin) < played && u64::from(play_begin) < looped && looped <= played,
        _ => false,
    };
    let blocks = [play_begin, play_length, loop_begin, loop_length].iter().all(|n| n % unit == 0);
    if !data.is_null() && flags & !END_OF_STREAM == 0 && whole && play && repeat && blocks { Ok(*b) } else { Err(E_INVALID_CALL) }
}

/// 2.7 takes everything: what has no meaning is brought to the nearest
/// thing that has. A buffer may be left with nothing in it.
pub fn lenient(format: &Source, b: &SourceBuffer) -> SourceBuffer {
    let mut fit = *b;
    fit.flags &= END_OF_STREAM;
    fit.bytes = if b.data.is_null() { 0 } else { b.bytes.min(MAX_BUFFER_BYTES) / format.block * format.block };
    let unit = unit(format);
    let frames = (fit.bytes / format.block).saturating_mul(unit);
    let down = |n: u32| n / unit * unit;
    fit.play_begin = down(b.play_begin).min(frames);
    let left = frames - fit.play_begin;
    fit.play_length = if b.play_length == 0 { left } else { down(b.play_length).min(left) };
    let end = fit.play_begin + fit.play_length;
    fit.loop_count = b.loop_count.min(LOOP_FOREVER);
    (fit.loop_begin, fit.loop_length) = (0, 0);
    if fit.play_length == 0 {
        (fit.bytes, fit.loop_count, fit.play_begin) = (0, 0, 0);
    } else if fit.loop_count > 0 {
        let begin = down(b.loop_begin);
        let to = if b.loop_length == 0 { end } else { begin.saturating_add(down(b.loop_length)) };
        // A part that is never reached: the whole buffer is repeated.
        let (begin, to) = if begin < to && fit.play_begin < to && to <= end { (begin, to) } else { (fit.play_begin, end) };
        (fit.loop_begin, fit.loop_length) = (begin, to - begin);
    }
    fit
}

/// The samples of whole ADPCM blocks; None: more than a buffer may hold.
pub fn decode(format: &Source, bytes: &[u8]) -> Option<Vec<i16>> {
    let samples = (unit(format) * format.channels) as usize;
    let total = (bytes.len() / format.block as usize).checked_mul(samples).filter(|n| n * 2 <= MAX_BUFFER_BYTES as usize)?;
    let mut out = vec![0; total];
    for (block, out) in bytes.chunks_exact(format.block as usize).zip(out.chunks_exact_mut(samples)) {
        // A block that cannot be decoded is silence.
        let _ = adpcm(block, format.channels as usize, out);
    }
    Some(out)
}

#[cfg(test)]
mod tests;
