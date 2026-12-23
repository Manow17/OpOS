//! Game controllers for DLLs: the control codes of `\Device\Pads`
//! ([`opos_winabi::pads`]) as functions, for XInput, DirectInput, `hid.dll`,
//! user32's raw input and winmm's joysticks.
//!
//! The device is opened when first asked for and stays open for the life
//! of the process; the motors it set stop when that ends. A thread that
//! waits and is joined later waits with a [`Waiter`]. Errors are NTSTATUS codes. Where the device does not
//! exist every function returns the status of opening it, and the next
//! call tries again: to a program that is a system with no controllers.

#![no_std]

pub use opos_winabi::pads as abi;

use abi::{Inject, PadState, Pads, PadsNow, ReportRequest, Rumble, WaitPads};
use core::ptr::null;
use core::sync::atomic::{AtomicUsize, Ordering};
use opos_winabi::plain::Plain;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreateFile(out: *mut usize, access: u32, oa: *const ObjectAttributes, iosb: *mut [u64; 2], size: usize, attributes: u32, share: u32, disposition: u32, options: u32, ea: *const u8, ea_len: u32) -> i32;
    fn NtDeviceIoControlFile(h: usize, event: usize, apc: usize, ctx: usize, iosb: *mut [u64; 2], code: u32, inp: *const u8, in_len: u32, out: *mut u8, out_len: u32) -> i32;
    fn NtClose(h: usize) -> i32;
}

/// OBJECT_ATTRIBUTES.
#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root: usize,
    name: *const UnicodeString,
    attributes: u32,
    security: usize,
    qos: usize,
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum: u16,
    buffer: *const u16,
}

/// The device, opened once (0: not yet).
static DEVICE: AtomicUsize = AtomicUsize::new(0);

fn open() -> Result<usize, i32> {
    const LEN: usize = abi::DEVICE.len();
    let mut path = [0u16; LEN];
    for (to, from) in path.iter_mut().zip(abi::DEVICE.bytes()) {
        *to = u16::from(from);
    }
    let bytes = size_of_val(&path) as u16;
    let name = UnicodeString { length: bytes, maximum: bytes, buffer: path.as_ptr() };
    // OBJ_CASE_INSENSITIVE, not inherited.
    let oa = ObjectAttributes { length: size_of::<ObjectAttributes>() as u32, root: 0, name: &name, attributes: 0x40, security: 0, qos: 0 };
    let (mut h, mut iosb) = (0, [0u64; 2]);
    // GENERIC_READ | GENERIC_WRITE | SYNCHRONIZE, shared, FILE_OPEN.
    // SAFETY: our structures, alive for the call.
    let s = unsafe { NtCreateFile(&mut h, 0xC010_0000, &oa, &mut iosb, 0, 0, 3, 1, 0, null(), 0) };
    if s < 0 { Err(s) } else { Ok(h) }
}

fn device() -> Result<usize, i32> {
    let h = DEVICE.load(Ordering::Acquire);
    if h != 0 {
        return Ok(h);
    }
    let h = open()?;
    match DEVICE.compare_exchange(0, h, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => Ok(h),
        Err(other) => {
            // Another thread was first.
            // SAFETY: our handle, which nobody else has seen.
            unsafe { NtClose(h) };
            Ok(other)
        }
    }
}

/// One control code on the process's handle: the bytes it gave.
fn control(code: u32, inp: &[u8], out: &mut [u8]) -> Result<usize, i32> {
    control_on(device()?, code, inp, out)
}

/// One control code on `h`, which completes in the call.
fn control_on(h: usize, code: u32, inp: &[u8], out: &mut [u8]) -> Result<usize, i32> {
    let mut iosb = [0u64; 2];
    // SAFETY: the slices and our status block; the kernel is done with them
    // when the call returns.
    let s = unsafe { NtDeviceIoControlFile(h, 0, 0, 0, &mut iosb, code, inp.as_ptr(), inp.len() as u32, out.as_mut_ptr(), out.len() as u32) };
    if s < 0 { Err(s) } else { Ok(iosb[1] as usize) }
}

