//! Xbox One and Series pads (MS-GIPUSB; the bytes and the conversation are
//! `opos-xbox`'s, this file only moves them).
//!
//! A pad says Hello twice a second until the host starts it, and the answer
//! goes out from the controller's interrupt handler. Nothing before its
//! first input report says that it is a gamepad (a headset speaks the same
//! protocol), so that report is what brings it into the table of
//! controllers, on the USB thread as `xusb.rs`'s pads.

use super::xusb::{self, Seat};
use super::{Device, Driver, Info, Interface, UsbError};
use crate::pads::Motors;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicU8, Ordering};
use opos_winabi::pads as abi;
use opos_xbox::gip::{self, Host};

/// The class, subclass and protocol of a GIP interface (2.2.9.1).
const INTERFACE: (u8, u8, u8) = (0xFF, 0x47, 0xD0);

/// The longest packet, which may hold several messages (2.2.10.4).
const PACKET: usize = 64;

pub struct Pad {
    pub seat: Seat,
    host: Host,
}

/// Starts the pad on `iface`; false: it is none. (The protocol's other
/// interfaces, which carry a headset's sound, have no interrupt endpoints.)
pub fn attach(dev: &Arc<Device>, iface: &Interface, info: &mut Info) -> Result<bool, UsbError> {
    if (iface.class, iface.subclass, iface.protocol) != INTERFACE || !iface.endpoints.iter().any(|e| e.is_interrupt()) {
        return Ok(false);
    }
    xusb::start(dev, iface, info, |out, info| {
        let seat = Seat::new(abi::GIP, 1, PACKET, out, |dev, out| Arc::new(Vibration { dev, out, sequence: AtomicU8::new(0) }), info);
        Driver::Gip(Pad { seat, host: Host::new() })
    })?;
    Ok(true)
}

impl Pad {
    /// A packet (interrupt context). One that is not as the document has it
    /// changes nothing.
    pub fn report(&mut self, dev: &Device, data: &[u8]) {
        let out = self.seat.out;
        // An answer that cannot go out now is asked for again: the pad
        // repeats its Hello.
        let mut send = |packet: &[u8]| {
            if let Some(out) = out {
                let _ = dev.send(out, packet);
            }
        };
        let news = self.host.packet(data, &mut send);
        match self.host.state() {
            Some(state) if news == Ok(true) => {
                self.seat.set_here(true);
                self.seat.report(state, data);
            }
            Some(_) if news.is_ok() => self.seat.repeat(data),
            _ => {}
        }
    }
}

struct Vibration {
    dev: Arc<Device>,
    out: u8,
    /// Vendor messages count apart from the system's (2.2.10.3).
    sequence: AtomicU8,
}

impl Motors for Vibration {
    fn rumble(&self, low: u16, high: u16) {
        let last = self.sequence.update(Ordering::Relaxed, Ordering::Relaxed, gip::next);
        // A pad that has just gone does not shake.
        let _ = self.dev.send_latest(self.out, &gip::rumble(gip::next(last), low, high));
    }
}
