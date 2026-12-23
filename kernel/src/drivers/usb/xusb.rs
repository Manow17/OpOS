//! Xbox 360 pads and their wireless receiver (MS-XUSBI; the bytes are
//! `opos-xbox`'s, this file only moves them): reports go to the table of
//! controllers ([`crate::pads`]) from the controller's interrupt handler,
//! rumble comes back from it.
//!
//! A pad gets its place in the table on the USB thread. A wired one is
//! there as soon as it is enumerated; a receiver says in reports when a pad
//! comes and goes, so the interrupt handler notes it and wakes the thread
//! ([`check`]). [`Seat`] is that place, and `gip.rs`'s pads have one too.

use super::{Device, Driver, Endpoint, Info, Interface, Role, Setup, UsbError};
use crate::pads::{self, Motors};
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::pads as abi;
use opos_winabi::plain::Plain;
use opos_xbox::State;
use opos_xbox::xusb::{self, wireless};

/// Makes the motors behind an OUT endpoint. (Not made before the pad has a
/// slot: they hold the device, which holds the seat.)
pub type Make = fn(Arc<Device>, u8) -> Arc<dyn Motors>;

/// A pad's place in the table of controllers.
pub struct Seat {
    pad: abi::Pad,
    /// Its interrupt OUT endpoint (DCI), if it has one, and what makes its
    /// motors of it.
    pub out: Option<u8>,
    motors: Make,
    /// There is a pad, and enough is known about it.
    here: bool,
    slot: Option<u32>,
    state: State,
    /// Its last report, for the table when it gets its slot.
    last: [u8; 64],
    len: usize,
}

impl Seat {
    /// A place for the pad on `iface`, nobody in it yet.
    pub fn new(kind: u32, subtype: u16, report: usize, out: Option<u8>, motors: Make, info: &Info) -> Seat {
        let mut name = [0; 64];
        let named = if info.product_name.is_empty() { "Xbox controller" } else { &info.product_name };
        // The last one stays 0.
        for (n, c) in name[..63].iter_mut().zip(named.encode_utf16()) {
            *n = c;
        }
        let flags = if out.is_some() { abi::CAN_RUMBLE } else { 0 };
        let pad = abi::Pad {
            kind,
            instance: 0,
            vendor: info.vendor,
            product: info.product,
            version: info.version,
            subtype,
            flags,
            report: report as u32,
            descriptor: 0,
            reserved: 0,
            name,
        };
        Seat { pad, out, motors, here: false, slot: None, state: State::default(), last: [0; 64], len: 0 }
    }

    /// The pad came or went (any context): the USB thread sees to the rest.
    pub fn set_here(&mut self, here: bool) {
        if self.here != here {
            self.here = here;
            if !here {
                (self.state, self.len) = (State::default(), 0);
            }
            super::kick();
        }
    }

    /// Its controls are at `state`, as `raw` says (interrupt context).
    pub fn report(&mut self, state: State, raw: &[u8]) {
        self.state = state;
        self.len = raw.len().min(self.last.len());
        self.last[..self.len].copy_from_slice(&raw[..self.len]);
        self.tell();
    }

    /// A report that is not about the controls.
    pub fn repeat(&mut self, raw: &[u8]) {
        self.report(self.state, raw);
    }

    fn tell(&self) {
        let (Some(slot), s) = (self.slot, &self.state) else { return };
        let state = abi::PadState {
            buttons: s.buttons,
            left_trigger: s.left_trigger,
            right_trigger: s.right_trigger,
            left_x: s.left_x,
            left_y: s.left_y,
            right_x: s.right_x,
            right_y: s.right_y,
            ..Plain::zeroed()
        };
        pads::report(slot, state, &self.last[..self.len]);
    }
}

/// The seat of a pipe's driver, if it is a pad of `xusb.rs` or `gip.rs`.
fn seat(d: &mut Driver) -> Option<&mut Seat> {
    match d {
        Driver::Xusb(p) => Some(&mut p.seat),
        Driver::Gip(p) => Some(&mut p.seat),
        _ => None,
    }
}

/// Gives the pads of `dev` that came a slot and takes it from those that
/// went (the USB thread). The table is only called without the pipe's lock,
/// except to report: that is the handler's order of locks.
pub fn check(dev: &Arc<Device>) {
    for dci in 2..32u8 {
        let with = |f: &mut dyn FnMut(&mut Seat)| {
            dev.with_driver(dci, |d| seat(d).map(f));
        };
        let (mut free, mut come) = (None, None);
        with(&mut |s| match (s.here, s.slot) {
            (false, Some(_)) => free = s.slot.take(),
            (true, None) => come = Some((s.pad, s.out, s.motors)),
            _ => {}
        });
        if let Some(slot) = free {
            pads::detach(slot);
            // Pads this pass has looked at already may wait for one.
            super::kick();
        }
        let Some((pad, out, make)) = come else { continue };
        let motors = out.map(|out| make(dev.clone(), out));
        // None: all are taken. It is tried again when a pad has gone.
        let Some(slot) = pads::attach(&pad, &[], motors) else { continue };
        with(&mut |s| {
            s.slot = Some(slot);
            // What it said before it had a slot.
            if s.len != 0 {
                s.tell();
            }
        });
    }
}

