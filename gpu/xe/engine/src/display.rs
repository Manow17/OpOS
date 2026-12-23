//! The screen as the firmware left it: flips, the vertical blank, the cursor.

use crate::{GlobalTable, Mmio};
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::Error;

/// The planes the firmware lit (21, `display.rs`).
pub struct Planes(());
impl Planes {
    pub fn find(mmio: Arc<dyn Mmio>, table: Arc<GlobalTable>) -> Result<Planes, Error> {
        let _ = (mmio, table);
        Err(Error::Unsupported)
    }
    /// Width, height, refresh in mHz.
    pub fn mode(&self) -> (u32, u32, u32) {
        unimplemented!("Phase 8 piece 21")
    }
    /// DXGI's 87 or 88.
    pub fn flip(&self, address: u32, stride: u32, format: u32) {
        let _ = (address, stride, format);
        unimplemented!("Phase 8 piece 21")
    }
    pub fn flipped(&self) -> bool {
        unimplemented!("Phase 8 piece 21")
    }
    pub fn vblank(&self, on: bool) {
        let _ = on;
        unimplemented!("Phase 8 piece 21")
    }
    /// From the interrupt, before `Xe::interrupt`; true: a vertical blank.
    pub fn interrupt(&self) -> bool {
        unimplemented!("Phase 8 piece 21")
    }
    pub fn has_cursor(&self) -> bool {
        unimplemented!("Phase 8 piece 21")
    }
    pub fn cursor(&self, address: Option<u32>) {
        let _ = address;
        unimplemented!("Phase 8 piece 21")
    }
    pub fn move_cursor(&self, x: i32, y: i32) {
        let _ = (x, y);
        unimplemented!("Phase 8 piece 21")
    }
    /// Everything as the firmware left it.
    pub fn restore(&self) {
        unimplemented!("Phase 8 piece 21")
    }
    pub fn edid(&self, now: &dyn Fn() -> u64) -> Option<Vec<u8>> {
        let _ = now;
        unimplemented!("Phase 8 piece 21")
    }
}
