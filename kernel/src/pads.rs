//! The controllers' table (Phase 7, interface C): what the USB drivers put
//! in (`usb/gamepad.rs`, `xusb.rs` and `gip.rs`) and XInput, DirectInput,
//! raw input and the joystick functions read through `\Device\Pads`
//! (`opos_winabi::pads`).
//!
//! A controller has one of eight slots from when it is plugged in until it
//! is unplugged. Drivers tell the table about reports from interrupt
//! context; the table keeps the last state and the last report's bytes (of
//! each report ID) and wakes who waits. With the harness's `opos.fakes` on
//! the kernel's command line, INJECT makes a program a controller; it is
//! unplugged when the handle that attached it closes, as motors stop when
//! the handle that last set them does.

use crate::arch::cpu;
use crate::ntstatus::*;
use crate::sched::{Mutex, WaitQueue, WaitResult};
use crate::sync::SpinLock;
use crate::{fwcfg, proc, time};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use opos_winabi::pads::{self as abi, ANY, SLOTS};
use opos_winabi::plain::Plain;

/// The longest report kept, and the longest report descriptor.
const MAX_REPORT: usize = 1024;
const MAX_DESCRIPTOR: usize = 16 << 10;

/// A controller's motors. Called from thread context (it may wait on the
/// bus), never with the table locked.
pub trait Motors: Send + Sync {
    fn rumble(&self, low: u16, high: u16);
}

/// The last report with one ID: `bytes[..len]`. As long as the longest
/// report from the start, since reports come in interrupts.
struct Report {
    id: u8,
    bytes: Vec<u8>,
    len: usize,
}

struct Slot {
    pad: abi::Pad,
    state: abi::PadState,
    /// One for each report ID of the descriptor; one with ID 0 for a
    /// controller whose reports have none.
    reports: Vec<Report>,
    /// Which of them came last.
    last: usize,
    descriptor: Vec<u8>,
    motors: Option<Arc<dyn Motors>>,
    /// The handle that last set the motors ([`Handle::id`], 0: none).
    rumbler: u64,
}

struct Table {
    serial: u32,
    /// The last controller's instance number.
    instance: u32,
    slots: [Option<Slot>; SLOTS],
}

static TABLE: SpinLock<Table> = SpinLock::new(Table { serial: 1, instance: 0, slots: [const { None }; SLOTS] });

/// Threads in WAIT.
static CHANGED: WaitQueue = WaitQueue::new();

/// Held while a slot's motors are set, so that a handle that closes stops
/// only what it started itself. Taken before the table's lock.
static MOTORS: [Mutex<()>; SLOTS] = [const { Mutex::new(()) }; SLOTS];

// ------------------------------------------------- the drivers' side ----

/// The report IDs a HID report descriptor names, each once (HID 1.11,
/// 6.2.2: an item's prefix has its data's length in the low two bits, 0x84
/// is Report ID, 0xFE a long item).
fn report_ids(descriptor: &[u8]) -> Vec<u8> {
    let mut ids = Vec::new();
    let mut rest = descriptor;
    while let [prefix, after @ ..] = rest {
        let len = match prefix {
            0xFE => 2 + after.first().map_or(0, |&n| usize::from(n)),
            p => [0, 1, 2, 4][usize::from(p & 3)],
        };
        if let (0x84, Some(&id)) = (prefix & 0xFC, after[..len.min(after.len())].first()) {
            if id != 0 && !ids.contains(&id) {
                ids.push(id);
            }
        }
        rest = after.get(len..).unwrap_or_default();
    }
    ids
}

/// Gives a new controller a slot; None if all are taken (or its report
/// descriptor is longer than any real one). From the enumeration thread.
/// `pad`'s instance and descriptor length are filled in here.
pub fn attach(pad: &abi::Pad, descriptor: &[u8], motors: Option<Arc<dyn Motors>>) -> Option<u32> {
    attach_at(ANY, pad, descriptor, motors)
}

