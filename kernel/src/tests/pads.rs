//! Self-tests of the controllers' table (Phase 7; piece 9 adds the USB
//! gamepads' tests).

use super::{TestResult, Tests};
use crate::ntstatus::*;
use crate::{pads, sched, time};
use alloc::format;
use opos_winabi::pads::{self as abi, ANY};
use opos_winabi::plain::Plain;

pub const TESTS: Tests = &[("injected_pads_are_read_back", injected_pads_are_read_back)];

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(format!("check failed: {}", stringify!($cond)));
        }
    };
}

fn call<I: Plain, O: Plain>(h: &pads::Handle, code: u32, inp: &I) -> Result<O, NtStatus> {
    let mut o = O::zeroed();
    pads::ioctl(h, code, inp.as_bytes(), o.as_bytes_mut()).map(|_| o)
}

fn list(h: &pads::Handle) -> Result<abi::Pads, NtStatus> {
    let mut v = abi::Pads::zeroed();
    pads::ioctl(h, abi::LIST, &[], v.as_bytes_mut()).map(|_| v)
}

fn inject(h: &pads::Handle, slot: u32, what: u32, buttons: u16) -> Result<(), NtStatus> {
    let state = abi::PadState { buttons, left_x: -32768, ..abi::PadState::zeroed() };
    pads::ioctl(h, abi::INJECT, abi::Inject { slot, what, state }.as_bytes(), &mut []).map(|_| ())
}

/// A program as a controller: attached, read back exactly, its packets
/// counting changes only, a waiter woken by one, and gone with its handle.
fn injected_pads_are_read_back() -> TestResult {
    let nt = |e: NtStatus| format!("{} ({:#x})", name(e), e as u32);
    let (reader, writer) = (pads::open(), pads::open());
    let before = list(&reader).map_err(nt)?;
    inject(&writer, ANY, 1, 0x1000).map_err(nt)?;
    let after = list(&reader).map_err(nt)?;
    let slot = (after.present & !before.present).trailing_zeros();
    check!((slot as usize) < abi::SLOTS && after.serial != before.serial);
    let pad = &after.pads[slot as usize];
    check!(pad.kind == abi::INJECTED && pad.instance != 0 && pad.flags == abi::CAN_RUMBLE && pad.report == 12);

    let first: abi::PadState = call(&reader, abi::STATE, &slot).map_err(nt)?;
    check!(first.buttons == 0x1000 && first.left_x == -32768 && first.time != 0);
    inject(&writer, slot, 0, 0x1000).map_err(nt)?;
    let same: abi::PadState = call(&reader, abi::STATE, &slot).map_err(nt)?;
    check!(same.packet == first.packet && same.time >= first.time);
    let mut raw = [0u8; 12];
    let n = pads::ioctl(&reader, abi::REPORT, abi::ReportRequest { slot, what: 0 }.as_bytes(), &mut raw).map_err(nt)?;
    check!(n == 12 && raw[..2] == 0x1000u16.to_le_bytes() && raw[4..6] == (-32768i16).to_le_bytes());

    // A waiter: its time runs out, then a change wakes it early.
    let wait = |timeout| call::<_, abi::PadsNow>(&reader, abi::WAIT, &abi::WaitPads { serial: after.serial, slot, packet: first.packet, timeout });
    let start = time::now_us();
    check!(wait(20).map_err(nt)?.packet == first.packet && time::now_us() - start >= 20_000);
    let other = writer.clone();
    let t = sched::spawn("pad", move || {
        sched::sleep_ms(20);
        let _ = inject(&other, slot, 0, 0x2000);
    });
    let now = wait(10_000).map_err(nt)?;
    t.join();
    check!(now.packet == first.packet.wrapping_add(1) && now.serial == after.serial);

    // What is refused.
    check!(call::<_, abi::PadState>(&reader, abi::STATE, &8u32).err() == Some(INVALID_PARAMETER));
    check!(call::<_, abi::PadState>(&reader, abi::STATE, &0u64).err() == Some(INFO_LENGTH_MISMATCH));
    check!(pads::ioctl(&reader, abi::REPORT, abi::ReportRequest { slot, what: 0 }.as_bytes(), &mut raw[..11]) == Err(BUFFER_TOO_SMALL));
    check!(pads::ioctl(&reader, 0x8001_0007, &[], &mut []) == Err(INVALID_DEVICE_REQUEST));
    check!(inject(&writer, slot, 1, 0) == Err(INVALID_DEVICE_STATE));

    // Closing the handle that attached it unplugs it.
    drop(writer);
    check!(list(&reader).map_err(nt)?.present == before.present);
    check!(call::<_, abi::PadState>(&reader, abi::STATE, &slot).err() == Some(DEVICE_NOT_CONNECTED));
    Ok(())
}
