//! The writer: DXBC from the shader form (Phase 9 piece 22; it refuses until
//! then).

use crate::Unit;
use alloc::string::String;
use alloc::vec::Vec;

pub fn write(_unit: &Unit) -> Result<Vec<u8>, String> {
    Err(super::LATER.into())
}
