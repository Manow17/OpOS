//! `OpOSStream*`: OpOS's own exports, a thin C face on `opos-audioclient`
//! for the test program `win/tests/c/audpaced.c`, which has no other way to
//! the library before WASAPI is written. Windows has nothing like them, no
//! program may use them, and piece 22 removes them.
//!
//! Results are NTSTATUS values unless a comment says otherwise. A stream is
//! used by one thread.

use alloc::boxed::Box;
use opos_audioclient::Stream;
use opos_winabi::audio::{SAMPLE_F32, SAMPLE_I16, StreamFormat};

const INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;

fn status(r: Result<(), i32>) -> i32 {
    r.err().unwrap_or(0)
}

/// Opens a stream of `bits` (16: integers, 32: floats) with a ring of `ring`
/// frames, in the process's own session.
///
/// # Safety
/// `out` can be written.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpOSStreamOpen(rate: u32, channels: u32, bits: u32, ring: u32, out: *mut *mut Stream) -> i32 {
    let sample = match bits {
        16 => SAMPLE_I16,
        32 => SAMPLE_F32,
        _ => return INVALID_PARAMETER,
    };
    match Stream::open(&StreamFormat { rate, channels, mask: 0, sample, ring, flags: 0, session: [0; 16] }) {
        Ok(s) => {
            // SAFETY: the caller's word.
            unsafe { out.write(Box::into_raw(Box::new(s))) };
            0
        }
        Err(e) => e,
    }
}

/// # Safety
/// `s` is an open stream, here and in every function below.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpOSStreamSetEvent(s: *const Stream, event: usize) -> i32 {
    // SAFETY: the caller's word.
    status(unsafe { &*s }.set_event(event))
}

/// # Safety
/// As above.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpOSStreamStart(s: *const Stream) -> i32 {
    // SAFETY: the caller's word.
    status(unsafe { &*s }.start())
}

/// # Safety
/// As above.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpOSStreamStop(s: *const Stream) -> i32 {
    // SAFETY: the caller's word.
    status(unsafe { &*s }.stop())
}

/// Writes up to `frames` frames of `frame` bytes; how many there was room
/// for.
///
/// # Safety
/// As above; `frame` is the format's, and `data` holds that much.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpOSStreamWrite(s: *const Stream, data: *const u8, frames: u32, frame: u32) -> u32 {
    // SAFETY: the caller's word.
    let (s, data) = unsafe { (&*s, core::slice::from_raw_parts(data, frames as usize * frame as usize)) };
    let (a, b) = s.space(frames);
    // SAFETY: the stream's room, which only this thread fills.
    let (a, b) = unsafe { (&mut *a, &mut *b) };
    let (first, rest) = data.split_at(a.len());
    a.copy_from_slice(first);
    b.copy_from_slice(&rest[..b.len()]);
    let written = ((a.len() + b.len()) / frame.max(1) as usize) as u32;
    s.commit(written);
    written
}

/// Frames written and not yet taken.
///
/// # Safety
/// As above.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpOSStreamPadding(s: *const Stream) -> u32 {
    // SAFETY: the caller's word.
    unsafe { &*s }.padding()
}

/// The frames heard, and when that was so (units of 100 ns).
///
/// # Safety
/// As above; both can be written.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpOSStreamPosition(s: *const Stream, frames: *mut u64, time: *mut u64) {
    // SAFETY: the caller's word.
    unsafe {
        let p = (*s).position();
        frames.write(p.frames);
        time.write(p.time);
    }
}

/// Ends the stream.
///
/// # Safety
/// As above; the stream is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpOSStreamClose(s: *mut Stream) {
    // SAFETY: from `OpOSStreamOpen`.
    drop(unsafe { Box::from_raw(s) });
}
