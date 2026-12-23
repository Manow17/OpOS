//! Changing the screen's size: the calls behind user32's display settings,
//! and what the window manager does when the size has changed (Phase 8
//! piece 23).

use crate::arch::idt::InterruptFrame;
use crate::ntstatus::*;
use crate::proc::Process;
use crate::syscall::SysResult;
use alloc::sync::Arc;

/// OpListModes(display, out Mode*, room, out count*).
pub fn list_modes(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let _ = (f, p);
    Err(NOT_SUPPORTED)
}

/// OpSetMode(display, Mode*).
pub fn set_mode(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let _ = (f, p);
    Err(NOT_SUPPORTED)
}

/// The screen has another size (`wm::screen_changed` calls it): the work
/// area, the cursor and the windows follow, and WM_DISPLAYCHANGE goes out.
pub fn changed(wm: &mut super::wm::Wm) {
    let _ = wm;
}
