//! USB HID (Device Class Definition for HID 1.11): keyboards in the boot
//! protocol, mice and tablets through their report descriptors (mice
//! that have none we can use fall back to the boot protocol).
//!
//! * **Keyboards** send 8-byte boot reports: modifier bits and up to six
//!   keys held. Each report is compared with the previous one, and every
//!   key that went down or up becomes a raw input event with its set 1
//!   scan code (and E0/E1 prefix flags), as Windows's keyboard class
//!   driver translates HID usages, so the raw input queue looks the same
//!   for USB and PS/2 keyboards: releases first, then modifiers, then
//!   presses. Pause gives E1 1D 45 E1 9D C5 when pressed and nothing
//!   when released; Print Screen comes with its E0 2A prefix. Keys also
//!   become characters for the kernel shell, as PS/2 keys do (not while a
//!   compositor owns the display). Reports with the error roll-over code
//!   (too many keys) are ignored.
//! * **The report descriptor** is parsed into the input fields of one
//!   report: buttons 1-5, X and Y (relative or absolute, with their
//!   logical ranges), and the wheel. A mouse's motion goes to the queue as
//!   relative motion; a tablet's position is scaled from its logical
//!   range to 0-65535 (Windows's MOUSE_MOVE_ABSOLUTE).

use super::{Device, Driver, Info, Interface, Role, Setup, UsbError};
use crate::drivers::ps2::{self, KeyState};
use crate::{gui, input};
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::gui as abi;

pub const DESC_HID: u8 = 0x21;
pub const DESC_REPORT: u8 = 0x22;
const SET_IDLE: u8 = 0x0A;
const SET_PROTOCOL: u8 = 0x0B;
const PROTOCOL_BOOT: u16 = 0;
const PROTOCOL_REPORT: u16 = 1;

fn class_request(dev: &Device, request: u8, value: u16, iface: u8) -> Result<(), UsbError> {
    dev.control(Setup { request_type: 0x21, request, value, index: u16::from(iface), length: 0 }, &mut []).map(|_| ())
}

/// Starts the HID interface `iface`: its protocol, no idle reports, and
/// the interrupt pipe of its reports.
pub fn attach(dev: &Arc<Device>, iface: &Interface, info: &mut Info) -> Result<(), UsbError> {
    let ep = iface.endpoints.iter().find(|e| e.is_in() && e.is_interrupt()).copied().ok_or(UsbError::NoEndpoint)?;
    let boot = iface.subclass == 1;
    let (driver, role) = if boot && iface.protocol == 1 {
        class_request(dev, SET_PROTOCOL, PROTOCOL_BOOT, iface.number)?;
        // Reports only when something changes (a stall here is allowed).
        let _ = class_request(dev, SET_IDLE, 0, iface.number);
        (Driver::Keyboard(Keyboard::new()), Role::Keyboard)
    } else {
        let layout = report_descriptor(dev, iface).and_then(|d| parse(&d));
        match layout {
            Some(l) => {
                if boot {
                    class_request(dev, SET_PROTOCOL, PROTOCOL_REPORT, iface.number)?;
                }
                let _ = class_request(dev, SET_IDLE, 0, iface.number);
                let role = if l.absolute { Role::Tablet } else { Role::Mouse };
                (Driver::Pointer(Pointer::new(l, iface.number)), role)
            }
            None if boot && iface.protocol == 2 => {
                class_request(dev, SET_PROTOCOL, PROTOCOL_BOOT, iface.number)?;
                let _ = class_request(dev, SET_IDLE, 0, iface.number);
                let mut p = Pointer::new(Layout::boot_mouse(), iface.number);
                p.boot = true;
                (Driver::Pointer(p), Role::Mouse)
            }
            // Not a keyboard or a pointer we understand.
            None => return Ok(()),
        }
    };
    dev.configure(&[ep.config(dev.speed)], None)?;
    dev.start_pipe(ep.dci(), (ep.max_packet & 0x7FF).clamp(1, 1024), driver)?;
    info.role = role;
    info.pipe = ep.dci();
    Ok(())
}

