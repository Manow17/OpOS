//! The controllers' table (Phase 7, interface C): what the USB drivers put
//! in (`usb/gamepad.rs`, `xusb.rs` and `gip.rs`) and XInput, DirectInput,
//! raw input and the joystick functions read through `\Device\Pads`
//! (`opos_winabi::pads`).
//!
//! A controller has one of eight slots from when it is plugged in until it
//! is unplugged. Drivers tell the table about reports from interrupt
//! context; the table keeps the last state and the last report's bytes and
//! wakes who waits. With the harness's `opos.test` or `opos.testing` on the
//! kernel's command line, INJECT makes a program a controller; it is
//! unplugged when the handle that attached it closes.

use crate::arch::cpu;
use crate::ntstatus::*;
use crate::sched::{WaitQueue, WaitResult};
use crate::sync::SpinLock;
use crate::{fwcfg, proc, time};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};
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

struct Slot {
    pad: abi::Pad,
    state: abi::PadState,
    /// The last report's bytes: `raw[..raw_len]`. As long as the longest
    /// report from the start, since reports come in interrupts.
    raw: Vec<u8>,
    raw_len: usize,
    descriptor: Vec<u8>,
    motors: Option<Arc<dyn Motors>>,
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

// ------------------------------------------------- the drivers' side ----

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
    let new = Slot {
        pad: abi::Pad { report: report as u32, descriptor: descriptor.len() as u32, reserved: 0, ..*pad },
        state: abi::PadState::zeroed(),
        raw: alloc::vec![0; report],
        raw_len: 0,
        descriptor: descriptor.to_vec(),
        motors,
    };
    let i = {
        let mut t = TABLE.lock();
        let i = if slot == ANY { t.slots.iter().position(Option::is_none) } else { Some(slot as usize).filter(|&i| i < SLOTS && t.slots[i].is_none()) };
        // (Without a free slot `new` is dropped after the lock.)
        let i = i?;
        t.instance += 1;
        t.serial = t.serial.wrapping_add(1);
        let instance = t.instance;
        t.slots[i].insert(new).pad.instance = instance;
        i
    };
    CHANGED.wake_all();
    Some(i as u32)
}

/// A report came, as a state and as its bytes. From interrupt context;
/// `packet` and `time` are filled in here.
pub fn report(slot: u32, state: abi::PadState, raw: &[u8]) {
    let now = time::now_100ns();
    {
        let mut t = TABLE.lock();
        let Some(s) = t.slots.get_mut(slot as usize).and_then(Option::as_mut) else { return };
        let packet = s.state.packet;
        let new = abi::PadState { time: s.state.time, packet, ..state };
        let moved = new.as_bytes() != s.state.as_bytes();
        s.state = abi::PadState { time: now, packet: packet.wrapping_add(u32::from(moved)), ..new };
        s.raw_len = raw.len().min(s.raw.len());
        s.raw[..s.raw_len].copy_from_slice(&raw[..s.raw_len]);
    }
    CHANGED.wake_all();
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
    /// The instances this handle injected, one for each slot (0: none).
    injected: [AtomicU32; SLOTS],
}

impl Drop for Handle {
    fn drop(&mut self) {
        for (i, instance) in self.injected.iter().enumerate() {
            let instance = instance.load(Ordering::Acquire);
            if instance != 0 && TABLE.lock().slots[i].as_ref().is_some_and(|s| s.pad.instance == instance) {
                detach(i as u32);
            }
        }
    }
}

pub fn open() -> Arc<Handle> {
    Arc::new(Handle { injected: [const { AtomicU32::new(0) }; SLOTS] })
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
            if r.what > 1 {
                return Err(INVALID_PARAMETER);
            }
            // As many bytes as there are, which the buffer must hold.
            with_slot(r.slot, |s| {
                let b = if r.what == 0 { &s.raw[..s.raw_len] } else { &s.descriptor[..] };
                out.get_mut(..b.len()).ok_or(BUFFER_TOO_SMALL)?.copy_from_slice(b);
                Ok(b.len())
            })
        }
        abi::RUMBLE => {
            let r: abi::Rumble = input(inp)?;
            nothing(out)?;
            let motors = with_slot(r.slot, |s| if s.pad.flags & abi::CAN_RUMBLE == 0 { Err(NOT_SUPPORTED) } else { Ok(s.motors.clone()) })?;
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
            output(out, &wait(&w)?)
        }
        abi::INJECT => {
            let i: abi::Inject = input(inp)?;
            nothing(out)?;
            inject(h, &i)?;
            Ok(0)
        }
        _ => Err(INVALID_DEVICE_REQUEST),
    }
}

/// Blocks until the table's serial or the slot's packet is not the
/// caller's, or its time is up: what they are then. (An empty slot has
/// no packet; the serial says when that changes.)
fn wait(w: &abi::WaitPads) -> Result<abi::PadsNow, NtStatus> {
    let now = || {
        let t = TABLE.lock();
        let packet = t.slots.get(w.slot as usize).and_then(|s| s.as_ref()).map_or(w.packet, |s| s.state.packet);
        abi::PadsNow { serial: t.serial, packet }
    };
    let deadline = (w.timeout != u32::MAX).then(|| cpu::rdtsc().saturating_add(time::us_to_ticks(u64::from(w.timeout) * 1000)));
    let changed = || {
        let n = now();
        n.serial != w.serial || n.packet != w.packet
    };
    match CHANGED.wait_timeout(changed, deadline, proc::current_killed) {
        WaitResult::Interrupted => Err(THREAD_IS_TERMINATING),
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
    if !fwcfg::testing() {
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
        // The state's bytes from the buttons on.
        let raw = &i.state.as_bytes()[core::mem::offset_of!(abi::PadState, buttons)..];
        report(slot, i.state, raw);
    }
    Ok(())
}