fn attach_at(slot: u32, pad: &abi::Pad, descriptor: &[u8], motors: Option<Arc<dyn Motors>>) -> Option<u32> {
    if descriptor.len() > MAX_DESCRIPTOR {
        return None;
    }
    let report = (pad.report as usize).min(MAX_REPORT);
    let mut ids = report_ids(descriptor);
    if ids.is_empty() {
        ids.push(0);
    }
    let new = Slot {
        pad: abi::Pad { report: report as u32, descriptor: descriptor.len() as u32, reserved: 0, ..*pad },
        state: abi::PadState::zeroed(),
        reports: ids.into_iter().map(|id| Report { id, bytes: alloc::vec![0; report], len: 0 }).collect(),
        last: 0,
        descriptor: descriptor.to_vec(),
        motors,
        rumbler: 0,
    };
    let i = {
        let mut t = TABLE.lock();
        let i = if slot == ANY { t.slots.iter().position(Option::is_none) } else { Some(slot as usize).filter(|&i| i < SLOTS && t.slots[i].is_none()) };
        // (Without a free slot `new` is dropped after the lock.)
        let i = i?;
        t.instance += 1;
        t.serial = t.serial.wrapping_add(1);
        let instance = t.instance;
        let s = t.slots[i].insert(new);
        (s.pad.instance, s.state.instance) = (instance, instance);
        i
    };
    CHANGED.wake_all();
    Some(i as u32)
}

/// An input report came: `raw` with its ID's byte if it has one, `state` the
/// last one where the report has none of it. From interrupt context, for
/// every report; `time`, `reports`, `instance` and `packet` are filled in
/// here.
pub fn report(slot: u32, state: abi::PadState, raw: &[u8]) {
    let now = time::now_100ns();
    {
        let mut t = TABLE.lock();
        let Some(s) = t.slots.get_mut(slot as usize).and_then(Option::as_mut) else { return };
        let old = s.state;
        let moved = controls(&state) != controls(&old);
        s.state = abi::PadState {
            time: now,
            reports: old.reports.wrapping_add(1),
            instance: old.instance,
            packet: old.packet.wrapping_add(u32::from(moved)),
            ..state
        };
        // (One with an ID its descriptor lacks changes the state alone.)
        let kept = s.reports.iter().position(|r| r.id == 0 || raw.first() == Some(&r.id));
        if let Some(i) = kept {
            let r = &mut s.reports[i];
            r.len = raw.len().min(r.bytes.len());
            r.bytes[..r.len].copy_from_slice(&raw[..r.len]);
            s.last = i;
        }
    }
    CHANGED.wake_all();
}

/// What a state says of the controls: its bytes from the buttons on.
fn controls(state: &abi::PadState) -> &[u8] {
    &state.as_bytes()[core::mem::offset_of!(abi::PadState, buttons)..]
}

/// The controller in `slot` is gone. From the enumeration thread.
pub fn detach(slot: u32) {
    let old = {
        let mut t = TABLE.lock();
        let old = t.slots.get_mut(slot as usize).and_then(Option::take);
        if old.is_some() {
            t.serial = t.serial.wrapping_add(1);
        }
        old
    };
    if old.is_some() {
        CHANGED.wake_all();
    }
    // (Freed here, outside the lock.)
    drop(old);
}

// ------------------------------------------------ the programs' side ----

/// An open handle to `\Device\Pads`.
pub struct Handle {
    /// Its own number, never 0.
    id: u64,
    /// CANCEL: its waits are over, now and later.
    cancelled: AtomicBool,
    /// The instances this handle injected, one for each slot (0: none).
    injected: [AtomicU32; SLOTS],
}

