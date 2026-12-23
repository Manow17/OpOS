//! Self-tests of the controllers' table (Phase 7; piece 9 adds the USB
//! gamepads' tests).

use super::{TestResult, Tests};
use crate::ntstatus::*;
use crate::sync::SpinLock;
use crate::{pads, sched, time};
use alloc::format;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::pads::{self as abi, ANY};
use opos_winabi::plain::Plain;

pub const TESTS: Tests = &[
    ("injected_pads_are_read_back", injected_pads_are_read_back),
    ("pads_keep_each_reports_bytes", pads_keep_each_reports_bytes),
    ("pads_stop_with_their_handle", pads_stop_with_their_handle),
];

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

/// A program as a controller: attached, read back exactly, its
/// packets counting changes and its reports all, a waiter woken by one, and gone with its handle.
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
    check!(first.buttons == 0x1000 && first.left_x == -32768 && first.time != 0 && first.instance == pad.instance);
    inject(&writer, slot, 0, 0x1000).map_err(nt)?;
    let same: abi::PadState = call(&reader, abi::STATE, &slot).map_err(nt)?;
    check!(same.packet == first.packet && same.reports == first.reports + 1 && same.time >= first.time);
    let mut raw = [0u8; 12];
    let n = pads::ioctl(&reader, abi::REPORT, abi::ReportRequest { slot, what: 0 }.as_bytes(), &mut raw).map_err(nt)?;
    check!(n == 12 && raw[..2] == 0x1000u16.to_le_bytes() && raw[4..6] == (-32768i16).to_le_bytes());

    // A waiter: its time runs out, then a report wakes it early.
    let wait = |timeout| call::<_, abi::PadsNow>(&reader, abi::WAIT, &abi::WaitPads { serial: after.serial, slot, reports: same.reports, timeout });
    let start = time::now_us();
    check!(wait(20).map_err(nt)?.reports == same.reports && time::now_us() - start >= 20_000);
    let other = writer.clone();
    let t = sched::spawn("pad", move || {
        sched::sleep_ms(20);
        let _ = inject(&other, slot, 0, 0x1000);
    });
    let now = wait(10_000).map_err(nt)?;
    t.join();
    check!(now.reports == same.reports + 1 && now.serial == after.serial);

    // What is refused.
    check!(call::<_, abi::PadState>(&reader, abi::STATE, &8u32).err() == Some(INVALID_PARAMETER));
    check!(call::<_, abi::PadState>(&reader, abi::STATE, &0u64).err() == Some(INFO_LENGTH_MISMATCH));
    check!(pads::ioctl(&reader, abi::REPORT, abi::ReportRequest { slot, what: 0 }.as_bytes(), &mut raw[..11]) == Err(BUFFER_TOO_SMALL));
    check!(pads::ioctl(&reader, 0x8001_0007, &[], &mut []) == Err(INVALID_DEVICE_REQUEST));
    check!(pads::ioctl(&reader, abi::REPORT, abi::ReportRequest { slot, what: abi::WITH_ID | 1 }.as_bytes(), &mut raw) == Err(INVALID_PARAMETER));
    check!(inject(&writer, slot, 1, 0) == Err(INVALID_DEVICE_STATE));

    // Closing the handle that attached it unplugs it.
    drop(writer);
    check!(list(&reader).map_err(nt)?.present == before.present);
    check!(call::<_, abi::PadState>(&reader, abi::STATE, &slot).err() == Some(DEVICE_NOT_CONNECTED));
    Ok(())
}

/// A controller of the test's own, unplugged when dropped.
struct Plugged(u32);

impl Plugged {
    fn new(descriptor: &[u8], motors: Option<Arc<dyn pads::Motors>>) -> Result<Self, &'static str> {
        let pad = abi::Pad { kind: abi::HID, flags: abi::CAN_RUMBLE, report: 4, ..abi::Pad::zeroed() };
        pads::attach(&pad, descriptor, motors).map(Self).ok_or("no free slot")
    }
}

impl Drop for Plugged {
    fn drop(&mut self) {
        pads::detach(self.0);
    }
}

