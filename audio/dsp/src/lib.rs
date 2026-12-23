//! `opos-audio`: OpOS's sample mathematics, used by the mixer, by the audio
//! DLLs and by the test harness.
//!
//! * [`convert`]: samples as programs and devices keep them, to and from
//!   the `f32` everything here computes with.
//! * [`mix`]: channel matrices, and adding streams together under a gain
//!   that moves without a click.
//! * [`resample`]: from one rate to another, a buffer at a time.
//! * [`wav`](mod@wav): WAV files, every one taken as hostile.
//!
//! The crate does no I/O and reads no clock. Samples are interleaved; a
//! frame is one sample of every channel. Only [`Resampler::new`] allocates.
//! What it needs of floating point is what the processor does itself, so
//! that the host and OpOS compute alike.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod convert;
pub mod mix;
pub mod resample;
pub mod wav;

pub use convert::{Sample, from_f32, to_f32};
pub use mix::{Matrix, Ramp};
pub use resample::Resampler;
pub use wav::{Wav, WavError, WavFormat, wav};
