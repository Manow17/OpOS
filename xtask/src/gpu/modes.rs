//! The screen's size changed under the desktop by a VNC client ([`super::vnc`])
//! and from Settings. Piece 23's.

use super::{Part, Run, absent};

/// Called by the step `gpu`.
pub fn run(_: &Run) -> Result<Part, String> {
    Ok(Part { report: absent("changes of the screen's size", 23), ..Part::default() })
}