/// A controller with two report IDs: each one's last report is kept.
fn pads_keep_each_reports_bytes() -> TestResult {
    // Report IDs 1 and 7, a long item and an item with 0x85 as its data.
    const DESCRIPTOR: &[u8] = &[0x05, 0x01, 0x85, 0x01, 0xFE, 0x02, 0x10, 0x85, 0x09, 0x26, 0x85, 0x0A, 0x85, 0x07];
    let h = pads::open();
    let pad = Plugged::new(DESCRIPTOR, None)?;
    let read = |what: u32| {
        let mut b = [0u8; 64];
        pads::ioctl(&h, abi::REPORT, abi::ReportRequest { slot: pad.0, what }.as_bytes(), &mut b).map(|n| b[..n].to_vec())
    };
    check!(read(0) == Ok(Vec::new()) && read(1).as_deref() == Ok(DESCRIPTOR) && read(abi::WITH_ID | 7) == Ok(Vec::new()));
    for raw in [&[1u8, 0x11][..], &[7, 0x22, 0x33], &[1, 0x44, 0x55, 0x66, 0x77], &[7, 0x88]] {
        pads::report(pad.0, abi::PadState::zeroed(), raw);
        check!(read(0).as_deref() == Ok(&raw[..raw.len().min(4)]));
    }
    check!(read(abi::WITH_ID | 1).as_deref() == Ok(&[1, 0x44, 0x55, 0x66][..]) && read(abi::WITH_ID | 7).as_deref() == Ok(&[7, 0x88][..]));
    for what in [2, abi::WITH_ID, abi::WITH_ID | 9, abi::WITH_ID | 10, 0x200 | 1, u32::MAX] {
        check!(read(what) == Err(INVALID_PARAMETER));
    }
    // An ID the descriptor lacks counts, but has no bytes.
    pads::report(pad.0, abi::PadState::zeroed(), &[9, 9]);
    let state: abi::PadState = call(&h, abi::STATE, &pad.0).map_err(name)?;
    check!(state.reports == 5 && state.packet == 0 && read(0).as_deref() == Ok(&[7, 0x88][..]));
    Ok(())
}

/// The motors stop when the handle that last set them closes, not when
/// another does; CANCEL ends a handle's waits, now and later, and no other's.
fn pads_stop_with_their_handle() -> TestResult {
    struct Heard(SpinLock<Vec<(u16, u16)>>);
    impl pads::Motors for Heard {
        fn rumble(&self, low: u16, high: u16) {
            self.0.lock().push((low, high));
        }
    }
    let heard = Arc::new(Heard(SpinLock::new(Vec::with_capacity(8))));
    let pad = Plugged::new(&[], Some(heard.clone()))?;
    let slot = pad.0;
    let (first, second) = (pads::open(), pads::open());
    let rumble = |h: &pads::Handle, low, high| pads::ioctl(h, abi::RUMBLE, abi::Rumble { slot, low, high }.as_bytes(), &mut []);
    check!(rumble(&first, 1, 2) == Ok(0) && rumble(&second, 3, 4) == Ok(0));
    drop(first);
    check!(heard.0.lock()[..] == [(1, 2), (3, 4)]);
    drop(second);
    check!(heard.0.lock()[..] == [(1, 2), (3, 4), (0, 0)]);

    let (h, other) = (pads::open(), pads::open());
    let serial = list(&h).map_err(name)?.serial;
    let wait = move |h: &pads::Handle, timeout| call::<_, abi::PadsNow>(h, abi::WAIT, &abi::WaitPads { serial, slot, reports: 0, timeout }).map(|n| n.reports);
    let (theirs, start) = (h.clone(), time::now_us());
    let ended = Arc::new(SpinLock::new(None));
    let result = ended.clone();
    let t = sched::spawn("pad", move || {
        let r = wait(&theirs, 10_000);
        *result.lock() = Some(r);
    });
    sched::sleep_ms(20);
    check!(pads::ioctl(&h, abi::CANCEL, &[0], &mut []) == Err(INFO_LENGTH_MISMATCH));
    check!(pads::ioctl(&h, abi::CANCEL, &[], &mut []) == Ok(0));
    t.join();
    check!(*ended.lock() == Some(Err(CANCELLED)) && time::now_us() - start < 9_000_000);
    check!(wait(&h, u32::MAX) == Err(CANCELLED) && wait(&other, 1) == Ok(0));
    Ok(())
}
