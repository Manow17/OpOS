//! USB HID (Device Class Definition for HID 1.11): keyboards in the boot
//! protocol, mice and tablets through their report descriptors (mice
//! that have none we can use fall back to the boot protocol), and the
//! media keys of consumer controls.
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
//!   logical ranges), and the wheels: the vertical one, and the horizontal
//!   one (the consumer page's AC Pan), whose turns are events of their
//!   own. A mouse's motion goes to the queue as relative motion; a
//!   tablet's position is scaled from its logical range to 0-65535
//!   (Windows's MOUSE_MOVE_ABSOLUTE).
//! * **Media keys** (volume, player, browser and launch keys) are usages
//!   of the consumer page: in an interface of their own, or in another
//!   report of a mouse's interface; one bit for each key, or an array of
//!   the keys held. They become key events with the E0 scan codes Windows
//!   gives them.
//! * **Raw input** lists each keyboard and pointer started here, and an
//!   interface's media keys as a keyboard; every event carries its
//!   device's handle, and a driver that is dropped takes its devices off
//!   the list ([`Listed`]).

use super::{Device, Driver, Info, Interface, Role, Setup, UsbError};
use crate::drivers::ps2::{self, KeyState};
use crate::{gui, input};
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::gui as abi;
use opos_winabi::rawinput::{RawDevice, TYPE_KEYBOARD, TYPE_MOUSE};

pub const DESC_HID: u8 = 0x21;
pub const DESC_REPORT: u8 = 0x22;
pub const SET_IDLE: u8 = 0x0A;
const SET_PROTOCOL: u8 = 0x0B;
const PROTOCOL_BOOT: u16 = 0;
const PROTOCOL_REPORT: u16 = 1;

fn class_request(dev: &Device, request: u8, value: u16, iface: u8) -> Result<(), UsbError> {
    dev.control(Setup { request_type: 0x21, request, value, index: u16::from(iface), length: 0 }, &mut []).map(|_| ())
}

/// Starts the HID interface `iface`: its protocol, no idle reports, and
/// the interrupt pipe of its reports. An interface with media keys alone
/// leaves the device's role and pipe to its other interfaces.
pub fn attach(dev: &Arc<Device>, iface: &Interface, info: &mut Info) -> Result<(), UsbError> {
    let ep = iface.endpoints.iter().find(|e| e.is_in() && e.is_interrupt()).copied().ok_or(UsbError::NoEndpoint)?;
    let boot = iface.subclass == 1;
    let (mut driver, role) = if boot && iface.protocol == 1 {
        class_request(dev, SET_PROTOCOL, PROTOCOL_BOOT, iface.number)?;
        (Driver::Keyboard(Keyboard::new()), Some(Role::Keyboard))
    } else {
        let mut reports = report_descriptor(dev, iface).and_then(|d| parse(&d)).unwrap_or_default();
        let boot_mouse = boot && iface.protocol == 2 && reports.pointer.is_none();
        if boot_mouse {
            reports = Layout::boot_mouse().into();
        }
        if reports.pointer.is_none() && reports.media.is_empty() {
            // Not a keyboard, a pointer or media keys we understand.
            return Ok(());
        }
        if boot {
            class_request(dev, SET_PROTOCOL, if boot_mouse { PROTOCOL_BOOT } else { PROTOCOL_REPORT }, iface.number)?;
        }
        let role = reports.pointer.map(|l| if l.absolute { Role::Tablet } else { Role::Mouse });
        let mut p = Pointer::new(reports, iface.number);
        p.boot = boot_mouse;
        (Driver::Pointer(p), role)
    };
    // Reports only when something changes (a stall here is allowed).
    let _ = class_request(dev, SET_IDLE, 0, iface.number);
    dev.configure(&[ep.config(dev.speed)], None)?;
    // Listed before the first report can come; a pipe that does not start
    // drops the driver, which takes it off the list again.
    match &mut driver {
        Driver::Keyboard(k) => k.list(info, iface.number),
        Driver::Pointer(p) => p.list(info),
        _ => {}
    }
    dev.start_pipe(ep.dci(), (ep.max_packet & 0x7FF).clamp(1, 1024), driver)?;
    if let Some(role) = role {
        info.role = role;
        info.pipe = ep.dci();
    }
    Ok(())
}

