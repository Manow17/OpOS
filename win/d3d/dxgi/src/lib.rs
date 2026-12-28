//! `opos-d3d-dxgi`: DXGI. ARCHITECTURE.md, "DXGI". Phase 9 piece 13.
//!
//! * `functions.rs`: what dxgi.dll exports;
//! * `factory.rs`, `adapter.rs`, `output.rs`, `modes.rs`: whom a program can
//!   draw with, and what screens there are;
//! * `draws.rs`: what a swap chain asks of the device it was made with, and
//!   what it gives Direct3D 9; `device.rs`: how the two find each other;
//! * `asked.rs`: which chains Windows makes, and how it refuses the others;
//! * `swap.rs`: the chain as programs hold it; `pictures.rs`: its buffers and
//!   their way to the screen; `latency.rs`: how many may be on it;
//! * `colors.rs`: format 89 and gamma ramps, drawn in on that way;
//! * `screen.rs`: full screen, a window over all of it; `hooks.rs`: Alt+Enter;
//! * `testing.rs`: a device to try chains with, on the host alone;
//! * `answers.rs`, `com.rs`, `events.rs`, `sys.rs`: errors and out pointers,
//!   programs' objects, what is registered and never told, Windows's calls.

#![no_std]
#![allow(non_snake_case)] // the functions have Microsoft's names

extern crate alloc;
#[cfg(test)]
extern crate std;

#[macro_use]
mod answers;
mod adapter;
mod asked;
mod colors;
mod com;
mod device;
mod draws;
mod events;
mod factory;
mod functions;
mod hooks;
mod latency;
mod modes;
mod output;
mod pictures;
mod screen;
mod swap;
mod sys;
#[cfg(any(test, feature = "host"))]
mod testing;

pub use adapter::Adapter;
use answers::code;
pub use com::Com;
pub use device::{IDrawsSource, Settings, Source, adapter, default_adapter};
pub use draws::{BackBuffer, ChainDesc, Draws, Model, Presents, chain};
pub use functions::*;
#[cfg(any(test, feature = "host"))]
pub use testing::{ITestDevice, OposTestDevice};
