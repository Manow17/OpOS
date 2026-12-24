//! USB: xHCI host controllers, device enumeration, hubs, HID keyboards,
//! mice and tablets, and mass storage (written from the xHCI 1.2, USB
//! 2.0, USB 3.2, HID 1.11 and USB Mass Storage Bulk-Only Transport 1.0
//! specifications, and SCSI's SPC and SBC).
//!
//! * **The USB thread** does everything that waits on the bus: it looks at
//!   root hub ports and hub ports whose status changed (the controllers'
//!   port status change events and the hubs' status change pipes mark
//!   them), resets them, enumerates what is attached and detaches what
//!   went away, and resets pipes that failed. Boot does not wait for it.
//! * **Enumeration**: Enable Slot and Address Device, the first 8 bytes of
//!   the device descriptor (EP0's max packet size), the device and
//!   configuration descriptors, the strings, SET_CONFIGURATION 1, then the
//!   class drivers of the interfaces: [`hub`], [`gamepad`], [`hid`],
//!   [`storage`], [`xusb`] and [`gip`].
//! * **Reports** of interrupt pipes are handled in the controller's
//!   interrupt handler ([`pipe_report`]): HID devices put their events in
//!   the raw input queue (`gui::input`) as the PS/2 driver does, and hubs
//!   mark their changed ports for the thread.

pub mod gamepad;
pub mod gip;
pub mod hid;
pub mod hub;
pub mod scsi;
pub mod storage;
pub mod xhci;
pub mod xusb;

use crate::sched::{self, WaitQueue};
use crate::sync::SpinLock;
use crate::{arch::cpu, time};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
pub use xhci::Device;

// ----------------------------------------------------------- basics ----

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Speed {
    Low,
    Full,
    High,
    Super,
    SuperPlus,
}

impl Speed {
    /// The default speed IDs of xHCI's PORTSC and slot context.
    pub fn from_xhci_id(id: u8) -> Option<Speed> {
        match id {
            1 => Some(Speed::Full),
            2 => Some(Speed::Low),
            3 => Some(Speed::High),
            4 => Some(Speed::Super),
            5 => Some(Speed::SuperPlus),
            _ => None,
        }
    }

    pub fn xhci_id(self) -> u8 {
        match self {
            Speed::Full => 1,
            Speed::Low => 2,
            Speed::High => 3,
            Speed::Super => 4,
            Speed::SuperPlus => 5,
        }
    }