fn report_descriptor(dev: &Device, iface: &Interface) -> Option<Vec<u8>> {
    let len = iface.report_length;
    if len == 0 {
        return None;
    }
    let mut d = alloc::vec![0u8; usize::from(len)];
    let n = dev.control(Setup::get_descriptor(1, DESC_REPORT, 0, u16::from(iface.number), len), &mut d).ok()?;
    d.truncate(n);
    Some(d)
}

/// Puts a mouse into the boot protocol (`boot`) or back into its report
/// protocol, and decodes its reports accordingly (for the self-test).
pub fn set_boot_protocol(dev: &Device, info: &Info, boot: bool) -> Result<(), UsbError> {
    let iface = dev
        .with_driver(info.pipe, |d| match d {
            Driver::Pointer(p) => Some(p.interface),
            _ => None,
        })
        .flatten()
        .ok_or(UsbError::NoEndpoint)?;
    class_request(dev, SET_PROTOCOL, if boot { PROTOCOL_BOOT } else { PROTOCOL_REPORT }, iface)?;
    dev.with_driver(info.pipe, |d| {
        if let Driver::Pointer(p) = d {
            p.boot = boot;
        }
    });
    Ok(())
}

/// Whether the console (the kernel shell) gets typed characters: not
/// while a compositor owns the display.
fn console() -> bool {
    !gui::display::get().is_some_and(|d| d.is_owned())
}

// ------------------------------------------------------------ keyboard ----

/// A boot keyboard: the last report and the shell's view of the keys.
pub struct Keyboard {
    last: [u8; 8],
    shell: KeyState,
}

impl Keyboard {
    pub fn new() -> Keyboard {
        Keyboard { last: [0; 8], shell: KeyState::new() }
    }

    /// A boot report: modifiers, reserved, six keys.
    pub fn report(&mut self, data: &[u8]) {
        if data.len() < 3 {
            return;
        }
        let mut r = [0u8; 8];
        let n = data.len().min(8);
        r[..n].copy_from_slice(&data[..n]);
        // Error roll-over, POST fail, undefined error: no key information.
        if r[2..].iter().any(|&k| (1..=3).contains(&k)) {
            return;
        }
        let console = console();
        let last = self.last;
        for &k in &last[2..] {
            if k >= 4 && !r[2..].contains(&k) {
                self.key(k, true, console);
            }
        }
        let changed = last[0] ^ r[0];
        for bit in 0..8 {
            if changed & (1 << bit) != 0 {
                self.key(0xE0 + bit, r[0] & (1 << bit) == 0, console);
            }
        }
        for (i, &k) in r[2..].iter().enumerate() {
            if k >= 4 && !last[2..].contains(&k) && !r[2..2 + i].contains(&k) {
                self.key(k, false, console);
            }
        }
        self.last = r;
    }

    fn key(&mut self, usage: u8, up: bool, console: bool) {
        let b = if up { abi::KEY_BREAK } else { 0 };
        match usage {
            // Pause: the whole E1 sequence on the press, nothing on release.
            0x48 => {
                if !up {
                    for (code, flags) in [(0x1D, abi::KEY_E1), (0x45, 0), (0x1D, abi::KEY_E1 | abi::KEY_BREAK), (0x45, abi::KEY_BREAK)] {
                        gui::input::key(code, flags, abi::DEVICE_USB);
                    }
                }
            }
            // Print Screen: E0 2A E0 37, released E0 B7 E0 AA.
            0x46 => {
                let seq: [u8; 2] = if up { [0x37, 0x2A] } else { [0x2A, 0x37] };
                for code in seq {
                    self.emit(code, abi::KEY_E0 | b, console);
                }
            }
            _ => {
                if let Some((code, e0)) = scan_code(usage) {
                    self.emit(code, if e0 { abi::KEY_E0 } else { 0 } | b, console);
                }
            }
        }
    }