pub fn report_descriptor(dev: &Device, iface: &Interface) -> Option<Vec<u8>> {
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

/// A device on raw input's list, by its handle (0: not listed, as in the
/// self-tests); dropping it takes the device off the list.
struct Listed(u32);

impl Listed {
    /// Lists `d`, an interface of the USB device `info`.
    fn new(info: &Info, d: RawDevice) -> Listed {
        Listed(gui::rawinput::attach(RawDevice { bus: abi::DEVICE_USB.into(), vendor: info.vendor, product: info.product, ..d }))
    }
}

impl Drop for Listed {
    fn drop(&mut self) {
        gui::rawinput::detach(self.0);
    }
}

// ------------------------------------------------------------ keyboard ----

/// A boot keyboard: the last report and the shell's view of the keys.
pub struct Keyboard {
    last: [u8; 8],
    shell: KeyState,
    listed: Listed,
}

impl Keyboard {
    pub fn new() -> Keyboard {
        Keyboard { last: [0; 8], shell: KeyState::new(), listed: Listed(0) }
    }

    /// Lists the keyboard, `interface` of the device `info`, for raw input.
    fn list(&mut self, info: &Info, interface: u8) {
        self.listed = Listed::new(info, RawDevice { kind: TYPE_KEYBOARD, interface: interface.into(), ..RawDevice::default() });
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
                        gui::input::key_from(self.listed.0, code, flags, abi::DEVICE_USB);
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
        gui::input::key_from(self.listed.0, code, flags, abi::DEVICE_USB);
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
    let e0 = matches!(usage, 0x46 | 0x49..=0x52 | 0x54 | 0x58 | 0x65 | 0x66 | 0x7F..=0x81 | 0xE3 | 0xE4 | 0xE6 | 0xE7);
    let code = match usage {
        0x04..=0x63 => MAIN[usize::from(usage - 0x04)],
        0x64 => 0x56, // non-US \ |
        0x65 => 0x5D, // Application (menu)
        0x66 => 0x5E, // Power
        0x67 => 0x59, // keypad =
        0x68..=0x72 => 0x64 + (usage - 0x68), // F13-F23
        0x73 => 0x76,                          // F24
        0x7F => 0x20,                          // Mute
        0x80 => 0x30,                          // Volume Up
        0x81 => 0x2E,                          // Volume Down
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

/// Where a pointing device puts its buttons, motion and wheels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    /// The report's ID (its first byte), or 0 if the device uses none.
    pub report_id: u8,
    /// Bit offsets of buttons 1 to 5, one bit each.
    pub buttons: [Option<u32>; 5],
    pub x: Field,
    pub y: Field,
    pub wheel: Option<Field>,
    /// The horizontal wheel, positive to the right.
    pub pan: Option<Field>,
    pub absolute: bool,
}

impl Layout {
    /// The boot protocol's mouse report: buttons, X, Y (one byte each).
    pub fn boot_mouse() -> Layout {
        let axis = |offset| Field { offset, size: 8, min: -127, max: 127, relative: true };
        Layout { buttons: [Some(0), Some(1), Some(2), None, None], x: axis(8), y: axis(16), ..Layout::default() }
    }
}

/// The media keys: their usages on the consumer page (the page in the high
/// half) and the set 1 scan codes, all after E0, that Windows gives them
/// (Microsoft's table of scan codes in "Keyboard Input Overview").
#[rustfmt::skip]
const MEDIA_KEYS: [(u32, u8); 18] = [
    (0x000C_00B5, 0x19), // next track
    (0x000C_00B6, 0x10), // previous track
    (0x000C_00B7, 0x24), // stop
    (0x000C_00CD, 0x22), // play/pause
    (0x000C_00E2, 0x20), // mute
    (0x000C_00E9, 0x30), // volume up
    (0x000C_00EA, 0x2E), // volume down
    (0x000C_0183, 0x6D), // media player
    (0x000C_018A, 0x6C), // mail
    (0x000C_0192, 0x21), // calculator
    (0x000C_0194, 0x6B), // my computer
    (0x000C_0221, 0x65), // browser: search
    (0x000C_0223, 0x32), // home
    (0x000C_0224, 0x6A), // back
    (0x000C_0225, 0x69), // forward
    (0x000C_0226, 0x68), // stop
    (0x000C_0227, 0x67), // refresh
    (0x000C_022A, 0x66), // favourites
];

/// Most media fields taken from one descriptor (a keyboard has one bit for
/// each of its keys, or one array of a few slots).
pub const MAX_MEDIA_FIELDS: usize = 64;

/// How a field names media keys (as bits: bit n is `MEDIA_KEYS[n]`).
#[derive(Clone, Copy, Debug)]
enum Keys {
    /// The field is one key: held while it is not 0.
    One(u32),
    /// The field is the first of `slots` array slots, each holding the
    /// value of a key held; `values` are the media keys' values.
    Array { slots: u32, values: [Option<i32>; MEDIA_KEYS.len()] },
}

/// A field of a consumer control's report.
#[derive(Clone, Copy, Debug)]
pub struct MediaField {
    report_id: u8,
    field: Field,
    keys: Keys,
    /// The keys held in its last report.
    held: u32,
}

impl MediaField {
    /// The keys held in `report` (without the report ID byte); None if the
    /// report ends before the field does.
    fn read(&self, report: &[u8]) -> Option<u32> {
        match &self.keys {
            Keys::One(key) => self.field.get(report).map(|v| if v != 0 { *key } else { 0 }),
            Keys::Array { slots, values } => {
                let mut held = 0;
                for s in 0..*slots {
                    let slot = Field { offset: self.field.offset + s * u32::from(self.field.size), ..self.field };
                    let v = slot.get(report)?;
                    if let Some(k) = values.iter().position(|&key| key == Some(v)) {
                        held |= 1 << k;
                    }
                }
                Some(held)
            }
        }
    }
}

/// What an interface's reports hold that is understood here: a pointer,
/// media keys, or both.
#[derive(Clone, Debug, Default)]
pub struct Reports {
    pub pointer: Option<Layout>,
    pub media: Vec<MediaField>,
}

impl From<Layout> for Reports {
    fn from(l: Layout) -> Reports {
        Reports { pointer: Some(l), media: Vec::new() }
    }
}

// Usages, with their page in the high half.
const USAGE_POINTER: u32 = 0x0001_0001;
const USAGE_MOUSE: u32 = 0x0001_0002;
const USAGE_X: u32 = 0x0001_0030;
const USAGE_Y: u32 = 0x0001_0031;
const USAGE_WHEEL: u32 = 0x0001_0038;
const USAGE_BUTTON_1: u32 = 0x0009_0001;
const USAGE_BUTTON_5: u32 = 0x0009_0005;
const USAGE_CONSUMER_CONTROL: u32 = 0x000C_0001;
const USAGE_AC_PAN: u32 = 0x000C_0238;

#[derive(Clone, Copy, Default)]
struct Globals {
    page: u32,
    min: i32,
    max: i32,
    size: u32,
    count: u32,
    id: u8,
}

impl Globals {
    /// The fields of an input item at bit `base` of its report, as many as
    /// lie within [`MAX_REPORT_BITS`].
    fn fields(self, base: u32, relative: bool) -> impl Iterator<Item = (u32, Field)> {
        let fit = MAX_REPORT_BITS.saturating_sub(base).checked_div(self.size).unwrap_or(0);
        (0..self.count.min(fit)).map(move |k| {
            let offset = base + k * self.size;
            (k, Field { offset, size: self.size.min(32) as u8, min: self.min, max: self.max, relative })
        })
    }
}

/// The usages given for the next main item: a list or a range.
#[derive(Default)]
struct Usages {
    list: Vec<u32>,
    min: Option<u32>,
    max: Option<u32>,
}

impl Usages {
    /// `usage` with its page: its own (an extended usage) or `page`.
    fn full(usage: u32, page: u32) -> u32 {
        if usage > 0xFFFF { usage } else { page << 16 | usage }
    }

    /// The usage of field `k` (the last one goes for all that follow).
    fn get(&self, k: u32, page: u32) -> Option<u32> {
        if let Some(last) = self.list.last() {
            return Some(Self::full(*self.list.get(k as usize).unwrap_or(last), page));
        }
        let max = self.max.map_or(u32::MAX, |m| Self::full(m, page));
        self.min.map(|m| Self::full(m, page).saturating_add(k).min(max))
    }

    /// Where `usage` is among them, as an array field counts them.
    fn position(&self, usage: u32, page: u32) -> Option<u32> {
        if !self.list.is_empty() {
            return self.list.iter().position(|&u| Self::full(u, page) == usage).map(|p| p as u32);
        }
        let max = self.max.map_or(u32::MAX, |m| Self::full(m, page));
        usage.checked_sub(Self::full(self.min?, page)).filter(|_| usage <= max)
    }

    fn clear(&mut self) {
        self.list.clear();
        self.min = None;
        self.max = None;
    }
}

/// What an application collection is for.
#[derive(Clone, Copy)]
enum App {
    Other,
    Pointer,
    Consumer,
}

/// The pointer fields found in the reports with one ID.
#[derive(Default)]
struct Found {
    id: u8,
    buttons: [Option<u32>; 5],
    x: Option<Field>,
    y: Option<Field>,
    wheel: Option<Field>,
    pan: Option<Field>,
}

impl Found {
    /// The layout, if both axes are there and make sense.
    fn layout(self) -> Option<Layout> {
        let (x, y) = (self.x?, self.y?);
        if x.relative != y.relative || (!x.relative && (x.max <= x.min || y.max <= y.min)) {
            return None;
        }
        Some(Layout {
            report_id: self.id,
            buttons: self.buttons,
            x,
            y,
            wheel: self.wheel.filter(|w| w.relative),
            pan: self.pan.filter(|p| p.relative),
            absolute: !x.relative,
        })
    }
}

/// The longest input report looked into, in bits: an interrupt
/// transfer's packet is at most 1024 bytes. Fields past it cannot be read,
/// and a descriptor's Report Count (up to 2^32 - 1) is not followed past it.
const MAX_REPORT_BITS: u32 = 1024 * 8;

/// Finds the fields of a report descriptor that are understood here: the
/// first report with X and Y in an application collection of a mouse or a
/// pointer, and the media keys of the consumer controls. None if there are
/// neither (or the descriptor is malformed).
pub fn parse(desc: &[u8]) -> Option<Reports> {
    let mut g = Globals::default();
    let mut stack: Vec<Globals> = Vec::new();
    let mut usages = Usages::default();
    // Bits of input data so far, per report ID.
    let mut offsets = [0u32; 256];
    let mut depth = 0u32;
    let mut app = App::Other;
    let mut found: Vec<Found> = Vec::new();
    let mut media: Vec<MediaField> = Vec::new();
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
                let offset = &mut offsets[usize::from(g.id)];
                let fields = g.fields(*offset, unsigned & 4 != 0);
                *offset = offset.saturating_add(g.size.saturating_mul(g.count));
                match app {
                    App::Pointer if !constant && variable => pointer_fields(&mut found, &g, &usages, fields),
                    App::Consumer if !constant => media_fields(&mut media, &g, &usages, variable, fields),
                    _ => {}
                }
            }
            (0, 0xA) => {
                // Collection: an application collection says what the
                // device is.
                if depth == 0 {
                    app = match usages.get(0, g.page) {
                        Some(USAGE_MOUSE | USAGE_POINTER) => App::Pointer,
                        Some(USAGE_CONSUMER_CONTROL) => App::Consumer,
                        _ => App::Other,
                    };
                }
                depth += 1;
            }
            (0, 0xC) => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    app = App::Other;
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
            (1, 0x8) => g.id = unsigned as u8,
            (1, 0x9) => g.count = unsigned,
            (1, 0xA) => stack.push(g),
            (1, 0xB) => g = stack.pop()?,
            (1, _) => {}
            // Local items (an extended usage carries its page in the high
            // half).
            (2, 0x0) => usages.list.push(unsigned),
            (2, 0x1) => usages.min = Some(unsigned),
            (2, 0x2) => usages.max = Some(unsigned),
            (2, _) => {}
            _ => {}
        }
        if kind == 0 {
            usages.clear();
        }
    }
    let pointer = found.into_iter().find(|f| f.x.is_some() && f.y.is_some()).and_then(Found::layout);
    (pointer.is_some() || !media.is_empty()).then_some(Reports { pointer, media })
}