    /// The speed of a supported-protocol speed ID with this bit rate.
    pub fn from_bits_per_second(bps: u64) -> Speed {
        match bps {
            0..=2_000_000 => Speed::Low,
            2_000_001..=100_000_000 => Speed::Full,
            100_000_001..=1_000_000_000 => Speed::High,
            1_000_000_001..=5_000_000_000 => Speed::Super,
            _ => Speed::SuperPlus,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Speed::Low => "low speed",
            Speed::Full => "full speed",
            Speed::High => "high speed",
            Speed::Super => "SuperSpeed",
            Speed::SuperPlus => "SuperSpeedPlus",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsbError {
    /// The endpoint stalled (the device refused the request).
    Stall,
    /// A transfer ended with this xHCI completion code.
    Completion(u8),
    /// A command ended with this xHCI completion code.
    Command(u8),
    Timeout,
    NoMemory,
    /// The device was detached.
    Gone,
    PortDisabled,
    BadSpeed,
    BadDescriptor,
    NoEndpoint,
    TooLong,
    /// Every buffer of an interrupt OUT pipe is waiting to be sent.
    Busy,
    /// A class protocol went wrong (mass storage: a phase error, or a
    /// status wrapper that is not valid).
    Protocol,
}

/// A SETUP packet.
#[derive(Clone, Copy, Debug)]
pub struct Setup {
    pub request_type: u8,
    pub request: u8,
    pub value: u16,
    pub index: u16,
    pub length: u16,
}

impl Setup {
    pub fn to_u64(self) -> u64 {
        u64::from(self.request_type)
            | u64::from(self.request) << 8
            | u64::from(self.value) << 16
            | u64::from(self.index) << 32
            | u64::from(self.length) << 48
    }

    /// GET_DESCRIPTOR of the device (`recipient` 0) or of interface
    /// `index` (`recipient` 1).
    pub fn get_descriptor(recipient: u8, kind: u8, number: u8, index: u16, length: u16) -> Setup {
        Setup { request_type: 0x80 | recipient, request: GET_DESCRIPTOR, value: u16::from(kind) << 8 | u16::from(number), index, length }
    }
}

// Standard requests and descriptor types.
pub const GET_STATUS: u8 = 0;
pub const CLEAR_FEATURE: u8 = 1;
pub const SET_FEATURE: u8 = 3;
pub const GET_DESCRIPTOR: u8 = 6;
pub const SET_CONFIGURATION: u8 = 9;
/// The endpoint feature selector of SET_FEATURE and CLEAR_FEATURE.
pub const ENDPOINT_HALT: u16 = 0;
pub const DESC_DEVICE: u8 = 1;
pub const DESC_CONFIGURATION: u8 = 2;
pub const DESC_STRING: u8 = 3;
pub const DESC_INTERFACE: u8 = 4;
pub const DESC_ENDPOINT: u8 = 5;
pub const DESC_SS_COMPANION: u8 = 0x30;
pub const CLASS_HID: u8 = 3;
pub const CLASS_MASS_STORAGE: u8 = 8;
pub const CLASS_HUB: u8 = 9;
pub const CLASS_VENDOR: u8 = 0xFF;

/// Where a device was found: what its slot context needs.
#[derive(Clone, Copy, Debug)]
pub struct Attach {
    pub speed: Speed,
    pub root_port: u8,
    pub route: u32,
    pub depth: u8,
    pub parent: Option<(u8, u8)>,
    pub tt: Option<(u8, u8)>,
}

/// An endpoint descriptor (with its SuperSpeed companion).
#[derive(Clone, Copy, Debug, Default)]
pub struct Endpoint {
    pub address: u8,
    pub attributes: u8,
    pub max_packet: u16,
    pub interval: u8,
    pub max_burst: u8,
}

impl Endpoint {
    pub fn is_in(&self) -> bool {
        self.address & 0x80 != 0
    }

    pub fn is_interrupt(&self) -> bool {
        self.attributes & 3 == 3
    }

    pub fn dci(&self) -> u8 {
        (self.address & 0xF) * 2 + u8::from(self.is_in())
    }

    /// The endpoint's xHCI configuration on a device of `speed`.
    pub fn config(&self, speed: Speed) -> xhci::EndpointConfig {
        let kind = match (self.attributes & 3, self.is_in()) {
            (1, false) => xhci::EP_ISOCH_OUT,
            (1, true) => xhci::EP_ISOCH_IN,
            (2, false) => xhci::EP_BULK_OUT,
            (2, true) => xhci::EP_BULK_IN,
            (3, false) => xhci::EP_INTERRUPT_OUT,
            (3, true) => xhci::EP_INTERRUPT_IN,
            _ => xhci::EP_CONTROL,
        };
        // Periods: full and low speed interrupt endpoints count frames (1
        // ms = 8 * 125 us), the others 2^(bInterval - 1) microframes.
        let interval = match (speed, self.attributes & 3) {
            (_, 2) | (_, 0) => 0,
            (Speed::Low | Speed::Full, 3) => {
                let frames = u32::from(self.interval.max(1)) * 8;
                (31 - frames.leading_zeros()).clamp(3, 10) as u8
            }
            (Speed::Full, 1) => (self.interval.clamp(1, 16) - 1) + 3,
            _ => self.interval.clamp(1, 16) - 1,
        };
        let mps = if speed == Speed::High { self.max_packet & 0x7FF } else { self.max_packet };
        let burst = if speed == Speed::High && self.attributes & 1 == 1 { ((self.max_packet >> 11) & 3) as u8 } else { self.max_burst };
        xhci::EndpointConfig { dci: self.dci(), kind, max_packet: mps, max_burst: burst, interval }
    }
}

/// An interface (alternate setting 0) and what follows it.
#[derive(Clone, Debug, Default)]
pub struct Interface {
    pub number: u8,
    pub class: u8,
    pub subclass: u8,
    pub protocol: u8,
    pub endpoints: Vec<Endpoint>,
    /// HID: the report descriptor's length (from the HID descriptor).
    pub report_length: u16,
}

/// What is known about a device, for the self-tests and the log.
#[derive(Clone, Debug, Default)]
pub struct Info {
    pub controller: usize,
    pub slot: u8,
    pub address: u8,
    pub root_port: u8,
    pub route: u32,
    pub depth: u8,
    pub parent: Option<(u8, u8)>,
    pub speed: Option<Speed>,
    pub usb_version: u16,
    pub vendor: u16,
    pub product: u16,
    /// The device's own version (bcdDevice).
    pub version: u16,
    pub class: u8,
    pub max_packet0: u16,
    pub manufacturer: String,
    pub product_name: String,
    pub serial: String,
    pub interfaces: Vec<Interface>,
    /// Ports of a hub.
    pub hub_ports: u8,
    /// What its class drivers made of it.
    pub role: Role,
    /// Its interrupt pipe (DCI) for HID and hubs.
    pub pipe: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    None,
    Hub,
    Keyboard,
    Mouse,
    Tablet,
    /// A game controller (in the table of `pads`).
    Gamepad,
    /// Mass storage: its logical units are disks.
    Storage,
}

/// What handles an interrupt pipe's reports.
pub enum Driver {
    Hub(u8),
    Keyboard(hid::Keyboard),
    Pointer(hid::Pointer),
    Gamepad(gamepad::Gamepad),
    Xusb(xusb::Pad),
    Gip(gip::Pad),
}

/// A report arrived on an interrupt pipe (interrupt context).
pub fn pipe_report(dev: &Device, driver: &mut Driver, data: &[u8]) {
    match driver {
        Driver::Hub(ports) => hub::on_status_change(dev, *ports, data),
        Driver::Keyboard(k) => k.report(data),
        Driver::Pointer(p) => p.report(data),
        Driver::Gamepad(g) => g.report(data),
        Driver::Xusb(p) => p.report(dev, data),
        Driver::Gip(p) => p.report(dev, data),
    }
}

// ----------------------------------------------------- the registry ----

struct Entry {
    dev: Arc<Device>,
    info: Info,
}

static DEVICES: SpinLock<Vec<Entry>> = SpinLock::new(Vec::new());

/// Every device attached now.
pub fn devices() -> Vec<Info> {
    DEVICES.lock().iter().map(|e| e.info.clone()).collect()
}

/// The device in slot `slot` of controller `controller`.
pub fn device(controller: usize, slot: u8) -> Option<Arc<Device>> {
    DEVICES.lock().iter().find(|e| e.info.controller == controller && e.info.slot == slot).map(|e| e.dev.clone())
}

fn devices_where(f: impl Fn(&Info) -> bool) -> Vec<Arc<Device>> {
    DEVICES.lock().iter().filter(|e| f(&e.info)).map(|e| e.dev.clone()).collect()
}

/// Devices enumerated and detached since boot.
pub static ENUMERATED: AtomicUsize = AtomicUsize::new(0);
pub static DETACHED: AtomicUsize = AtomicUsize::new(0);
/// Interrupt pipes reset after a failed transfer.
pub static PIPE_RESTARTS: AtomicUsize = AtomicUsize::new(0);

// -------------------------------------------------------- the thread ----

static KICKED: AtomicBool = AtomicBool::new(false);
/// When the controllers were started, and when the USB thread first had
/// nothing left to do (TSC).
static STARTED: AtomicU64 = AtomicU64::new(0);
static FIRST_IDLE: AtomicU64 = AtomicU64::new(0);
static IDLE: AtomicBool = AtomicBool::new(false);
static WORK: WaitQueue = WaitQueue::new();
static IDLE_WAITERS: WaitQueue = WaitQueue::new();

/// Tells the USB thread there is work (safe in interrupt context).
pub fn kick() {
    KICKED.store(true, Ordering::Release);
    IDLE.store(false, Ordering::Release);
    WORK.wake_all();
}

/// Waits until the USB thread has nothing left to do (every attached
/// device enumerated), for up to `ms`. False if it is still busy.
pub fn wait_idle(ms: u64) -> bool {
    let deadline = cpu::rdtsc() + time::us_to_ticks(ms * 1000);
    IDLE_WAITERS.wait_timeout(|| IDLE.load(Ordering::Acquire), Some(deadline), || false) == sched::WaitResult::Satisfied
}

/// Milliseconds from the controllers' start to the end of the first
/// enumeration (0 if it has not ended).
pub fn enumeration_ms() -> u64 {
    let (s, e) = (STARTED.load(Ordering::Relaxed), FIRST_IDLE.load(Ordering::Relaxed));
    if e == 0 { 0 } else { time::ticks_to_ms(e.saturating_sub(s)) }
}

pub fn is_xhci(f: &crate::drivers::pci::Function) -> bool {
    (f.class, f.subclass, f.prog_if) == (0x0C, 0x03, 0x30)
}

/// Finds the xHCI controllers, starts them and the USB thread. Returns
/// the number of controllers.
pub fn init() -> usize {
    STARTED.store(cpu::rdtsc(), Ordering::Relaxed);
    let mut n = 0;
    for f in crate::drivers::pci::functions() {
        if !is_xhci(&f) {
            continue;
        }
        match xhci::Controller::probe(&f) {
            Ok(c) => {
                n += 1;
                kok!(
                    "USB: xHCI {} {}.{}, {} ports, {} slots, {} (vector {:#x})",
                    f.addr,
                    c.version >> 8,
                    (c.version >> 4) & 0xF,
                    c.ports,
                    c.max_slots,
                    if c.msix { "MSI-X" } else { "MSI" },
                    c.vector
                );
            }
            Err(e) => kwarn!("USB: xHCI {}: {}", f.addr, e),
        }
    }
    if n > 0 {
        sched::spawn_with("usb", sched::SERVICE_PRIORITY, None, run);
    } else {
        IDLE.store(true, Ordering::Release);
    }
    n
}

fn run() {
    KICKED.store(true, Ordering::Release);
    loop {
        if KICKED.swap(false, Ordering::AcqRel) {
            for c in xhci::controllers() {
                for port in c.take_changed_ports() {
                    root_port_changed(c, port);
                }
            }
            for hub in devices_where(|i| i.role == Role::Hub) {
                hub::check(&hub);
            }
            // Every device: one with a controller may have another role, of
            // an interface that came after the controller's.
            for d in devices_where(|_| true) {
                gamepad::check(&d);
                xusb::check(&d);
            }
            for d in devices_where(|_| true) {
                let broken = d.broken.load(Ordering::Acquire);
                for dci in 2..32u8 {
                    if broken & (1 << dci) != 0 && !d.gone.load(Ordering::Acquire) {
                        kwarn!("USB slot {}: endpoint {dci} failed; resetting it", d.slot);
                        if let Err(e) = d.restart_pipe(dci) {
                            kwarn!("USB slot {}: endpoint {dci} could not be restarted: {e:?}", d.slot);
                            d.broken.fetch_and(!(1 << dci), Ordering::AcqRel);
                        }
                    }
                }
            }
            continue;
        }
        IDLE.store(true, Ordering::Release);
        // A kick between the swap above and here would have found IDLE
        // still false: look again.
        if KICKED.load(Ordering::Acquire) {
            IDLE.store(false, Ordering::Release);
            continue;
        }
        if FIRST_IDLE.load(Ordering::Relaxed) == 0 {
            FIRST_IDLE.store(cpu::rdtsc(), Ordering::Relaxed);
        }
        IDLE_WAITERS.wake_all();
        WORK.wait_until(|| KICKED.load(Ordering::Acquire));
    }
}

/// A root hub port changed: attach or detach what is on it.
fn root_port_changed(c: &'static xhci::Controller, port: u8) {
    let v = c.clear_port_changes(port);
    let present = devices_where(|i| i.controller == c.index && i.parent.is_none() && i.root_port == port);
    let connected = v & xhci::PORT_CCS != 0;
    // A device that went away, or one replaced (a new connection while a
    // device is still listed), is detached first.
    if !present.is_empty() {
        if connected && v & xhci::PORT_CSC == 0 {
            return;
        }
        for d in present {
            detach(&d);
        }
    }
    if !connected {
        return;
    }
    let speed = match c.reset_port(port) {
        Ok(s) => s,
        Err(e) => {
            kwarn!("USB: port {port}: reset failed: {e:?}");
            return;
        }
    };
    let at = Attach { speed, root_port: port, route: 0, depth: 0, parent: None, tt: None };
    if let Err(e) = enumerate(c, &at) {
        kwarn!("USB: port {port}: {} device not enumerated: {e:?}", speed.name());
    }
}

/// Takes the device and everything behind it off the bus.
pub fn detach(d: &Arc<Device>) {
    let children = devices_where(|i| i.controller == d.ctrl.index && i.parent.is_some_and(|(s, _)| s == d.slot));
    for c in &children {
        detach(c);
    }
    let info = {
        let mut list = DEVICES.lock();
        let pos = list.iter().position(|e| Arc::ptr_eq(&e.dev, d));
        pos.map(|p| list.remove(p).info)
    };
    d.ctrl.free_slot(d);
    // Its disks fail from now on, and their volumes go.
    storage::detach(d);
    gamepad::detach(d);
    xusb::detach(d);
    if let Some(i) = info {
        DETACHED.fetch_add(1, Ordering::Relaxed);
        kprintln!("  usb: detached {} (slot {}, {})", describe(&i), i.slot, path(&i));
    }
}

/// The port path of a device, as "port 3" or "port 3.1.4".
pub fn path(i: &Info) -> String {
    let mut s = alloc::format!("port {}", i.root_port);
    for t in 0..i.depth {
        s.push_str(&alloc::format!(".{}", (i.route >> (4 * t)) & 0xF));
    }
    s
}

pub fn describe(i: &Info) -> String {
    if i.product_name.is_empty() {
        alloc::format!("{:04x}:{:04x}", i.vendor, i.product)
    } else {
        alloc::format!("{} ({:04x}:{:04x})", i.product_name, i.vendor, i.product)
    }
}

// ------------------------------------------------------- enumeration ----

/// Addresses and configures the device just reset at `at`, and starts its
/// class drivers.
pub fn enumerate(c: &'static xhci::Controller, at: &Attach) -> Result<Arc<Device>, UsbError> {
    let dev = c.address_device(at)?;
    match configure(&dev) {
        Ok(info) => {
            ENUMERATED.fetch_add(1, Ordering::Relaxed);
            kprintln!(
                "  usb: {} at {}, {}, slot {}, address {}{}",
                describe(&info),
                path(&info),
                at.speed.name(),
                info.slot,
                info.address,
                match info.role {
                    Role::Hub => alloc::format!(", hub with {} ports", info.hub_ports),
                    Role::Keyboard => String::from(", keyboard"),
                    Role::Mouse => String::from(", mouse"),
                    Role::Tablet => String::from(", tablet"),
                    Role::Gamepad => String::from(", game controller"),
                    Role::Storage => String::from(", mass storage"),
                    Role::None => String::new(),
                }
            );
            DEVICES.lock().push(Entry { dev: dev.clone(), info });
            if dev.hub_changed.load(Ordering::Acquire) != 0 {
                kick();
            }
            Ok(dev)
        }
        Err(e) => {
            c.free_slot(&dev);
            Err(e)
        }
    }
}

fn configure(dev: &Arc<Device>) -> Result<Info, UsbError> {
    // EP0's real max packet size is in the first 8 bytes.
    let mut d = [0u8; 18];
    let n = dev.control(Setup::get_descriptor(0, DESC_DEVICE, 0, 0, 8), &mut d[..8])?;
    if n < 8 || d[1] != DESC_DEVICE {
        return Err(UsbError::BadDescriptor);
    }
    let mps = if dev.speed >= Speed::Super { 1u16.checked_shl(u32::from(d[7])).unwrap_or(0) } else { u16::from(d[7]) };
    if !matches!(mps, 8 | 16 | 32 | 64 | 512) {
        return Err(UsbError::BadDescriptor);
    }
    if mps != dev.ep0_max_packet() {
        dev.set_ep0_max_packet(mps)?;
    }
    if dev.control(Setup::get_descriptor(0, DESC_DEVICE, 0, 0, 18), &mut d)? < 18 {
        return Err(UsbError::BadDescriptor);
    }
    let w = |o: usize| u16::from_le_bytes([d[o], d[o + 1]]);
    let mut info = Info {
        controller: dev.ctrl.index,
        slot: dev.slot,
        address: dev.address_assigned(),
        root_port: dev.root_port,
        route: dev.route,
        depth: dev.depth,
        parent: dev.parent,
        speed: Some(dev.speed),
        usb_version: w(2),
        vendor: w(8),
        product: w(10),
        version: w(12),
        class: d[4],
        max_packet0: mps,
        ..Info::default()
    };
    let lang = languages(dev);
    if let Some(l) = lang {
        info.manufacturer = string(dev, d[14], l).unwrap_or_default();
        info.product_name = string(dev, d[15], l).unwrap_or_default();
        info.serial = string(dev, d[16], l).unwrap_or_default();
    }

    // The first configuration.
    let mut head = [0u8; 9];
    if dev.control(Setup::get_descriptor(0, DESC_CONFIGURATION, 0, 0, 9), &mut head)? < 9 || head[1] != DESC_CONFIGURATION {
        return Err(UsbError::BadDescriptor);
    }
    let total = usize::from(u16::from_le_bytes([head[2], head[3]])).clamp(9, 4096);
    let mut cfg = alloc::vec![0u8; total];
    let n = dev.control(Setup::get_descriptor(0, DESC_CONFIGURATION, 0, 0, total as u16), &mut cfg)?;
    info.interfaces = parse_configuration(&cfg[..n]);
    dev.control(Setup { request_type: 0, request: SET_CONFIGURATION, value: u16::from(head[5]), index: 0, length: 0 }, &mut [])?;

    for iface in info.interfaces.clone() {
        let r = match iface.class {
            CLASS_HUB => hub::attach(dev, &iface, &mut info),
            // A game controller (and the pointer beside it, if there is
            // one), or else a keyboard or a pointer.
            CLASS_HID => match gamepad::attach(dev, &iface, &mut info) {
                Ok(false) => hid::attach(dev, &iface, &mut info),
                r => r.map(|_| ()),
            },
            // The probe touches no disk, the stick it came from included.
            CLASS_MASS_STORAGE if !crate::hwprobe::active() => storage::attach(dev, &iface, &mut info),
            CLASS_VENDOR => match (iface.subclass, iface.protocol) {
                (0x5D, 1 | 0x81) => xusb::attach(dev, &iface, &mut info).map(|_| ()),
                (0x47, 0xD0) => gip::attach(dev, &iface, &mut info).map(|_| ()),
                _ => Ok(()),
            },
            _ => Ok(()),
        };
        if let Err(e) = r {
            kwarn!("USB slot {}: interface {} (class {}): {e:?}", dev.slot, iface.number, iface.class);
        }
    }
    Ok(info)
}

/// The interfaces (alternate setting 0) of a configuration descriptor and
/// their endpoints.
pub fn parse_configuration(cfg: &[u8]) -> Vec<Interface> {
    let mut out: Vec<Interface> = Vec::new();
    let mut o = 0;
    let mut in_alt0 = false;
    while o + 2 <= cfg.len() {
        let len = usize::from(cfg[o]);
        if len < 2 || o + len > cfg.len() {
            break;
        }
        let b = &cfg[o..o + len];
        match b[1] {
            DESC_INTERFACE if len >= 9 => {
                in_alt0 = b[3] == 0;
                if in_alt0 {
                    out.push(Interface { number: b[2], class: b[5], subclass: b[6], protocol: b[7], ..Interface::default() });
                }
            }
            DESC_ENDPOINT if len >= 7 && in_alt0 => {
                if let Some(i) = out.last_mut() {
                    i.endpoints.push(Endpoint {
                        address: b[2],
                        attributes: b[3],
                        max_packet: u16::from_le_bytes([b[4], b[5]]),
                        interval: b[6],
                        max_burst: 0,
                    });
                }
            }
            DESC_SS_COMPANION if len >= 6 && in_alt0 => {
                if let Some(e) = out.last_mut().and_then(|i| i.endpoints.last_mut()) {
                    e.max_burst = b[2];
                }
            }
            hid::DESC_HID if len >= 9 && in_alt0 => {
                if let Some(i) = out.last_mut() {
                    // The descriptors it lists: (type, length) pairs.
                    let count = usize::from(b[5]);
                    for k in 0..count {
                        let p = 6 + k * 3;
                        if p + 3 <= len && b[p] == hid::DESC_REPORT {
                            i.report_length = u16::from_le_bytes([b[p + 1], b[p + 2]]);
                        }
                    }
                }
            }
            _ => {}
        }
        o += len;
    }
    out
}

/// The first language the device's strings come in (US English if it
/// has it).
fn languages(dev: &Device) -> Option<u16> {
    let mut b = [0u8; 64];
    let n = dev.control(Setup::get_descriptor(0, DESC_STRING, 0, 0, 64), &mut b).ok()?;
    let langs: Vec<u16> = (2..n.min(usize::from(b[0])) / 2 * 2).step_by(2).map(|o| u16::from_le_bytes([b[o], b[o + 1]])).collect();
    if langs.contains(&0x0409) { Some(0x0409) } else { langs.first().copied() }
}

/// String descriptor `index` in language `lang`, as Latin-1 text.
fn string(dev: &Device, index: u8, lang: u16) -> Option<String> {
    if index == 0 {
        return None;
    }
    let mut b = [0u8; 255];
    let n = dev.control(Setup::get_descriptor(0, DESC_STRING, index, lang, 255), &mut b).ok()?;
    let n = n.min(usize::from(b[0]));
    if n < 2 || b[1] != DESC_STRING {
        return None;
    }
    let s: String = (2..n - n % 2)
        .step_by(2)
        .map(|o| u16::from_le_bytes([b[o], b[o + 1]]))
        .map(|u| char::from_u32(u32::from(u)).filter(|c| !c.is_control()).unwrap_or('?'))
        .collect();
    Some(String::from(s.trim()))
}