    fn emit(&mut self, code: u8, flags: u16, console: bool) {
        gui::input::key(code, flags, abi::DEVICE_USB);
        if flags & abi::KEY_E0 != 0 {
            let _ = ps2::translate(&mut self.shell, 0xE0);
        }
        let byte = code | if flags & abi::KEY_BREAK != 0 { 0x80 } else { 0 };
        if let Some(c) = ps2::translate(&mut self.shell, byte) {
            if console {
                input::push(c);
            }
        }
    }
}

impl Default for Keyboard {
    fn default() -> Self {
        Self::new()
    }
}

/// The set 1 make code of a keyboard usage (page 7), and whether it has
/// the E0 prefix: the translation Windows documents for USB keyboards
/// (Pause and Print Screen are handled apart).
pub fn scan_code(usage: u8) -> Option<(u8, bool)> {
    #[rustfmt::skip]
    const MAIN: [u8; 0x64 - 0x04] = [
        // 04: a-z
        0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18, 0x19,
        0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C,
        // 1E: 1-9, 0
        0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B,
        // 28: Enter, Esc, Backspace, Tab, Space, - = [ ] \ (non-US #) ; ' ` , . /
        0x1C, 0x01, 0x0E, 0x0F, 0x39, 0x0C, 0x0D, 0x1A, 0x1B, 0x2B, 0x2B, 0x27, 0x28, 0x29, 0x33, 0x34,
        0x35,
        // 39: Caps Lock, F1-F12
        0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x57, 0x58,
        // 46: Print Screen, Scroll Lock, Pause (apart), Insert, Home, Page Up,
        // Delete, End, Page Down, Right, Left, Down, Up (E0 but Scroll Lock)
        0x37, 0x46, 0x45, 0x52, 0x47, 0x49, 0x53, 0x4F, 0x51, 0x4D, 0x4B, 0x50, 0x48,
        // 53: Num Lock, keypad / * - + Enter 1-9 0 .
        0x45, 0x35, 0x37, 0x4A, 0x4E, 0x1C, 0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49, 0x52,
        0x53,
    ];
    let e0 = matches!(usage, 0x46 | 0x49..=0x52 | 0x54 | 0x58 | 0x65 | 0x66 | 0xE3 | 0xE4 | 0xE6 | 0xE7);
    let code = match usage {
        0x04..=0x63 => MAIN[usize::from(usage - 0x04)],
        0x64 => 0x56, // non-US \ |
        0x65 => 0x5D, // Application (menu)
        0x66 => 0x5E, // Power
        0x67 => 0x59, // keypad =
        0x68..=0x72 => 0x64 + (usage - 0x68), // F13-F23
        0x73 => 0x76,                          // F24
        0x85 => 0x7E,                          // keypad , (Brazil)
        0x87 => 0x73,                          // International1 (Ro)
        0x88 => 0x70,                          // International2 (Katakana/Hiragana)
        0x89 => 0x7D,                          // International3 (Yen)
        0x8A => 0x79,                          // International4 (Henkan)
        0x8B => 0x7B,                          // International5 (Muhenkan)
        0xE0 => 0x1D,                          // left Ctrl
        0xE1 => 0x2A,                          // left Shift
        0xE2 => 0x38,                          // left Alt
        0xE3 => 0x5B,                          // left GUI
        0xE4 => 0x1D,                          // right Ctrl
        0xE5 => 0x36,                          // right Shift
        0xE6 => 0x38,                          // right Alt
        0xE7 => 0x5C,                          // right GUI
        _ => return None,
    };
    Some((code, e0))
}

// ------------------------------------------------- report descriptors ----

/// One input field: where it is in its report (bits after the report ID
/// byte) and its logical range.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Field {
    pub offset: u32,
    pub size: u8,
    pub min: i32,
    pub max: i32,
    pub relative: bool,
}

