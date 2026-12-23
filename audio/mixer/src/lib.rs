//! The core of `audiodg.exe`, the audio mixer: a pass over the streams'
//! rings into the device's buffer, without a system call and without an
//! allocation. The process around it, with its two threads, is `audiodg/`.
//!
//! | Module | What |
//! |---|---|
//! | [`shared`] | the memory a program and the mixer both use |
//! | [`voice`] | one stream: its ring, its volumes, its resampler, what was mixed |
//! | [`list`] | the streams of a pass, handed from the second thread to the first |
//! | [`engine`] | the pass: what is due, the mix, what came too late |
//! | [`faults`] | what came too late, kept for the log |
//!
//! Three rules hold everywhere here:
//!
//! * **Programs are not trusted.** They write their rings while the mixer
//!   reads them. Samples are copied out once and then checked, and counters
//!   are only ever compared, never used as an address.
//! * **A pass allocates nothing** and frees nothing: all its memory exists
//!   when the voice or the engine is made.
//! * **Exact where it can be.** A stream at 48 kHz and full volume, alone,
//!   reaches the device unchanged; the tests with sound rest on that.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod engine;
pub mod faults;
pub mod list;
pub mod shared;
pub mod voice;

#[cfg(test)]
mod tests;

pub use engine::{Device, Engine, Report};
pub use faults::{By, Fault, Faults};
pub use list::{Entry, List, Mailbox};
pub use shared::Shared;
pub use voice::Voice;

/// Units of 100 ns in a period of the mix.
pub const PERIOD_TIME: u64 = opos_winabi::audio::PERIOD as u64 * 10_000_000 / opos_winabi::audio::RATE as u64;

/// `n` times `value`, every element written, so that no page of it is
/// touched for the first time in a pass (zeroed memory often is not there
/// until then).
pub(crate) fn memory<T: Copy>(n: usize, value: T) -> alloc::boxed::Box<[T]> {
    let mut m = alloc::vec![value; n].into_boxed_slice();
    for x in &mut m {
        // SAFETY: a valid reference; volatile, so that it is not left out.
        unsafe { core::ptr::write_volatile(x, value) };
    }
    m
}

/// A volume as a factor: what is not a number is 0, the rest is 0 to 1.
pub(crate) fn factor(volume: f32) -> f32 {
    if volume.is_nan() { 0.0 } else { volume.clamp(0.0, 1.0) }
}

/// A level as a factor.
pub(crate) fn level(l: &opos_winabi::audio::Level) -> f32 {
    if l.muted != 0 { 0.0 } else { factor(l.volume) }
}
