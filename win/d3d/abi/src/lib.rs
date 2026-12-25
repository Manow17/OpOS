//! `opos-d3d-abi`: DXGI's and Direct3D 9 to 12's interfaces as programs see
//! them, and the objects behind them. ARCHITECTURE.md, "Objects" of Phase 9.
//!
//! * `interface.rs`: [`interface!`], which makes an interface's table, what a
//!   class writes for it, and the entries between the two; [`Stub`], what a
//!   method nobody wrote answers;
//! * `objects.rs`: [`Object`], its two counts, [`Held`], [`Face`];
//! * [`dxgi`], [`d3d9`], [`d3d10`], [`d3d11`], [`d3d12`], [`common`],
//!   [`windows`]: each API's interfaces, structures and numbers, by
//!   Microsoft's names, in the macros of `lists.rs`;
//! * [`table`]: all of them as text, held against the SDK's headers by
//!   `cargo xtask d3d-check` and by a test.

#![no_std]
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)] // everything has Microsoft's names

extern crate alloc;
#[cfg(test)]
extern crate std;

#[macro_use]
mod interface;
#[macro_use]
mod lists;
pub mod common;
pub mod d3d10;
pub mod d3d11;
pub mod d3d12;
pub mod d3d9;
pub mod dxgi;
mod objects;
pub mod table;
#[cfg(test)]
mod tests;
pub mod windows;

#[doc(hidden)]
pub use interface::object;
pub use interface::{IUnknown, Nothing, Passed, Slot, Stub, stub};
pub use windows::BOOL;
pub use objects::{Counts, Face, Held, Object};
pub use opos_com::{E_NOINTERFACE, E_NOTIMPL, E_POINTER, Guid, IID_IUNKNOWN, S_OK, guid};