/// A code whose answer is an `O`.
fn ask<O: Plain>(code: u32, inp: &[u8]) -> Result<O, i32> {
    let mut out = O::zeroed();
    control(code, inp, out.as_bytes_mut())?;
    Ok(out)
}

/// The controllers there are.
pub fn list() -> Result<Pads, i32> {
    ask(abi::LIST, &[])
}

/// What controller `slot` is doing.
pub fn state(slot: u32) -> Result<PadState, i32> {
    ask(abi::STATE, slot.as_bytes())
}

/// Controller `slot`'s last input report (`what` 0), its report descriptor
/// (1) or its last report with an ID ([`abi::WITH_ID`]` | id`); how many bytes of `out` it took.
pub fn report(slot: u32, what: u32, out: &mut [u8]) -> Result<usize, i32> {
    control(abi::REPORT, ReportRequest { slot, what }.as_bytes(), out).map(|n| n.min(out.len()))
}

/// Sets the motors of controller `slot`: the left, slow one and the right,
/// fast one. They stop when the process ends.
pub fn rumble(slot: u32, low: u16, high: u16) -> Result<(), i32> {
    control(abi::RUMBLE, Rumble { slot, low, high }.as_bytes(), &mut []).map(|_| ())
}

/// Waits until a controller has come or gone since `serial`, or `slot`'s
/// `PadState::reports` is not `reports` ([`abi::ANY`]: no slot), or
/// `timeout_ms` have passed (`u32::MAX`: no limit); the serial and the
/// reports now, which are the ones given after a timeout.
pub fn wait(serial: u32, slot: u32, reports: u32, timeout_ms: u32) -> Result<PadsNow, i32> {
    ask(abi::WAIT, WaitPads { serial, slot, reports, timeout: timeout_ms }.as_bytes())
}

/// Waits that another thread can end: a handle of its own.
pub struct Waiter(usize);

impl Waiter {
    pub fn new() -> Result<Waiter, i32> {
        open().map(Waiter)
    }

    /// [`wait`], until [`Waiter::cancel`]: then STATUS_CANCELLED.
    pub fn wait(&self, serial: u32, slot: u32, reports: u32, timeout_ms: u32) -> Result<PadsNow, i32> {
        let mut now = PadsNow::zeroed();
        control_on(self.0, abi::WAIT, WaitPads { serial, slot, reports, timeout: timeout_ms }.as_bytes(), now.as_bytes_mut())?;
        Ok(now)
    }

    /// Ends every wait of this waiter, now and later. Whoever joins the
    /// waiting thread calls it first: closing a handle ends no wait.
    pub fn cancel(&self) {
        let _ = control_on(self.0, abi::CANCEL, &[], &mut []);
    }
}

impl Drop for Waiter {
    fn drop(&mut self) {
        // SAFETY: our handle, which nobody uses any more.
        unsafe { NtClose(self.0) };
    }
}

/// For tests, when booted with `opos.fakes`: gives controller `slot` the
/// state (`what` 0), attaches one (1; [`abi::ANY`]: in the first free slot)
/// or detaches it (2). It also goes when the process ends.
pub fn inject(slot: u32, what: u32, state: &PadState) -> Result<(), i32> {
    control(abi::INJECT, Inject { slot, what, state: *state }.as_bytes(), &mut []).map(|_| ())
}

#[cfg(test)]
mod tests {
    /// The host is Windows, which has no such device.
    #[test]
    fn without_the_device() {
        const OBJECT_NAME_NOT_FOUND: i32 = 0xC000_0034u32 as i32;
        for _ in 0..2 {
            assert_eq!(super::list().err(), Some(OBJECT_NAME_NOT_FOUND));
        }
        assert_eq!(super::Waiter::new().err(), Some(OBJECT_NAME_NOT_FOUND));
        assert_eq!(super::rumble(0, 1, 1), Err(OBJECT_NAME_NOT_FOUND));
        assert_eq!(super::report(0, 0, &mut [0; 4]), Err(OBJECT_NAME_NOT_FOUND));
    }
}