/// Takes the pointer's fields of an input item with variable fields.
fn pointer_fields(found: &mut Vec<Found>, g: &Globals, usages: &Usages, fields: impl Iterator<Item = (u32, Field)>) {
    let at = found.iter().position(|f| f.id == g.id).unwrap_or_else(|| {
        found.push(Found { id: g.id, ..Found::default() });
        found.len() - 1
    });
    let f = &mut found[at];
    for (k, field) in fields {
        let Some(usage) = usages.get(k, g.page) else { break };
        let slot = match usage {
            USAGE_X => &mut f.x,
            USAGE_Y => &mut f.y,
            USAGE_WHEEL => &mut f.wheel,
            USAGE_AC_PAN => &mut f.pan,
            USAGE_BUTTON_1..=USAGE_BUTTON_5 if g.size == 1 => {
                f.buttons[(usage - USAGE_BUTTON_1) as usize].get_or_insert(field.offset);
                continue;
            }
            _ => continue,
        };
        slot.get_or_insert(field);
    }
}

/// Takes the media keys of a consumer control's input item: a field for
/// each key (`variable`), or an array.
fn media_fields(media: &mut Vec<MediaField>, g: &Globals, usages: &Usages, variable: bool, mut fields: impl Iterator<Item = (u32, Field)>) {
    if variable {
        for (k, field) in fields {
            let Some(usage) = usages.get(k, g.page).filter(|_| media.len() < MAX_MEDIA_FIELDS) else { break };
            if let Some(n) = MEDIA_KEYS.iter().position(|key| key.0 == usage) {
                media.push(MediaField { report_id: g.id, field, keys: Keys::One(1 << n), held: 0 });
            }
        }
        return;
    }
    let Some((_, field)) = fields.next() else { return };
    // An array that does not end within a report cannot be read.
    if fields.count() as u32 + 1 != g.count || g.size > 32 || media.len() >= MAX_MEDIA_FIELDS {
        return;
    }
    // The logical minimum stands for the first usage, and so on.
    let values = MEDIA_KEYS.map(|(usage, _)| {
        let n = usages.position(usage, g.page)?;
        i32::try_from(i64::from(g.min) + i64::from(n)).ok().filter(|&v| v <= g.max)
    });
    if values.iter().any(Option::is_some) {
        media.push(MediaField { report_id: g.id, field, keys: Keys::Array { slots: g.count, values }, held: 0 });
    }
}

