//! USB gamepads and joysticks that describe themselves (HID), mapped to
//! XInput's layout.
//!
//! `opos-hid` reads the report descriptor and says which value is which
//! control (`opos_hid::pad`, with a table of pads whose order differs);
//! here are the device's side and the place in the controllers' table
//! ([`crate::pads`]). Reports are handled in the controller's interrupt
//! handler. Motors, where the pad's output report is known, are set on
//! its interrupt OUT pipe without waiting: while a pad is slow to take a
//! report, only the newest one waits.
//!
//! An interface may have a mouse or media keys in other reports beside the
//! pad's; `hid.rs` decodes those, as it does without a pad.

use super::{Device, Driver, Info, Interface, Role, Setup, UsbError, hid};
use crate::pads;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_hid::pad::{MAX_OUTPUT, Pad};
use opos_winabi::pads as abi;
use opos_winabi::plain::Plain;

/// A controller's reports, as its interrupt pipe's driver.
pub struct Gamepad {
    pad: Arc<Pad>,
    /// The controls as the last report that has them said.
    state: abi::PadState,
    /// Its place in the table; None while it has none.
    slot: Option<u32>,
    /// What it needs for one, while all are taken.
    entry: Option<Box<Entry>>,
    /// Its last report while it has no place, for the table when it gets one.
    last: Vec<u8>,
    /// The mouse or the media keys in the same interface.
    pointer: Option<hid::Pointer>,
}

/// A controller as the table wants it.
struct Entry {
    pad: abi::Pad,
    descriptor: Vec<u8>,
    motors: Option<Arc<dyn pads::Motors>>,
}

impl Entry {
    fn attach(&self) -> Option<u32> {
        pads::attach(&self.pad, &self.descriptor, self.motors.clone())
    }
}

impl Gamepad {
    /// A report arrived (interrupt context). The table gets every one: with
    /// those that lack the controls (of another ID, or cut short) they stay
    /// as they were.
    pub fn report(&mut self, data: &[u8]) {
        if let Some(s) = self.pad.read(data) {
            self.state = abi::PadState {
                buttons: s.buttons,
                left_trigger: s.left_trigger,
                right_trigger: s.right_trigger,
                left_x: s.left_x,
                left_y: s.left_y,
                right_x: s.right_x,
                right_y: s.right_y,
                ..abi::PadState::zeroed()
            };
        }
        match self.slot {
            Some(slot) => pads::report(slot, self.state, data),
            // (Within the room made for it: nothing is allocated here.)
            None => {
                self.last.clear();
                self.last.extend_from_slice(&data[..data.len().min(self.last.capacity())]);
            }
        }
        // (It looks at the report's ID itself.)
        if let Some(p) = &mut self.pointer {
            p.report(data);
        }
    }
}

struct Motors {
    dev: Arc<Device>,
    pad: Arc<Pad>,
    /// The OUT pipe.
    dci: u8,
}

impl pads::Motors for Motors {
    fn rumble(&self, low: u16, high: u16) {
        let mut out = [0u8; MAX_OUTPUT];
        if let Some(n) = self.pad.rumble(low, high, &mut out) {
            // A pad that is gone, or refuses its reports, does not turn.
            let _ = self.dev.send_latest(self.dci, &out[..n]);
        }
    }
}

