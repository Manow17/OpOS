//! Sample mathematics for OpOS's sound: the mixer (`audiodg.exe`), the
//! audio DLLs, XAudio2's engine and the test harness all compute with this
//! crate, so a test can work out on the host exactly what OpOS plays.
//!
//! | Module | What |
//! |---|---|
//! | [`convert`] | 8, 16, 24 and 32-bit integers and float, to `f32` and back |
//! | [`mix`] | channel matrices, volume ramps, adding a stream to a mix |
//! | [`resample`] | the windowed-sinc polyphase resampler |
//! | [`wav`](mod@wav) | the WAV reader, for files nobody checked |
//! | [`adpcm`](mod@adpcm) | MS ADPCM, a block at a time |
//! | [`measure`] | tones, noise, spectrum, signal to noise: what tests use |
//!
//! Samples are interleaved everywhere. Nothing here allocates except
//! [`Resampler::new`] and [`measure`]. The kernel cannot use this crate: it
//! is built without floating point.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod adpcm;
pub mod convert;
pub mod measure;
pub mod mix;
pub mod resample;
pub mod wav;

pub use adpcm::adpcm;
pub use convert::{Sample, from_f32, to_f32};
pub use mix::{Matrix, Ramp};
pub use resample::Resampler;
pub use wav::{Wav, WavError, WavFormat, wav};