impl Field {
    /// The field's value in `report` (without the report ID byte).
    pub fn get(&self, report: &[u8]) -> Option<i32> {
        let size = u32::from(self.size);
        if size == 0 || size > 32 || (u64::from(self.offset) + u64::from(size)).div_ceil(8) > report.len() as u64 {
            return None;
        }
        let mut v: u64 = 0;
        for i in 0..size {
            let bit = self.offset + i;
            if report[(bit / 8) as usize] & (1 << (bit % 8)) != 0 {
                v |= 1 << i;
            }
        }
        // Signed when the logical range goes below zero.
        if self.min < 0 && size < 64 && v & (1 << (size - 1)) != 0 {
            v |= !0u64 << size;
        }
        Some(v as i64 as i32)
    }
}

/// Where a pointing device puts its buttons, motion and wheel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    /// The report's ID (its first byte), or 0 if the device uses none.
    pub report_id: u8,
    /// Bit offset of button 1 (buttons follow, one bit each) and their
    /// count (at most 5 are used).
    pub buttons: Option<(u32, u8)>,
    pub x: Field,
    pub y: Field,
    pub wheel: Option<Field>,
    pub absolute: bool,
}

impl Layout {
    /// The boot protocol's mouse report: buttons, X, Y (one byte each).
    pub fn boot_mouse() -> Layout {
        let axis = |offset| Field { offset, size: 8, min: -127, max: 127, relative: true };
        Layout { report_id: 0, buttons: Some((0, 3)), x: axis(8), y: axis(16), wheel: None, absolute: false }
    }
}

const PAGE_DESKTOP: u32 = 0x01;
const PAGE_BUTTON: u32 = 0x09;
const USAGE_POINTER: u32 = 0x01;
const USAGE_MOUSE: u32 = 0x02;
const USAGE_X: u32 = 0x30;
const USAGE_Y: u32 = 0x31;
const USAGE_WHEEL: u32 = 0x38;

#[derive(Clone, Copy, Default)]
struct Globals {
    page: u32,
    min: i32,
    max: i32,
    size: u32,
    count: u32,
    id: u8,
}

/// The longest input report looked into, in bits: an interrupt
/// transfer's packet is at most 1024 bytes. Fields past it cannot be read,
/// and a descriptor's Report Count (up to 2^32 - 1) is not followed past it.
const MAX_REPORT_BITS: u32 = 1024 * 8;

