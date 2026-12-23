//! `opos-shader`: the one form every shader is written in (its definition
//! is `opos_gputypes::shader`, passed on here).
//!
//! * `build.rs`: [`Builder`], which writes one; `check.rs`: whether one is
//!   valid; `text.rs`: as text and back.
//! * [`run`]: how compiled code and the interpreter are called.
//! * `random.rs` (feature `random`): random valid shaders, for tests.

#![no_std]

extern crate alloc;

mod build;
mod check;
#[cfg(feature = "random")]
pub mod random;
pub mod run;
mod text;

pub use build::Builder;
pub use check::check;
pub use opos_gputypes::shader::*;
pub use text::{read, write};
