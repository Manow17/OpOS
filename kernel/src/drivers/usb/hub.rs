//! USB 2.0 hubs (USB 2.0 chapter 11): the hub descriptor, port power,
//! the status change pipe, and port reset before a device behind the hub
//! is enumerated.
//!
//! The status change endpoint's bitmap (bit n: port n changed) is taken in
//! the controller's interrupt handler, which marks the ports for the USB
//! thread; the thread reads each port's status, clears its change bits,
//! debounces a new connection (100 ms), resets the port and enumerates
//! the device with a route string one tier longer. A low- or full-speed
//! device behind a high-speed hub is served by the hub's transaction
//! translator (its slot and port go into the device's slot context).
//! SuperSpeed hubs (USB 3) are not handled yet.

use super::xhci::HubConfig;
use super::{Attach, Device, Driver, Info, Interface, Role, Setup, Speed, UsbError};
use crate::sched;
use alloc::sync::Arc;
use core::sync::atomic::Ordering;

pub const DESC_HUB: u8 = 0x29;

// Port feature selectors.
const PORT_RESET: u16 = 4;
const PORT_POWER: u16 = 8;
const C_PORT_CONNECTION: u16 = 16;
const C_PORT_ENABLE: u16 = 17;
const C_PORT_SUSPEND: u16 = 18;
const C_PORT_OVER_CURRENT: u16 = 19;
const C_PORT_RESET: u16 = 20;

// wPortStatus and wPortChange bits.
const STATUS_CONNECTION: u16 = 1 << 0;
const STATUS_ENABLE: u16 = 1 << 1;
const STATUS_RESET: u16 = 1 << 4;
const STATUS_LOW_SPEED: u16 = 1 << 9;
const STATUS_HIGH_SPEED: u16 = 1 << 10;
const CHANGE_CONNECTION: u16 = 1 << 0;
const CHANGE_RESET: u16 = 1 << 4;

/// Route strings have five tiers of four bits.
const MAX_DEPTH: u8 = 5;

fn port_request(hub: &Device, request: u8, feature: u16, port: u8) -> Result<(), UsbError> {
    hub.control(Setup { request_type: 0x23, request, value: feature, index: u16::from(port), length: 0 }, &mut []).map(|_| ())
}

/// GET_STATUS of a port: (wPortStatus, wPortChange).
fn port_status(hub: &Device, port: u8) -> Result<(u16, u16), UsbError> {
    let mut b = [0u8; 4];
    let n = hub.control(Setup { request_type: 0xA3, request: super::GET_STATUS, value: 0, index: u16::from(port), length: 4 }, &mut b)?;
    if n < 4 {
        return Err(UsbError::BadDescriptor);
    }
    Ok((u16::from_le_bytes([b[0], b[1]]), u16::from_le_bytes([b[2], b[3]])))
}

/// Sets up a hub interface: its descriptor, the slot's hub fields, power
/// on every port, and the status change pipe. Every port is then looked
/// at once by the USB thread.
pub fn attach(dev: &Arc<Device>, iface: &Interface, info: &mut Info) -> Result<(), UsbError> {
    if dev.speed >= Speed::Super {
        kwarn!("USB slot {}: SuperSpeed hubs are not supported yet", dev.slot);
        return Ok(());
    }
    if dev.depth >= MAX_DEPTH {
        kwarn!("USB slot {}: a hub too deep in the tree (tier {}) is not used", dev.slot, dev.depth + 1);
        return Ok(());
    }
    let ep = iface.endpoints.iter().find(|e| e.is_in() && e.is_interrupt()).copied().ok_or(UsbError::NoEndpoint)?;
    let mut d = [0u8; 71];
    let n = dev.control(Setup::get_descriptor(0x20, DESC_HUB, 0, 0, 71), &mut d)?;
    if n < 7 || d[1] != DESC_HUB {
        return Err(UsbError::BadDescriptor);
    }
    // Ports past 15 cannot be named in a route string.
    let ports = d[2].min(15);
    let characteristics = u16::from_le_bytes([d[3], d[4]]);
    let power_good_ms = u64::from(d[5]) * 2;
    let think_time = if dev.speed == Speed::High { ((characteristics >> 5) & 3) as u8 } else { 0 };
    dev.configure(&[ep.config(dev.speed)], Some(HubConfig { ports, think_time, multi_tt: false }))?;
    for p in 1..=ports {
        port_request(dev, super::SET_FEATURE, PORT_POWER, p)?;
    }
    sched::sleep_ms(power_good_ms.max(20));
    let bitmap_len = (usize::from(ports) + 8) / 8;
    dev.start_pipe(ep.dci(), (ep.max_packet & 0x7FF).max(bitmap_len as u16), Driver::Hub(ports))?;
    info.role = Role::Hub;
    info.hub_ports = ports;
    info.pipe = ep.dci();
    let all = ((1u64 << ports) - 1) << 1;
    dev.hub_changed.fetch_or(all, Ordering::AcqRel);
    Ok(())
}

