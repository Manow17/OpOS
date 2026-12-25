//! `opos-d3d-abi`: DXGI's and Direct3D 9 to 12's interfaces as programs see
//! them, and the objects behind them. ARCHITECTURE.md, "Objects" of Phase 9.
//!
//! * `interface.rs`: [`interface!`], which makes an interface's table, what a
//!   class writes for it, and the entries between the two; [`Stub`], what a
//!   method nobody wrote answers;
//! * `objects.rs`: [`Object`], its two counts, [`Held`], [`Face`].

#![no_std]
#![allow(non_snake_case)] // the methods and fields have Microsoft's names

extern crate alloc;
#[cfg(test)]
extern crate std;

mod interface;
mod objects;
#[cfg(test)]
mod tests;

#[doc(hidden)]
pub use interface::object;
pub use interface::{IUnknown, Slot, Stub, stub};
pub use objects::{Counts, Face, Held, Object};
pub use opos_com::{E_NOINTERFACE, E_NOTIMPL, E_POINTER, Guid, IID_IUNKNOWN, S_OK, guid};
