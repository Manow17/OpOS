//! `opos-xe-user`: Xe-LP as a back end of the graphics layer: it writes the
//! states and batches that the kernel's driver starts.

#![no_std]

extern crate alloc;

use alloc::sync::Arc;
use opos_gputypes::{Backend, Error, System};
use opos_winabi::gpu::Adapter;

/// Opens the back end (`opos_gputypes::Open`).
pub fn backend(system: Arc<dyn System>, adapter: &Adapter) -> Result<Arc<dyn Backend>, Error> {
    let _ = (system, adapter);
    Err(Error::Unsupported)
}

const _: opos_gputypes::Open = backend;
