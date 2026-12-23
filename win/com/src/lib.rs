//! COM objects: what OpOS's COM DLLs share.
//!
//! * `guid.rs`: [`Guid`] and [`guid`], which reads one at compile time;
//! * `object.rs`: objects with several interfaces: [`Head`], [`Face`],
//!   [`Kind`] and IUnknown's three methods ([`UNKNOWN`]);
//! * `factory.rs`: [`get_class_object`], a DLL's DllGetClassObject;
//! * `classes.rs`: [`CLASSES`], OpOS's own classes and their DLLs;
//! * `memory.rs`: [`alloc`] and [`free`], COM's task memory;
//! * `hresult.rs`: the results COM calls return.
//!
//! An object is a `#[repr(C)]` struct: a [`Head`], one [`Face`] for each
//! chain of interfaces, then its own fields. An interface pointer points to
//! a face, whose first word is the interface's table, as COM wants it, and
//! whose second leads back to the object. So the same `query`, `add_ref`
//! and `release` serve every interface of every object:
//!
//! ```text
//! #[repr(C)]
//! struct Beep { head: Head, face: Face<BeepTable> }
//! static TABLE: BeepTable = BeepTable { base: UNKNOWN, play };
//! static KIND: Kind = Kind { faces: &[(IID_IBEEP, offset_of!(Beep, face))], destroy };
//! ```

#![no_std]

#[cfg(test)]
extern crate std;

mod classes;
mod factory;
mod guid;
pub mod hresult;
mod memory;
mod object;
#[cfg(test)]
mod tests;

pub use classes::CLASSES;
pub use factory::{Create, FactoryTable, IID_ICLASSFACTORY, get_class_object};
pub use guid::{Guid, guid};
pub use hresult::*;
pub use memory::{alloc, free, process_heap};
pub use object::{Face, Head, IID_IUNKNOWN, Kind, UNKNOWN, Unknown, add_ref, query, release};