impl Drop for Handle {
    fn drop(&mut self) {
        for (i, turning) in MOTORS.iter().enumerate() {
            // Most handles never set a motor and wait for none here.
            if !TABLE.lock().slots[i].as_ref().is_some_and(|s| s.rumbler == self.id) {
                continue;
            }
            let _turning = turning.lock();
            let motors = TABLE.lock().slots[i].as_mut().filter(|s| s.rumbler == self.id).and_then(|s| {
                s.rumbler = 0;
                s.motors.clone()
            });
            if let Some(m) = motors {
                m.rumble(0, 0);
            }
        }
        for (i, instance) in self.injected.iter().enumerate() {
            let instance = instance.load(Ordering::Acquire);
            if instance != 0 && TABLE.lock().slots[i].as_ref().is_some_and(|s| s.pad.instance == instance) {
                detach(i as u32);
            }
        }
    }
}

pub fn open() -> Arc<Handle> {
    static LAST: AtomicU64 = AtomicU64::new(0);
    Arc::new(Handle { id: LAST.fetch_add(1, Ordering::Relaxed) + 1, cancelled: AtomicBool::new(false), injected: [const { AtomicU32::new(0) }; SLOTS] })
}

fn input<T: Plain>(bytes: &[u8]) -> Result<T, NtStatus> {
    T::from_bytes(bytes).ok_or(INFO_LENGTH_MISMATCH)
}

fn output<T: Plain>(out: &mut [u8], value: &T) -> Result<usize, NtStatus> {
    let b = value.as_bytes();
    if out.len() != b.len() {
        return Err(INFO_LENGTH_MISMATCH);
    }
    out.copy_from_slice(b);
    Ok(b.len())
}

fn nothing(bytes: &[u8]) -> Result<(), NtStatus> {
    if bytes.is_empty() { Ok(()) } else { Err(INFO_LENGTH_MISMATCH) }
}

/// `f` on the controller in `slot`, with the table locked.
fn with_slot<R>(slot: u32, f: impl FnOnce(&mut Slot) -> Result<R, NtStatus>) -> Result<R, NtStatus> {
    let mut t = TABLE.lock();
    f(t.slots.get_mut(slot as usize).ok_or(INVALID_PARAMETER)?.as_mut().ok_or(DEVICE_NOT_CONNECTED)?)
}

/// NtDeviceIoControlFile on a handle: bytes in, bytes out, how many.
pub fn ioctl(h: &Handle, code: u32, inp: &[u8], out: &mut [u8]) -> Result<usize, NtStatus> {
    match code {
        abi::LIST => {
            nothing(inp)?;
            let mut v = abi::Pads::zeroed();
            {
                let t = TABLE.lock();
                v.serial = t.serial;
                for (i, s) in t.slots.iter().enumerate() {
                    if let Some(s) = s {
                        v.present |= 1 << i;
                        v.pads[i] = s.pad;
                    }
                }
            }
            output(out, &v)
        }
        abi::STATE => {
            let state = with_slot(input(inp)?, |s| Ok(s.state))?;
            output(out, &state)
        }
        abi::REPORT => {
            let r: abi::ReportRequest = input(inp)?;
            // As many bytes as there are (none before the first report),
            // which the buffer must hold.
            with_slot(r.slot, |s| {
                let last = &s.reports[s.last];
                let b = match r.what {
                    0 => &last.bytes[..last.len],
                    1 => &s.descriptor[..],
                    what => {
                        let id = what.checked_sub(abi::WITH_ID).filter(|id| (1..=255).contains(id)).ok_or(INVALID_PARAMETER)?;
                        let r = s.reports.iter().find(|r| u32::from(r.id) == id).ok_or(INVALID_PARAMETER)?;
                        &r.bytes[..r.len]
                    }
                };
                out.get_mut(..b.len()).ok_or(BUFFER_TOO_SMALL)?.copy_from_slice(b);
                Ok(b.len())
            })
        }
        abi::RUMBLE => {
            let r: abi::Rumble = input(inp)?;
            nothing(out)?;
            let _turning = MOTORS.get(r.slot as usize).ok_or(INVALID_PARAMETER)?.lock();
            let motors = with_slot(r.slot, |s| {
                if s.pad.flags & abi::CAN_RUMBLE == 0 {
                    return Err(NOT_SUPPORTED);
                }
                s.rumbler = h.id;
                Ok(s.motors.clone())
            })?;
            if let Some(m) = motors {
                m.rumble(r.low, r.high);
            }
            Ok(0)
        }
        abi::WAIT => {
            let w: abi::WaitPads = input(inp)?;
            if out.len() != size_of::<abi::PadsNow>() {
                return Err(INFO_LENGTH_MISMATCH);
            }
            if w.slot != ANY && w.slot as usize >= SLOTS {
                return Err(INVALID_PARAMETER);
            }
            output(out, &wait(h, &w)?)
        }
        abi::INJECT => {
            let i: abi::Inject = input(inp)?;
            nothing(out)?;
            inject(h, &i)?;
            Ok(0)
        }
        abi::CANCEL => {
            nothing(inp)?;
            nothing(out)?;
            h.cancelled.store(true, Ordering::Release);
            CHANGED.wake_all();
            Ok(0)
        }
        _ => Err(INVALID_DEVICE_REQUEST),
    }
}

