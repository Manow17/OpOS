//! `opos-edid`: the sizes a screen offers, read from its EDID (VESA's
//! E-EDID standard).

#![no_std]

extern crate alloc;

use alloc::vec::Vec;

/// Width, height and refresh rate in mHz of each mode, the preferred one
/// first. Damaged bytes give what can be read of them.
pub fn edid_modes(edid: &[u8]) -> Vec<(u32, u32, u32)> {
    let _ = edid;
    Vec::new() // piece 23
}