// ---------------------------------------------- pointers and media keys ----

/// A mouse or a tablet, media keys, or both in one interface.
pub struct Pointer {
    pub layout: Option<Layout>,
    media: Vec<MediaField>,
    /// Decoding boot reports instead (the mouse was put in the boot
    /// protocol).
    pub boot: bool,
    pub interface: u8,
    buttons: u32,
    /// Last absolute position (scaled), for tablets.
    at: Option<(i32, i32)>,
    mouse: Listed,
    keyboard: Listed,
}

/// What one report means: (dx or x, dy or y, button transitions, wheel,
/// buttons held, absolute).
pub type Decoded = (i32, i32, u16, i16, u32, bool);

/// The report in `data` without its ID byte, if its ID is `id` (0: the
/// device uses none).
fn body(id: u8, data: &[u8]) -> Option<&[u8]> {
    if id == 0 {
        return Some(data);
    }
    data.split_first().filter(|(first, _)| **first == id).map(|(_, rest)| rest)
}

/// Wheel notches in WHEEL_DELTA units.
fn turned(notches: i32) -> i16 {
    (notches.clamp(-273, 273) * i32::from(abi::WHEEL_DELTA)) as i16
}

impl Pointer {
    pub fn new(reports: impl Into<Reports>, interface: u8) -> Pointer {
        let Reports { pointer, media } = reports.into();
        Pointer { layout: pointer, media, boot: false, interface, buttons: 0, at: None, mouse: Listed(0), keyboard: Listed(0) }
    }

