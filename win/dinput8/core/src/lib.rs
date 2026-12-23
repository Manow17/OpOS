//! DirectInput without Windows: everything `dinput8.dll` works out that
//! needs no system call, tested on the host.
//!
//! * `object.rs`: what a device consists of (axes, buttons, POVs, keys),
//!   and the constants and GUIDs that name them;
//! * `keyboard.rs`, `mouse.rs`: the objects of the system's two devices;
//! * `pad.rs`: the objects of a controller, from its HID descriptor, and
//!   their values in a report;
//! * `axis.rs`: an axis's range, dead zone and saturation;
//! * `format.rs`: data formats: which object goes where in a program's
//!   structure;
//! * `buffer.rs`: buffered data, with its overflow and sequence numbers;
//! * `force.rs`: effects as the two motors' strength over time.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod axis;
pub mod buffer;
pub mod force;
pub mod format;
pub mod keyboard;
pub mod mouse;
pub mod object;
pub mod pad;