/// Starts the HID interface `iface` if it is one of these controllers;
/// false if it is not.
pub fn attach(dev: &Arc<Device>, iface: &Interface, info: &mut Info) -> Result<bool, UsbError> {
    // Keyboards and mice of the boot protocol are never controllers.
    if iface.subclass == 1 {
        return Ok(false);
    }
    // (A descriptor cut short might still parse, as another device's.)
    let Some(descriptor) = hid::report_descriptor(dev, iface).filter(|d| d.len() == usize::from(iface.report_length)) else { return Ok(false) };
    let Some(pad) = opos_hid::parse(&descriptor).ok().and_then(|d| Pad::new(info.vendor, info.product, &d)) else { return Ok(false) };
    let pipe = |input| iface.endpoints.iter().find(|e| e.is_interrupt() && e.is_in() == input).copied();
    let ep = pipe(true).ok_or(UsbError::NoEndpoint)?;
    let out = pipe(false).filter(|_| pad.can_rumble());
    let pad = Arc::new(pad);
    let mut pointer = hid::parse(&descriptor).map(|reports| hid::Pointer::new(reports, iface.number));

    let mut configs = alloc::vec![ep.config(dev.speed)];
    configs.extend(out.map(|o| o.config(dev.speed)));
    dev.configure(&configs, None)?;
    let mut motors: Option<Arc<dyn pads::Motors>> = None;
    if let Some(o) = out {
        dev.start_out(o.dci(), MAX_OUTPUT as u16)?;
        motors = Some(Arc::new(Motors { dev: dev.clone(), pad: pad.clone(), dci: o.dci() }));
    }
    // Reports when something changes only (a stall is allowed).
    let _ = dev.control(Setup { request_type: 0x21, request: hid::SET_IDLE, value: 0, index: u16::from(iface.number), length: 0 }, &mut []);

    let mut entry = abi::Pad::zeroed();
    entry.kind = abi::HID;
    (entry.vendor, entry.product, entry.version) = (info.vendor, info.product, info.version);
    // XINPUT_DEVSUBTYPE_GAMEPAD or _FLIGHT_STICK.
    entry.subtype = if pad.is_joystick() { 4 } else { 1 };
    entry.flags = if motors.is_some() { abi::CAN_RUMBLE } else { 0 };
    entry.report = pad.report_bytes() as u32;
    let last = entry.name.len() - 1;
    for (to, from) in entry.name[..last].iter_mut().zip(info.product_name.encode_utf16()) {
        *to = from;
    }
    let entry = Entry { pad: entry, descriptor, motors };
    let slot = entry.attach();
    if slot.is_none() {
        kwarn!("USB slot {}: no place for another game controller until one is unplugged", dev.slot);
    }
    // Whole packets, so that a report longer than it should be is no error.
    let mps = usize::from(ep.max_packet & 0x7FF).max(1);
    let len = pad.report_bytes().next_multiple_of(mps).min(4096) as u16;
    let entry = slot.is_none().then(|| Box::new(entry));
    let last = Vec::with_capacity(if slot.is_none() { usize::from(len) } else { 0 });
    // Listed before the first report can come, as in `hid.rs`.
    if let Some(p) = &mut pointer {
        p.list(info);
    }
    let driver = Driver::Gamepad(Gamepad { pad, state: abi::PadState::zeroed(), slot, entry, last, pointer });
    if let Err(e) = dev.start_pipe(ep.dci(), len, driver) {
        slot.into_iter().for_each(pads::detach);
        return Err(e);
    }
    info.role = Role::Gamepad;
    info.pipe = ep.dci();
    Ok(true)
}

/// Runs `f` on each gamepad of `dev`, one for each of its interfaces.
fn each<R>(dev: &Device, mut f: impl FnMut(&mut Gamepad) -> Option<R>) -> impl Iterator<Item = (u8, R)> {
    (2..32u8).filter_map(move |dci| {
        let r = dev.with_driver(dci, |d| if let Driver::Gamepad(g) = d { f(g) } else { None });
        Some((dci, r.flatten()?))
    })
}

/// Gives the gamepads of `dev` that wait for a place in the table one, if
/// there is one now (from the USB thread).
pub fn check(dev: &Arc<Device>) {
    // (The table changes outside the pipe's lock: a report takes the
    // table's lock inside it.)
    for (dci, entry) in each(dev, |g| g.entry.take()) {
        let slot = entry.attach();
        let entry = slot.is_none().then_some(entry);
        dev.with_driver(dci, |d| {
            if let Driver::Gamepad(g) = d {
                (g.slot, g.entry) = (slot, entry);
                // What it said before it had a slot.
                if let Some(slot) = slot.filter(|_| !g.last.is_empty()) {
                    pads::report(slot, g.state, &g.last);
                }
            }
        });
    }
}

/// The device is gone (from the USB thread; no report of it is handled any
/// more): its controllers go too. (Their motors hold the device: one that
/// waits for a place lets go of them here.)
pub fn detach(dev: &Arc<Device>) {
    for (_, (slot, entry)) in each(dev, |g| Some((g.slot.take(), g.entry.take()))) {
        slot.into_iter().for_each(pads::detach);
        drop(entry);
    }
}