    /// Lists the mouse, and the media keys as a keyboard, for raw input.
    pub fn list(&mut self, info: &Info) {
        let interface = self.interface.into();
        if let Some(l) = self.layout {
            let buttons = l.buttons.iter().flatten().count() as u16;
            let hwheel = l.pan.is_some().into();
            self.mouse = Listed::new(info, RawDevice { kind: TYPE_MOUSE, interface, buttons, hwheel, ..RawDevice::default() });
        }
        if !self.media.is_empty() {
            self.keyboard = Listed::new(info, RawDevice { kind: TYPE_KEYBOARD, interface, ..RawDevice::default() });
        }
    }

    /// The layout of the reports the mouse sends now.
    fn current(&self) -> Option<Layout> {
        if self.boot { Some(Layout::boot_mouse()) } else { self.layout }
    }

    /// Decodes a report but for the horizontal wheel; None if it says
    /// nothing new (or belongs to another report ID).
    pub fn decode(&mut self, data: &[u8]) -> Option<Decoded> {
        let l = self.current()?;
        let report = body(l.report_id, data)?;
        let mut buttons = 0u32;
        for (b, bit) in l.buttons.iter().enumerate() {
            if bit.is_some_and(|bit| report.get((bit / 8) as usize).is_some_and(|v| v & (1 << (bit % 8)) != 0)) {
                buttons |= 1 << b;
            }
        }
        let x = l.x.get(report)?;
        let y = l.y.get(report)?;
        let wheel = turned(l.wheel.and_then(|w| w.get(report)).unwrap_or(0));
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
        if l.absolute {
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

    /// The horizontal wheel's turn in a report just [decoded](Self::decode),
    /// as an event of its own: no motion (a tablet stays where it is) and
    /// no button transitions.
    pub fn pan(&self, data: &[u8]) -> Option<Decoded> {
        let l = self.current()?;
        let wheel = turned(l.pan?.get(body(l.report_id, data)?)?);
        if wheel == 0 {
            return None;
        }
        let (x, y) = if l.absolute { self.at? } else { (0, 0) };
        Some((x, y, abi::MOUSE_WHEEL, wheel, self.buttons, l.absolute))
    }

    /// The media keys a report says went up and went down (bit n is
    /// `MEDIA_KEYS[n]`).
    pub fn media(&mut self, data: &[u8]) -> (u32, u32) {
        if self.boot {
            return (0, 0);
        }
        let (mut before, mut after) = (0, 0);
        for f in &mut self.media {
            before |= f.held;
            if let Some(held) = body(f.report_id, data).and_then(|report| f.read(report)) {
                f.held = held;
            }
            after |= f.held;
        }
        (before & !after, after & !before)
    }

    /// A report from the interrupt pipe: its events go to the raw input
    /// queue. (InputEvent has one wheel, so a report with both makes two
    /// events.)
    pub fn report(&mut self, data: &[u8]) {
        for (event, wheel_flag) in [(self.decode(data), 0), (self.pan(data), abi::MOUSE_HWHEEL)] {
            if let Some((x, y, code, wheel, buttons, absolute)) = event {
                let motion = if absolute { abi::MOUSE_MOVE_ABSOLUTE } else { abi::MOUSE_MOVE_RELATIVE };
                gui::input::pointer_from(self.mouse.0, abi::DEVICE_USB, motion | wheel_flag, x, y, code, wheel, buttons);
            }
        }
        let (up, down) = self.media(data);
        for (keys, flags) in [(up, abi::KEY_E0 | abi::KEY_BREAK), (down, abi::KEY_E0)] {
            for (n, (_, code)) in MEDIA_KEYS.iter().enumerate() {
                if keys & (1 << n) != 0 {
                    gui::input::key_from(self.keyboard.0, *code, flags, abi::DEVICE_USB);
                }
            }
        }
    }
}
