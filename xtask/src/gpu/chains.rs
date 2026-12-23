//! Windows that present whole pictures (`gpu/tests/chains`). Piece 15's.

use super::{Part, Run, absent};

/// Called by the step `gpu`.
pub fn run(_: &Run) -> Result<Part, String> {
    Ok(Part { report: absent("windows with chains", 15), ..Part::default() })
}
