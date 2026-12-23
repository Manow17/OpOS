//! The compositor's GPU renderer against the reference pictures. Piece 13's.

use super::{Part, Run, absent};

/// Called by the step `gpu`.
pub fn run(_: &Run) -> Result<Part, String> {
    Ok(Part { report: absent("the GPU renderer", 13), ..Part::default() })
}