/// Blocks until the table's serial or the slot's count of reports is not
/// the caller's, or its time is up: what they are then. (An empty slot has
/// no reports; the serial says when that changes.) CANCEL on the handle
/// ends it.
fn wait(h: &Handle, w: &abi::WaitPads) -> Result<abi::PadsNow, NtStatus> {
    let now = || {
        let t = TABLE.lock();
        let reports = t.slots.get(w.slot as usize).and_then(|s| s.as_ref()).map_or(w.reports, |s| s.state.reports);
        abi::PadsNow { serial: t.serial, reports }
    };
    let deadline = (w.timeout != u32::MAX).then(|| cpu::rdtsc().saturating_add(time::us_to_ticks(u64::from(w.timeout) * 1000)));
    let cancelled = || h.cancelled.load(Ordering::Acquire);
    let changed = || {
        let n = now();
        cancelled() || n.serial != w.serial || n.reports != w.reports
    };
    match CHANGED.wait_timeout(changed, deadline, proc::current_killed) {
        WaitResult::Interrupted => Err(THREAD_IS_TERMINATING),
        _ if cancelled() => Err(CANCELLED),
        _ => Ok(now()),
    }
}

// --------------------------------------------- injected controllers ----

/// An injected controller: a gamepad whose reports are XINPUT_GAMEPAD's 12
/// bytes and whose motors turn unheard.
fn injected() -> abi::Pad {
    let mut p = abi::Pad::zeroed();
    (p.kind, p.subtype, p.flags, p.report) = (abi::INJECTED, 1, abi::CAN_RUMBLE, 12);
    for (to, from) in p.name.iter_mut().zip("Injected controller".encode_utf16()) {
        *to = from;
    }
    p
}

fn inject(h: &Handle, i: &abi::Inject) -> Result<(), NtStatus> {
    if !fwcfg::fakes() {
        return Err(ACCESS_DENIED);
    }
    if i.what > 2 || (i.slot as usize >= SLOTS && (i.slot != ANY || i.what != 1)) {
        return Err(INVALID_PARAMETER);
    }
    let slot = if i.what == 1 {
        let slot = match i.slot {
            ANY => attach(&injected(), &[], None).ok_or(INSUFFICIENT_RESOURCES)?,
            slot => attach_at(slot, &injected(), &[], None).ok_or(INVALID_DEVICE_STATE)?,
        };
        let instance = with_slot(slot, |s| Ok(s.pad.instance))?;
        h.injected[slot as usize].store(instance, Ordering::Release);
        slot
    } else {
        // Only injected controllers, never one that is really there.
        with_slot(i.slot, |s| if s.pad.kind == abi::INJECTED { Ok(()) } else { Err(ACCESS_DENIED) })?;
        i.slot
    };
    if i.what == 2 {
        detach(slot);
    } else {
        report(slot, i.state, controls(&i.state));
    }
    Ok(())
}
