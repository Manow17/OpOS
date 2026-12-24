//! Chains: windows that present whole pictures (Phase 8 piece 15).
//! ARCHITECTURE.md, "Windows that present whole pictures", has the design.

use super::Handle;
use super::device::Device;
use crate::ntstatus::*;
use crate::proc::Process;
use alloc::sync::Arc;

/// The device's calls CHAIN, PRESENT, SHOWN, RELEASE and LOOK.
pub fn ioctl(h: &Handle, p: &Arc<Process>, code: u32, inp: &[u8], out: &mut [u8]) -> Result<usize, NtStatus> {
    let _ = (h, p, code, inp, out);
    Err(NOT_SUPPORTED) // piece 15
}

/// A device ends, and its chains with it.
pub fn device_ending(_: &Arc<Device>) {} // piece 15
