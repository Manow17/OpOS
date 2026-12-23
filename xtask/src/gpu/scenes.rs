//! The test scenes in OpOS: `gpuscenes.exe` on the software adapter, a third
//! of them (`OPOS_GPU_SCENES=all`: every one), against the references in
//! `gpu/scenes/warp`; a few on a machine without AVX2 and FMA
//! (`Machine::cpu`). Piece 11's.

use super::{Part, Run, absent};

/// Called by the step `gpu`.
pub fn run(_: &Run) -> Result<Part, String> {
    Ok(Part { report: absent("GPU scenes", 11), ..Part::default() })
}
