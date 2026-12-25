//! Direct3D's step (Phase 9).
//!
//! The step `d3d` ([`step`]) runs a share of the programs of `win/tests/d3d`
//! in OpOS; there are none yet. Joined checks stand in `gpu/waits.rs`.

use crate::gpu::waits;

/// The step `d3d`.
pub fn step() -> Result<String, String> {
    crate::step("Direct3D's programs in OpOS (none yet)");
    waits::verdict("d3d", &[])?;
    Ok(String::new())
}
