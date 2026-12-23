//! The global page table, which the screen and the rings use.

use crate::Mmio;
use alloc::sync::Arc;
use opos_gputypes::Error;

/// The global table (20). Works without `Xe::start`, for the screen.
pub struct GlobalTable(());
impl GlobalTable {
    pub fn over(mmio: Arc<dyn Mmio>) -> Arc<GlobalTable> {
        let _ = mmio;
        unimplemented!("Phase 8 piece 20")
    }
    /// The address.
    pub fn map(&self, frames: &[u64], screen: bool) -> Result<u32, Error> {
        let _ = (frames, screen);
        Err(Error::Unsupported)
    }
    pub fn unmap(&self, address: u32, pages: u32) {
        let _ = (address, pages);
        unimplemented!("Phase 8 piece 20")
    }
}
