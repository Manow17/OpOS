//! XAudio2's objects, shared by `xaudio2_9.dll`, `xaudio2_8.dll` and
//! `xaudio2_7.dll` (`dll/`), on the engine of `opos-xaudio`; and X3DAudio's
//! mathematics, which `x3daudio1_7.dll` exports too.
//!
//! * `abi.rs`: structures, constants and codes, as programs have them.
//! * `engine.rs`: IXAudio2 of 2.9 and 2.7, and how voices are made.
//! * `instance.rs`: the engine object behind it, its locks and its thread.
//! * `voice.rs`: the voices.
//! * `format.rs`: which WAVEFORMATEX a source voice takes.
//! * `matrix.rs`: how channels go into others by default.
//! * `effect.rs`: a program's effects (XAPOs) in a voice's chain.
//! * `fx.rs`: the volume meter, the reverb and CreateFX's effects.
//! * `device.rs`: the outputs, as names, identifiers and formats.
//! * `sys.rs`: what is needed of the system.
//! * `x3d.rs`: X3DAudio.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod abi;
mod device;
mod effect;
mod engine;
mod format;
pub mod fx;
mod instance;
mod matrix;
mod sys;
mod voice;
pub mod x3d;

pub use engine::{create, create_7, effect_class, give_effect};