/// Finds the pointer fields of a report descriptor: the first report
/// with X and Y in an application collection of a mouse or a pointer.
/// None if there is no such report (or the descriptor is malformed).
pub fn parse(desc: &[u8]) -> Option<Layout> {
    let mut g = Globals::default();
    let mut stack: Vec<Globals> = Vec::new();
    let mut usages: Vec<u32> = Vec::new();
    let (mut usage_min, mut usage_max) = (None::<u32>, None::<u32>);
    // Bits of input data so far, per report ID.
    let mut offsets = [0u32; 256];
    let mut uses_ids = false;
    let mut depth = 0u32;
    let mut app_ok = false;
    // Per report ID found: x, y, wheel, buttons.
    struct Found {
        id: u8,
        x: Option<Field>,
        y: Option<Field>,
        wheel: Option<Field>,
        buttons: Option<(u32, u8)>,
    }
    let mut found: Vec<Found> = Vec::new();
    let mut i = 0;
    while i < desc.len() {
        let prefix = desc[i];
        if prefix == 0xFE {
            // A long item: skip it.
            let len = usize::from(*desc.get(i + 1)?);
            i += 3 + len;
            continue;
        }
        let size = [0, 1, 2, 4][usize::from(prefix & 3)];
        if i + 1 + size > desc.len() {
            return None;
        }
        let bytes = &desc[i + 1..i + 1 + size];
        let unsigned = bytes.iter().rev().fold(0u32, |a, &b| a << 8 | u32::from(b));
        let signed = match size {
            1 => i32::from(bytes[0] as i8),
            2 => i32::from(i16::from_le_bytes([bytes[0], bytes[1]])),
            4 => unsigned as i32,
            _ => 0,
        };
        let kind = (prefix >> 2) & 3;
        let tag = prefix >> 4;
        i += 1 + size;
        match (kind, tag) {
            // Main items.
            (0, 0x8) => {
                // Input.
                let constant = unsigned & 1 != 0;
                let variable = unsigned & 2 != 0;
                let relative = unsigned & 4 != 0;
                let id = usize::from(g.id);
                let base = offsets[id];
                if !constant && variable && app_ok && g.size > 0 {
                    for k in 0..g.count {
                        let Some(offset) = k.checked_mul(g.size).and_then(|o| o.checked_add(base)).filter(|o| o.saturating_add(g.size) <= MAX_REPORT_BITS)
                        else {
                            break;
                        };
                        let usage = if !usages.is_empty() {
                            Some(usages[(k as usize).min(usages.len() - 1)])
                        } else {
                            usage_min.map(|m| m.saturating_add(k).min(usage_max.unwrap_or(u32::MAX)))
                        };
                        let Some(u) = usage else { continue };
                        let page = if u > 0xFFFF { u >> 16 } else { g.page };
                        let id_ = u & 0xFFFF;
                        let field = Field {
                            offset,
                            size: g.size.min(32) as u8,
                            min: g.min,
                            max: g.max,
                            relative,
                        };
                        let f = match found.iter_mut().position(|f| f.id == g.id) {
                            Some(p) => &mut found[p],
                            None => {
                                found.push(Found { id: g.id, x: None, y: None, wheel: None, buttons: None });
                                found.last_mut().unwrap()
                            }
                        };
                        match (page, id_) {
                            (PAGE_DESKTOP, USAGE_X) if f.x.is_none() => f.x = Some(field),
                            (PAGE_DESKTOP, USAGE_Y) if f.y.is_none() => f.y = Some(field),
                            (PAGE_DESKTOP, USAGE_WHEEL) if f.wheel.is_none() => f.wheel = Some(field),
                            (PAGE_BUTTON, 1..=5) if g.size == 1 => match f.buttons {
                                None if id_ == 1 => f.buttons = Some((field.offset, 1)),
                                Some((o, n)) if field.offset == o + u32::from(n) && id_ == u32::from(n) + 1 => {
                                    f.buttons = Some((o, n + 1));
                                }
                                _ => {}
                            },
                            _ => {}
                        }
                    }
                }
                offsets[id] = base.saturating_add(g.size.saturating_mul(g.count));
            }
            (0, 0xA) => {
                // Collection: an application collection says what the
                // device is.
                if depth == 0 {
                    let u = usages.first().copied().or(usage_min).unwrap_or(0);
                    let page = if u > 0xFFFF { u >> 16 } else { g.page };
                    app_ok = page == PAGE_DESKTOP && matches!(u & 0xFFFF, USAGE_MOUSE | USAGE_POINTER);
                }
                depth += 1;
            }
            (0, 0xC) => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    app_ok = false;
                }
            }
            (0, _) => {}
            // Global items.
            (1, 0x0) => g.page = unsigned,
            (1, 0x1) => g.min = signed,
            (1, 0x2) => {
                g.max = signed;
                if g.min >= 0 && signed < 0 {
                    g.max = unsigned as i32;
                }
            }
            (1, 0x7) => g.size = unsigned,
            (1, 0x8) => {
                g.id = unsigned as u8;
                uses_ids = true;
            }
            (1, 0x9) => g.count = unsigned,
            (1, 0xA) => stack.push(g),
            (1, 0xB) => g = stack.pop()?,
            (1, _) => {}
            // Local items (an extended usage carries its page in the high
            // half).
            (2, 0x0) => usages.push(if size == 4 { unsigned } else { unsigned & 0xFFFF }),
            (2, 0x1) => usage_min = Some(unsigned),
            (2, 0x2) => usage_max = Some(unsigned),
            (2, _) => {}
            _ => {}
        }
        if kind == 0 {
            usages.clear();
            usage_min = None;
            usage_max = None;
        }
    }
    let f = found.into_iter().find(|f| f.x.is_some() && f.y.is_some())?;
    let (x, y) = (f.x?, f.y?);
    if x.relative != y.relative || (!x.relative && (x.max <= x.min || y.max <= y.min)) {
        return None;
    }
    Some(Layout {
        report_id: if uses_ids { f.id } else { 0 },
        buttons: f.buttons,
        x,
        y,
        wheel: f.wheel.filter(|w| w.relative),
        absolute: !x.relative,
    })
}