/// The status change pipe reported `data` (interrupt context).
pub fn on_status_change(dev: &Device, ports: u8, data: &[u8]) {
    let mut bits = 0u64;
    for (i, b) in data.iter().take(8).enumerate() {
        bits |= u64::from(*b) << (8 * i);
    }
    bits &= ((1u64 << ports) - 1) << 1;
    if bits != 0 {
        dev.hub_changed.fetch_or(bits, Ordering::AcqRel);
        super::kick();
    }
}

/// Handles the ports of `hub` marked as changed (USB thread).
pub fn check(hub: &Arc<Device>) {
    let bits = hub.hub_changed.swap(0, Ordering::AcqRel);
    for port in 1..64u8 {
        if bits & (1 << port) != 0 && !hub.gone.load(Ordering::Acquire) {
            if let Err(e) = port_changed(hub, port) {
                kwarn!("USB: hub in slot {} port {port}: {e:?}", hub.slot);
            }
        }
    }
}

fn port_changed(hub: &Arc<Device>, port: u8) -> Result<(), UsbError> {
    let (status, change) = port_status(hub, port)?;
    for (bit, feature) in [(0, C_PORT_CONNECTION), (1, C_PORT_ENABLE), (2, C_PORT_SUSPEND), (3, C_PORT_OVER_CURRENT), (4, C_PORT_RESET)] {
        if change & (1 << bit) != 0 {
            port_request(hub, super::CLEAR_FEATURE, feature, port)?;
        }
    }
    let connected = status & STATUS_CONNECTION != 0;
    let present = super::devices_where(|i| i.controller == hub.ctrl.index && i.parent == Some((hub.slot, port)));
    if !present.is_empty() {
        if connected && change & CHANGE_CONNECTION == 0 {
            return Ok(());
        }
        for d in &present {
            super::detach(d);
        }
    }
    if !connected {
        return Ok(());
    }
    // Debounce (TATTDB), then reset the port.
    sched::sleep_ms(100);
    if port_status(hub, port)?.0 & STATUS_CONNECTION == 0 {
        return Ok(());
    }
    port_request(hub, super::SET_FEATURE, PORT_RESET, port)?;
    let mut status = 0;
    let mut reset_done = false;
    for _ in 0..50 {
        sched::sleep_ms(10);
        let (s, c) = port_status(hub, port)?;
        status = s;
        if c & CHANGE_RESET != 0 && s & STATUS_RESET == 0 {
            reset_done = true;
            break;
        }
    }
    if !reset_done {
        return Err(UsbError::Timeout);
    }
    port_request(hub, super::CLEAR_FEATURE, C_PORT_RESET, port)?;
    if status & STATUS_ENABLE == 0 {
        return Err(UsbError::PortDisabled);
    }
    // Reset recovery.
    sched::sleep_ms(10);
    let speed = if status & STATUS_LOW_SPEED != 0 {
        Speed::Low
    } else if status & STATUS_HIGH_SPEED != 0 {
        Speed::High
    } else {
        Speed::Full
    };
    // A high-speed hub's TT serves low and full speed devices; below a
    // full-speed hub they share the TT that serves the hub, if any.
    let tt = if hub.speed == Speed::High && speed < Speed::High { Some((hub.slot, port)) } else { hub.tt };
    let at = Attach {
        speed,
        root_port: hub.root_port,
        route: hub.route | (u32::from(port) << (4 * hub.depth)),
        depth: hub.depth + 1,
        parent: Some((hub.slot, port)),
        tt,
    };
    super::enumerate(hub.ctrl, &at).map(|_| ())
}
