//! What lies under the layer: `\Device\Gpu`, or, in host tests, Windows'
//! sections (the feature `host`).

#[cfg(any(test, feature = "host"))]
pub mod host;
pub mod kernel;
#[cfg(any(test, feature = "host"))]
mod screen;
mod section;

use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::Error;
use opos_gputypes::backend::System;
use opos_winabi::gpu as abi;

#[cfg(not(any(test, feature = "host")))]
use kernel as here;
#[cfg(any(test, feature = "host"))]
use host as here;

pub fn adapters() -> Vec<abi::Adapter> {
    here::adapters()
}

/// A device on the adapter with this id.
pub fn open(adapter: u32) -> Result<(Arc<dyn System>, abi::Adapter), Error> {
    here::open(adapter)
}