// ------------------------------------------------------------ pointers ----

/// A mouse or a tablet.
pub struct Pointer {
    pub layout: Layout,
    /// Decoding boot reports instead (the mouse was put in the boot
    /// protocol).
    pub boot: bool,
    pub interface: u8,
    buttons: u32,
    /// Last absolute position (scaled), for tablets.
    at: Option<(i32, i32)>,
}

/// What one report means: (dx or x, dy or y, button transitions, wheel,
/// buttons held, absolute).
pub type Decoded = (i32, i32, u16, i16, u32, bool);

impl Pointer {
    pub fn new(layout: Layout, interface: u8) -> Pointer {
        Pointer { layout, boot: false, interface, buttons: 0, at: None }
    }

    /// Decodes a report; None if it says nothing new (or belongs to
    /// another report ID).
    pub fn decode(&mut self, data: &[u8]) -> Option<Decoded> {
        let boot = Layout::boot_mouse();
        let l = if self.boot { &boot } else { &self.layout };
        let report = if l.report_id != 0 {
            if data.first() != Some(&l.report_id) {
                return None;
            }
            &data[1..]
        } else {
            data
        };
        let mut buttons = 0u32;
        if let Some((o, n)) = l.buttons {
            for b in 0..u32::from(n.min(5)) {
                let bit = o + b;
                if report.get((bit / 8) as usize).is_some_and(|v| v & (1 << (bit % 8)) != 0) {
                    buttons |= 1 << b;
                }
            }
        }
        let x = l.x.get(report)?;
        let y = l.y.get(report)?;
        let wheel = l.wheel.and_then(|w| w.get(report)).unwrap_or(0);
        let wheel = (wheel.clamp(-273, 273) * i32::from(abi::WHEEL_DELTA)) as i16;
        let changed = buttons ^ self.buttons;
        self.buttons = buttons;
        let mut code = if wheel != 0 { abi::MOUSE_WHEEL } else { 0 };
        for (bit, down, up) in [
            (abi::BUTTON_LEFT, abi::MOUSE_LEFT_DOWN, abi::MOUSE_LEFT_UP),
            (abi::BUTTON_RIGHT, abi::MOUSE_RIGHT_DOWN, abi::MOUSE_RIGHT_UP),
            (abi::BUTTON_MIDDLE, abi::MOUSE_MIDDLE_DOWN, abi::MOUSE_MIDDLE_UP),
            (abi::BUTTON_4, abi::MOUSE_BUTTON_4_DOWN, abi::MOUSE_BUTTON_4_UP),
            (abi::BUTTON_5, abi::MOUSE_BUTTON_5_DOWN, abi::MOUSE_BUTTON_5_UP),
        ] {
            if changed & bit != 0 {
                code |= if buttons & bit != 0 { down } else { up };
            }
        }
        if l.absolute && !self.boot {
            let scale = |v: i32, f: &Field| {
                let span = i64::from(f.max) - i64::from(f.min);
                ((i64::from(v.clamp(f.min, f.max)) - i64::from(f.min)) * 65535 / span) as i32
            };
            let at = (scale(x, &l.x), scale(y, &l.y));
            if self.at == Some(at) && code == 0 {
                return None;
            }
            self.at = Some(at);
            Some((at.0, at.1, code, wheel, buttons, true))
        } else {
            if x == 0 && y == 0 && code == 0 {
                return None;
            }
            Some((x, y, code, wheel, buttons, false))
        }
    }

    /// A report from the interrupt pipe: the event goes to the raw input
    /// queue.
    pub fn report(&mut self, data: &[u8]) {
        if let Some((x, y, code, wheel, buttons, absolute)) = self.decode(data) {
            if absolute {
                gui::input::absolute(x, y, code, wheel, buttons, abi::DEVICE_USB);
            } else {
                gui::input::pointer(x, y, code, wheel, buttons, abi::DEVICE_USB);
            }
        }
    }
}
