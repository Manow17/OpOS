//! `opos-dxbc`: the bytecode of shader models 4.0 to 5.1 (Direct3D 10 and 11),
//! read into the shared shader form.
//!
//! * [`parse`] reads a container into a [`Program`]; [`Program::translate`]
//!   writes it in the form, once its registers have places.
//! * `ops.rs`: every instruction by number and name; `token.rs`: [`Code`],
//!   what a shader's words say, with nothing left out; `decode.rs`,
//!   `encode.rs`: words to that and back; `show.rs`: the listing, in the words
//!   of Microsoft's disassembler.
//! * `tree.rs`: the instructions as nested blocks; `declared.rs`: what the
//!   declarations say; `links.rs`: where in the form each input and output
//!   register lies.
//! * `translate.rs` and its folder: one block after the other into the form.
//!
//! Registers are untyped, so each component of a temporary is a variable of
//! 32 bits; the passes make values of them. What a shader leaves undefined
//! (a register never written, an index beyond an array) reads as 0 where that
//! is free.
//!
//! `windows/README.md` says how WARP, Windows's software GPU, judges all this.

#![no_std]

extern crate alloc;

mod declared;
mod decode;
mod encode;
mod links;
mod ops;
mod program;
mod show;
mod token;
mod translate;
mod tree;

pub use decode::{Error, decode};
pub use encode::encode;
pub use ops::{Opcode, Reads};
pub use program::{Program, parse};
pub use show::{Line, LineOf};
pub use token::*;

/// Goes up with every change of what `translate` gives for the same input.
pub const VERSION: u32 = 1;
