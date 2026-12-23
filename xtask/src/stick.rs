//! The ISO as a USB stick (`Machine`'s `stick`): QEMU starts from it,
//! installs from it and runs the desktop. Piece 22's.

use crate::qemu::Qemu;
use std::path::Path;

/// Called by the step `install`; its lines of the report.
pub fn run(_q: &Qemu, _iso: &Path, _dir: &Path) -> Result<String, String> {
    Ok(crate::gpu::absent("starting from a USB stick", 22))
}
