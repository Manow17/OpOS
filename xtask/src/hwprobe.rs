//! The probe stick (`opos.probe`): its test in QEMU, where no disk may
//! change, and `cargo xtask probe`, which turns the text it showed into a
//! recording for `opos-xe-model`. Piece 22's.

use crate::qemu::Qemu;
use std::path::Path;

/// Called by the step `install`; its lines of the report.
pub fn run(_q: &Qemu, _iso: &Path, _dir: &Path) -> Result<String, String> {
    Ok(crate::gpu::absent("the probe", 22))
}

pub fn command(_args: &[String]) -> Result<(), String> {
    Err("reading the probe's text is not there yet (piece 22)".into())
}