/// The device has gone: so have its pads.
pub fn detach(dev: &Arc<Device>) {
    for dci in 2..32u8 {
        if let Some(slot) = dev.with_driver(dci, |d| seat(d).and_then(|s| s.slot.take())).flatten() {
            pads::detach(slot);
        }
    }
}

/// Starts the pipes of a pad's interface: the OUT endpoint (None if it has
/// none) is ready when the driver `make` gives starts to hear reports.
pub fn start(dev: &Arc<Device>, iface: &Interface, info: &mut Info, make: impl FnOnce(Option<u8>, &Info) -> Driver) -> Result<Option<u8>, UsbError> {
    let end = |inward| iface.endpoints.iter().find(|e| e.is_in() == inward && e.is_interrupt());
    let input = end(true).ok_or(UsbError::NoEndpoint)?;
    let output = end(false);
    let ends: Vec<_> = [Some(input), output].into_iter().flatten().map(|e| e.config(dev.speed)).collect();
    dev.configure(&ends, None)?;
    let out = output.map(|e| e.dci());
    if let (Some(dci), Some(e)) = (out, output) {
        dev.start_out(dci, packet(e))?;
    }
    let driver = make(out, info);
    info.role = Role::Gamepad;
    info.pipe = input.dci();
    dev.start_pipe(input.dci(), packet(input), driver)?;
    Ok(out)
}

/// The longest packet of an endpoint.
fn packet(e: &Endpoint) -> u16 {
    (e.max_packet & 0x7FF).clamp(1, 1024)
}

/// A pad on a pipe of its own: a wired one, or a receiver's.
pub struct Pad {
    pub seat: Seat,
    wireless: bool,
}

/// Starts the pad, or one of the receiver's places for a pad, on `iface`;
/// false: it is neither.
pub fn attach(dev: &Arc<Device>, iface: &Interface, info: &mut Info) -> Result<bool, UsbError> {
    let wireless = match (iface.class, iface.subclass, iface.protocol) {
        (xusb::CLASS, xusb::SUBCLASS, xusb::PROTOCOL_WIRED) => false,
        (xusb::CLASS, xusb::SUBCLASS, xusb::PROTOCOL_WIRELESS) => true,
        _ => return Ok(false),
    };
    // A receiver's pads say themselves what they are.
    let subtype = if wireless { None } else { subtype(dev, iface.number) };
    let out = start(dev, iface, info, |out, info| {
        let (report, motors): (_, Make) = if wireless {
            (wireless::REPORT, |dev, out| Arc::new(Wireless { dev, out }))
        } else {
            (xusb::REPORT, |dev, out| Arc::new(Wired { dev, out }))
        };
        let mut seat = Seat::new(abi::XUSB, u16::from(subtype.unwrap_or(1)), report, out, motors, info);
        seat.set_here(!wireless);
        Driver::Xusb(Pad { seat, wireless })
    })?;
    if let (true, Some(out)) = (wireless, out) {
        // A pad that was on before the receiver was plugged in.
        dev.send(out, &wireless::QUERY)?;
    }
    Ok(true)
}

/// The kind of controller, from the configuration descriptor.
fn subtype(dev: &Device, interface: u8) -> Option<u8> {
    let mut d = [0; 512];
    let n = dev.control(Setup::get_descriptor(0, super::DESC_CONFIGURATION, 0, 0, d.len() as u16), &mut d).ok()?;
    xusb::subtype(&d[..n], interface).filter(|&s| s != 0)
}

impl Pad {
    /// A report (interrupt context). One that is not as the document has
    /// it changes nothing.
    pub fn report(&mut self, _dev: &Device, data: &[u8]) {
        if self.wireless {
            return self.wireless(data);
        }
        match xusb::input(data) {
            Ok(xusb::Input::Controls(s)) => self.seat.report(s, data),
            Ok(_) => self.seat.repeat(data),
            Err(_) => {}
        }
    }

    /// A receiver's report. A pad is there when it has said more than the
    /// receiver does: its link's packet, which has its subtype, or its
    /// controls. (The receiver's own word may be lost: it is said before
    /// the pipe is listened to, if a pad is on already.)
    fn wireless(&mut self, data: &[u8]) {
        match wireless::input(data) {
            Ok(wireless::Input::Connection { pad: false, .. }) => self.seat.set_here(false),
            Ok(wireless::Input::Link { subtype, .. }) => {
                if subtype != 0 {
                    self.seat.pad.subtype = subtype;
                }
                self.seat.set_here(true);
                self.seat.repeat(data);
            }
            Ok(wireless::Input::Controls(s)) => {
                self.seat.set_here(true);
                self.seat.report(s, data);
            }
            Ok(_) => self.seat.repeat(data),
            Err(_) => {}
        }
    }
}

struct Wired {
    dev: Arc<Device>,
    out: u8,
}

impl Motors for Wired {
    fn rumble(&self, low: u16, high: u16) {
        // A pad that has just gone does not shake.
        let _ = self.dev.send_latest(self.out, &xusb::rumble(low, high));
    }
}

struct Wireless {
    dev: Arc<Device>,
    out: u8,
}

impl Motors for Wireless {
    fn rumble(&self, low: u16, high: u16) {
        let _ = self.dev.send_latest(self.out, &wireless::rumble(low, high));
    }
}
