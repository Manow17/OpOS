//! `opos-shader`: the one form every shader is written in (its definition
//! is `opos_gputypes::shader`, passed on here).
//!
//! * `build.rs`: [`Builder`], which writes one; `check.rs`: whether one is
//!   valid; `text.rs`: as text and back; `visit.rs`: what an operation uses.
//! * [`arith`]: what each operation gives, to the bit.
//! * [`run`]: how compiled code and the interpreter are called;
//!   `interpret.rs`: the interpreter.
//! * `random.rs` (feature `random`): random valid shaders, for tests.

#![no_std]

extern crate alloc;

pub mod arith;
mod build;
pub mod check;
mod interpret;
#[cfg(feature = "random")]
pub mod random;
pub mod run;
mod text;
mod visit;

pub use build::Builder;
pub use interpret::reach;
pub use check::{check, plain};
pub use opos_gputypes::shader::*;
pub use text::{SYSTEM_VALUES, read, write};
pub use visit::{blocks, uses, uses_mut};
