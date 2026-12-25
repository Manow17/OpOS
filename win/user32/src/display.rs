//! The screen's modes: EnumDisplaySettings, ChangeDisplaySettings and
//! EnumDisplayDevices, over win32u's `OpListModes` and `OpSetMode`; and
//! what a process's windows do when the screen has another size.
//!
//! Measured on Windows 11 (win/tests/c/dispmode.c):
//!
//! * EnumDisplaySettings takes DEVMODE's `dmSize` for nothing: it writes the
//!   188 bytes (124 in ANSI) up to `dmDisplayFrequency` and says so in
//!   `dmSize`; a failed call writes only that. EnumDisplaySettingsEx fills
//!   `dmSize` bytes and clears `dmDriverExtra` more. The ANSI ones leave
//!   what follows a string's end, and `dmLogPixels`, as they were.
//! * EnumDisplayDevices writes `cb` bytes, a field only if all of it fits,
//!   and clears them when there is no such device. No failed query sets
//!   the last error.
//! * The one in use has a position and 96 logical pixels per inch, and says
//!   "CDD"; the others say "cdd".
//!
//! There is one screen, `\\.\DISPLAY1`, of 32 bits per pixel. The mode kept
//! with CDS_UPDATEREGISTRY is in the registry where Windows's drivers had
//! it, `DefaultSettings.*` under the key EnumDisplayDevices names; the
//! desktop's shell sets it when it starts.

use crate::sys::*;
use crate::window;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use opos_winabi::gui::Mode;

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    fn OpOpenDisplay(handle: *mut usize, flags: u32, info: *mut u8, info_len: u32) -> i32;
    fn OpListModes(display: usize, modes: *mut Mode, room: u32, count: *mut u32) -> i32;
    fn OpSetMode(display: usize, mode: *const Mode) -> i32;
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum: u16,
    buffer: *const u16,
}

#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root: usize,
    name: *const UnicodeString,
    attributes: u32,
    security: usize,
    qos: usize,
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtClose(handle: usize) -> i32;
    fn NtCreateKey(out: *mut usize, access: u32, attributes: *const ObjectAttributes, title: u32, class: usize, options: u32, disposition: *mut u32) -> i32;
    fn NtSetValueKey(key: usize, name: *const UnicodeString, title: u32, kind: u32, data: *const u8, size: u32) -> i32;
    fn NtQueryValueKey(key: usize, name: *const UnicodeString, class: u32, out: *mut u8, length: u32, result: *mut u32) -> i32;
}

pub const DEVICE: &str = r"\\.\DISPLAY1";
const DEVICE_STRING: &str = "OpOS Display Adapter";
const DEVICE_ID: &str = r"OPOS\DISPLAY";
/// The parts of the device's registry key; the first is always there.
const DEVICE_KEY: [&str; 6] = [r"\Registry\Machine\System", "CurrentControlSet", "Control", "Video", "OpOS", "0000"];
const MONITOR: &str = r"\\.\DISPLAY1\Monitor0";
const MONITOR_STRING: &str = "Generic PnP Monitor";
const MONITOR_ID: &str = r"MONITOR\OPO0001";
const MONITOR_KEY: &str = r"\Registry\Machine\System\CurrentControlSet\Control\Class\{4d36e96e-e325-11ce-bfc1-08002be10318}\0000";
pub const MONITOR_INTERFACE: &str = r"\\?\DISPLAY#OPO0001#0";

const BITS_PER_PIXEL: u32 = 32;

/// `Mode::flags`.
const PREFERRED: u32 = 1;
const CURRENT: u32 = 2;
/// The kernel's: until the program ends (`kernel/src/gui/resize.rs`).
const TEMPORARY: u32 = 4;
/// The size that comes back when the program ends that set the one there is.
const RETURNS: u32 = 8;

// ----------------------------------------------------- the kernel's side ----

/// Runs `f` with a handle to the display, if there is one.
fn with_display<R>(f: impl FnOnce(usize) -> R) -> Option<R> {
    let mut h = 0;
    // SAFETY: a valid out pointer; no information is asked for.
    if unsafe { OpOpenDisplay(&mut h, 0, core::ptr::null_mut(), 0) } < 0 {
        return None;
    }
    let r = f(h);
    // SAFETY: our own handle.
    unsafe { NtClose(h) };
    Some(r)
}

/// The modes the screen offers, the smallest first.
fn modes() -> Vec<Mode> {
    let list = |h: usize| {
        let mut v: Vec<Mode> = Vec::with_capacity(64);
        loop {
            let mut n = 0;
            // SAFETY: room for `capacity` modes.
            let s = unsafe { OpListModes(h, v.as_mut_ptr(), v.capacity() as u32, &mut n) };
            if s == STATUS_TOO_SMALL {
                v.reserve(n as usize + 8);
                continue;
            }
            if s >= 0 {
                // SAFETY: the kernel wrote `n` modes, which fitted.
                unsafe { v.set_len(n as usize) };
            }
            return v;
        }
    };
    let mut v = with_display(list).unwrap_or_default();
    v.sort_by_key(|m| (m.width, m.height, m.refresh_mhz));
    v
}

/// The mode the screen is in.
pub fn current() -> Option<Mode> {
    modes().into_iter().find(|m| m.flags & CURRENT != 0)
}

/// The screen's own mode, or the one it is in if it names none.
pub fn preferred() -> Option<Mode> {
    modes().into_iter().find(|m| m.flags & PREFERRED != 0).or_else(current)
}

/// Whole hertz, as DEVMODE has them (59.94 is 59 there, as on Windows).
fn hertz(m: &Mode) -> u32 {
    m.refresh_mhz / 1000
}

// ------------------------------------------------------------- registry ----

fn unicode(s: &[u16]) -> UnicodeString {
    let n = (s.len() * 2) as u16;
    UnicodeString { length: n, maximum: n, buffer: s.as_ptr() }
}

/// The device's registry key, made if it is not there.
fn device_key() -> Option<usize> {
    const KEY_ALL_ACCESS: u32 = 0xF003F;
    const OBJ_CASE_INSENSITIVE: u32 = 0x40;
    let mut path = Vec::new();
    let mut key = 0;
    for (i, part) in DEVICE_KEY.iter().enumerate() {
        if i > 0 {
            path.push(u16::from(b'\\'));
        }
        path.extend(part.encode_utf16());
        if i == 0 {
            continue;
        }
        let name = unicode(&path);
        let oa = ObjectAttributes { length: size_of::<ObjectAttributes>() as u32, root: 0, name: &name, attributes: OBJ_CASE_INSENSITIVE, security: 0, qos: 0 };
        let (mut h, mut disposition) = (0, 0);
        // SAFETY: pointers to locals.
        if unsafe { NtCreateKey(&mut h, KEY_ALL_ACCESS, &oa, 0, 0, 0, &mut disposition) } < 0 {
            h = 0;
        }
        if key != 0 {
            // SAFETY: our own handle.
            unsafe { NtClose(key) };
        }
        key = h;
        if key == 0 {
            return None;
        }
    }
    Some(key)
}

const STORED: [&str; 4] = ["DefaultSettings.XResolution", "DefaultSettings.YResolution", "DefaultSettings.VRefresh", "DefaultSettings.BitsPerPel"];
const REG_DWORD: u32 = 4;

/// Keeps `m` for the next start.
fn store(m: &Mode) -> bool {
    let Some(key) = device_key() else { return false };
    let values = [m.width, m.height, hertz(m), BITS_PER_PIXEL];
    let ok = STORED.iter().zip(values).all(|(name, v)| {
        let n: Vec<u16> = name.encode_utf16().collect();
        // SAFETY: pointers to locals; four bytes of data.
        unsafe { NtSetValueKey(key, &unicode(&n), 0, REG_DWORD, v.to_le_bytes().as_ptr(), 4) >= 0 }
    });
    // SAFETY: our own handle.
    unsafe { NtClose(key) };
    ok
}

/// The mode kept in the registry, if the screen offers it.
fn stored(modes: &[Mode]) -> Option<Mode> {
    const PARTIAL: u32 = 2; // KeyValuePartialInformation
    let key = device_key()?;
    let size = [STORED[0], STORED[1]].map(|name| {
        let n: Vec<u16> = name.encode_utf16().collect();
        // Title, type, length, data.
        let (mut b, mut len) = ([0u32; 4], 0);
        // SAFETY: 16 bytes of room.
        let s = unsafe { NtQueryValueKey(key, &unicode(&n), PARTIAL, b.as_mut_ptr().cast(), 16, &mut len) };
        if s >= 0 && b[1] == REG_DWORD && b[2] == 4 { b[3] } else { 0 }
    });
    // SAFETY: our own handle.
    unsafe { NtClose(key) };
    modes.iter().find(|m| [m.width, m.height] == size).copied()
}

// -------------------------------------------------------------- DEVMODE ----

const DM_POSITION: u32 = 0x20;
const DM_DISPLAYORIENTATION: u32 = 0x80;
const DM_BITSPERPEL: u32 = 0x4_0000;
const DM_PELSWIDTH: u32 = 0x8_0000;
const DM_PELSHEIGHT: u32 = 0x10_0000;
const DM_DISPLAYFLAGS: u32 = 0x20_0000;
const DM_DISPLAYFREQUENCY: u32 = 0x40_0000;
const DM_DISPLAYFIXEDOUTPUT: u32 = 0x2000_0000;
const LISTED: u32 = DM_DISPLAYORIENTATION | DM_BITSPERPEL | DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFLAGS | DM_DISPLAYFREQUENCY;
const IN_USE: u32 = LISTED | DM_POSITION | DM_DISPLAYFIXEDOUTPUT;
const DM_SPECVERSION: u16 = 0x0401;
const LOGICAL_PIXELS: u16 = 96;
/// The bytes of a driver's own there may be after DEVMODE (as many as the
/// measured driver has; OpOS's say nothing).
const DRIVER_EXTRA: usize = 24;

/// Where DEVMODE's fields are. Its two strings of 32 characters come first
/// and in the middle; everything else has the same size in both kinds.
struct Layout {
    ansi: bool,
    /// Bytes of a string.
    text: usize,
}

impl Layout {
    fn new(ansi: bool) -> Layout {
        Layout { ansi, text: if ansi { 32 } else { 64 } }
    }

    /// dmSize, then dmDriverExtra.
    fn size_at(&self) -> usize {
        self.text + 4
    }

    fn fields_at(&self) -> usize {
        self.text + 8
    }

    fn orientation_at(&self) -> usize {
        self.text + 20
    }

    fn form_at(&self) -> usize {
        self.text + 38
    }

    fn log_pixels_at(&self) -> usize {
        2 * self.text + 38
    }

    /// Bits, width, height, flags and frequency.
    fn mode_at(&self) -> usize {
        2 * self.text + 40
    }

    /// What EnumDisplaySettings writes: up to dmDisplayFrequency.
    fn short(&self) -> usize {
        self.mode_at() + 20
    }

    fn whole(&self) -> usize {
        self.short() + 32
    }

    /// Whether byte `i` is left alone: after a string of `name` characters
    /// and the empty one, and dmLogPixels.
    fn untouched(&self, i: usize, name: usize) -> bool {
        self.ansi && ((name + 1..self.text).contains(&i) || (self.form_at() + 1..self.mode_at()).contains(&i))
    }
}

const ENUM_CURRENT_SETTINGS: u32 = u32::MAX;
const ENUM_REGISTRY_SETTINGS: u32 = u32::MAX - 1;

/// EnumDisplaySettings(Ex) for the device named (None: the first).
///
/// # Safety
/// `out` is null or points at a DEVMODE of the kind `ansi` says.
unsafe fn enum_settings(device: Option<Vec<u16>>, number: u32, out: *mut u8, ex: bool, ansi: bool) -> i32 {
    if out.is_null() {
        return 0;
    }
    let l = Layout::new(ansi);
    let found = if is_device(device.as_deref()) {
        let all = modes();
        let now = || all.iter().find(|m| m.flags & CURRENT != 0).copied();
        match number {
            ENUM_CURRENT_SETTINGS => now(),
            ENUM_REGISTRY_SETTINGS => stored(&all).or_else(|| all.iter().find(|m| m.flags & RETURNS != 0).copied()).or_else(now),
            n => all.get(n as usize).copied(),
        }
    } else {
        None
    };
    // What EnumDisplaySettingsEx may write is as much as they say.
    // SAFETY: dmSize and dmDriverExtra of the caller's structure.
    let sizes = unsafe { out.add(l.size_at()).cast::<[u16; 2]>().read_unaligned() };
    let (size, extra) = if ex { (usize::from(sizes[0]), usize::from(sizes[1]).min(DRIVER_EXTRA)) } else { (l.short(), 0) };
    let mut b = [0u8; 220];
    let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
    put(l.size_at(), &(size as u16).to_le_bytes());
    put(l.size_at() + 2, &(extra as u16).to_le_bytes());
    let Some(m) = found else {
        if !ex {
            // SAFETY: as read above.
            unsafe { out.add(l.size_at()).cast::<[u16; 2]>().write_unaligned([size as u16, 0]) };
        }
        return 0;
    };
    let listed = number < ENUM_REGISTRY_SETTINGS;
    let name = if listed { "cdd" } else { "CDD" };
    for (i, c) in name.bytes().enumerate() {
        put(i * l.text / 32, &[c]);
    }
    put(l.text, &DM_SPECVERSION.to_le_bytes());
    put(l.text + 2, &DM_SPECVERSION.to_le_bytes());
    put(l.fields_at(), &(if listed { LISTED } else { IN_USE }).to_le_bytes());
    if number == ENUM_CURRENT_SETTINGS {
        put(l.log_pixels_at(), &LOGICAL_PIXELS.to_le_bytes());
    }
    for (i, v) in [BITS_PER_PIXEL, m.width, m.height, 0, hertz(&m)].into_iter().enumerate() {
        put(l.mode_at() + 4 * i, &v.to_le_bytes());
    }
    for i in (0..size + extra).filter(|&i| !l.untouched(i, name.len())) {
        let v = if i < size.min(l.whole()) { b[i] } else { 0 };
        // SAFETY: the structure has `size` bytes, and `extra` more after it.
        unsafe { out.add(i).write(v) };
    }
    1
}

/// Whether the name is the one device's; none is.
fn is_device(name: Option<&[u16]>) -> bool {
    name.is_none_or(|n| same(n, DEVICE))
}

fn same(name: &[u16], ascii: &str) -> bool {
    let lower = |c: u16| if (0x41..=0x5A).contains(&c) { c + 32 } else { c };
    name.iter().map(|&c| lower(c)).eq(ascii.bytes().map(|c| lower(c.into())))
}

/// A device's name as a program gives it.
///
/// # Safety
/// `p` is null or points at a terminated string of the kind `ansi` says.
unsafe fn device_name(p: usize, ansi: bool) -> Option<Vec<u16>> {
    // SAFETY: the caller's string.
    (p != 0).then(|| unsafe { if ansi { to_wide(bytes_z(p as *const u8)) } else { wide_z(p as *const u16).to_vec() } })
}

/// # Safety
/// `device` is null or a string, `out` a DEVMODEA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplaySettingsA(device: usize, mode: u32, out: usize) -> i32 {
    // SAFETY: the caller's.
    unsafe { enum_settings(device_name(device, true), mode, out as *mut u8, false, true) }
}

/// # Safety
/// `device` is null or a string, `out` a DEVMODEW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplaySettingsW(device: usize, mode: u32, out: usize) -> i32 {
    // SAFETY: the caller's.
    unsafe { enum_settings(device_name(device, false), mode, out as *mut u8, false, false) }
}

/// # Safety
/// As EnumDisplaySettingsA; `out` has the size its dmSize says.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplaySettingsExA(device: usize, mode: u32, out: usize, _flags: u32) -> i32 {
    // SAFETY: the caller's.
    unsafe { enum_settings(device_name(device, true), mode, out as *mut u8, true, true) }
}

/// # Safety
/// As EnumDisplaySettingsW; `out` has the size its dmSize says.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplaySettingsExW(device: usize, mode: u32, out: usize, _flags: u32) -> i32 {
    // SAFETY: the caller's.
    unsafe { enum_settings(device_name(device, false), mode, out as *mut u8, true, false) }
}

// ------------------------------------------------------------- changing ----

const DISP_CHANGE_SUCCESSFUL: i32 = 0;
const DISP_CHANGE_FAILED: i32 = -1;
const DISP_CHANGE_BADMODE: i32 = -2;
const DISP_CHANGE_NOTUPDATED: i32 = -3;
const DISP_CHANGE_BADFLAGS: i32 = -4;
const DISP_CHANGE_BADPARAM: i32 = -5;

const CDS_UPDATEREGISTRY: u32 = 0x1;
const CDS_TEST: u32 = 0x2;
const CDS_FULLSCREEN: u32 = 0x4;
const CDS_VIDEOPARAMETERS: u32 = 0x20;
const CDS_NORESET: u32 = 0x1000_0000;
/// Those, CDS_GLOBAL, CDS_SET_PRIMARY, the two of unsafe modes, CDS_RESET_EX
/// and CDS_RESET.
const CDS_KNOWN: u32 = 0x7000_033F;

/// The mode a DEVMODE asks for: what it leaves out is as it is now.
///
/// # Safety
/// `p` points at a DEVMODE of the kind `ansi` says.
unsafe fn asked(p: *const u8, ansi: bool, all: &[Mode]) -> Result<Mode, i32> {
    let l = Layout::new(ansi);
    // SAFETY: fields of the caller's structure, `short` bytes of which are
    // there once dmSize says so.
    let (fields, turned, values) = unsafe {
        if usize::from(p.add(l.size_at()).cast::<u16>().read_unaligned()) < l.short() {
            return Err(DISP_CHANGE_BADPARAM);
        }
        let word = |at: usize| p.add(at).cast::<u32>().read_unaligned();
        (word(l.fields_at()), word(l.orientation_at()), p.add(l.mode_at()).cast::<[u32; 5]>().read_unaligned())
    };
    let now = all.iter().find(|m| m.flags & CURRENT != 0).ok_or(DISP_CHANGE_FAILED)?;
    let given = |bit: u32, i: usize| (fields & bit != 0).then_some(values[i]);
    let (w, h) = (given(DM_PELSWIDTH, 1).unwrap_or(now.width), given(DM_PELSHEIGHT, 2).unwrap_or(now.height));
    // 0 and 1 stand for the device's own frequency.
    let hz = given(DM_DISPLAYFREQUENCY, 4).filter(|&f| f > 1);
    if given(DM_BITSPERPEL, 0).is_some_and(|b| b != 0 && b != BITS_PER_PIXEL) {
        return Err(DISP_CHANGE_BADMODE);
    }
    // No screen can be turned.
    if fields & DM_DISPLAYORIENTATION != 0 && turned != 0 {
        return Err(DISP_CHANGE_BADMODE);
    }
    let fits = |m: &&Mode| (m.width, m.height) == (w, h) && hz.is_none_or(|f| f.abs_diff(hertz(m)) <= 1);
    all.iter().find(fits).copied().ok_or(DISP_CHANGE_BADMODE)
}

/// ChangeDisplaySettings(Ex).
///
/// # Safety
/// `mode` is null or points at a DEVMODE of the kind `ansi` says.
unsafe fn change(device: Option<Vec<u16>>, mode: *const u8, window: usize, flags: u32, ansi: bool) -> i32 {
    if flags & !CDS_KNOWN != 0 {
        return DISP_CHANGE_BADFLAGS;
    }
    if !is_device(device.as_deref()) || window != 0 {
        return DISP_CHANGE_BADPARAM;
    }
    // About a screen's television output, which none has: no mode is meant.
    if flags & CDS_VIDEOPARAMETERS != 0 {
        return DISP_CHANGE_FAILED;
    }
    let all = modes();
    let to = if mode.is_null() {
        // Back to the registry's mode, else to the screen's own.
        stored(&all).or_else(|| all.iter().find(|m| m.flags & PREFERRED != 0).copied()).ok_or(DISP_CHANGE_FAILED)
    } else {
        // SAFETY: the caller's structure.
        unsafe { asked(mode, ansi, &all) }
    };
    let mut to = match to {
        Ok(m) => m,
        Err(e) => return e,
    };
    if flags & CDS_TEST != 0 {
        return DISP_CHANGE_SUCCESSFUL;
    }
    let keep = flags & CDS_UPDATEREGISTRY != 0;
    if !(keep && flags & CDS_NORESET != 0) {
        to.flags = if flags & CDS_FULLSCREEN != 0 && !keep { TEMPORARY } else { 0 };
        // SAFETY: a valid mode.
        if with_display(|h| unsafe { OpSetMode(h, &to) }).is_none_or(|s| s < 0) {
            return DISP_CHANGE_FAILED;
        }
        take_sent();
    }
    if keep && !store(&to) { DISP_CHANGE_NOTUPDATED } else { DISP_CHANGE_SUCCESSFUL }
}

/// The caller's own windows get their WM_DISPLAYCHANGE before the call
/// returns.
fn take_sent() {
    const PM_QS_SENDMESSAGE: u32 = 0x40 << 16;
    let mut m = crate::message::Msg::default();
    // SAFETY: a valid out structure; nothing is removed.
    unsafe { crate::message::PeekMessageW(&mut m, 0, 0, 0, PM_QS_SENDMESSAGE) };
}

/// # Safety
/// `mode` is null or a DEVMODEA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChangeDisplaySettingsA(mode: usize, flags: u32) -> i32 {
    // SAFETY: the caller's.
    unsafe { change(None, mode as *const u8, 0, flags, true) }
}

/// # Safety
/// `mode` is null or a DEVMODEW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChangeDisplaySettingsW(mode: usize, flags: u32) -> i32 {
    // SAFETY: the caller's.
    unsafe { change(None, mode as *const u8, 0, flags, false) }
}

/// # Safety
/// `device` is null or a string, `mode` null or a DEVMODEA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChangeDisplaySettingsExA(device: usize, mode: usize, window: usize, flags: u32, _param: usize) -> i32 {
    // SAFETY: the caller's.
    unsafe { change(device_name(device, true), mode as *const u8, window, flags, true) }
}

/// # Safety
/// `device` is null or a string, `mode` null or a DEVMODEW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChangeDisplaySettingsExW(device: usize, mode: usize, window: usize, flags: u32, _param: usize) -> i32 {
    // SAFETY: the caller's.
    unsafe { change(device_name(device, false), mode as *const u8, window, flags, false) }
}

// -------------------------------------------------------------- devices ----

const ATTACHED_AND_PRIMARY: u32 = 5;
const ACTIVE_AND_ATTACHED: u32 = 3;
const EDD_GET_DEVICE_INTERFACE_NAME: u32 = 1;

/// EnumDisplayDevices: the adapter, or the monitor of the adapter named.
///
/// # Safety
/// `out` is null or points at as many bytes as its first field says.
unsafe fn enum_devices(device: Option<Vec<u16>>, number: u32, out: *mut u8, flags: u32, ansi: bool) -> i32 {
    if out.is_null() {
        return 0;
    }
    let key = DEVICE_KEY.join("\\");
    let found = match &device {
        _ if number > 0 => None,
        None => Some((DEVICE, DEVICE_STRING, ATTACHED_AND_PRIMARY, DEVICE_ID, &*key)),
        Some(d) if same(d, DEVICE) => {
            let id = if flags & EDD_GET_DEVICE_INTERFACE_NAME != 0 { MONITOR_INTERFACE } else { MONITOR_ID };
            Some((MONITOR, MONITOR_STRING, ACTIVE_AND_ATTACHED, id, MONITOR_KEY))
        }
        Some(_) => None,
    };
    // SAFETY: DISPLAY_DEVICE begins with its size.
    let cb = unsafe { out.cast::<u32>().read_unaligned() };
    let mut b = [0u8; 840];
    let unit = if ansi { 1 } else { 2 };
    if let Some((name, string, state, id, key)) = found {
        let fits = |end: usize| end <= cb as usize;
        for (at, room, s) in [(4, 32, name), (4 + 32 * unit, 128, string), (8 + 160 * unit, 128, id), (8 + 288 * unit, 128, key)] {
            for (i, c) in s.bytes().enumerate().filter(|_| fits(at + room * unit)) {
                b[at + i * unit] = c;
            }
        }
        if fits(8 + 160 * unit) {
            b[4 + 160 * unit..][..4].copy_from_slice(&state.to_le_bytes());
        }
    }
    b[..4].copy_from_slice(&cb.to_le_bytes());
    for i in 4..cb as usize {
        // SAFETY: the structure has `cb` bytes.
        unsafe { out.add(i).write(b.get(i).copied().unwrap_or(0)) };
    }
    i32::from(found.is_some())
}

/// # Safety
/// `device` is null or a string, `out` a DISPLAY_DEVICEA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplayDevicesA(device: usize, number: u32, out: usize, flags: u32) -> i32 {
    // SAFETY: the caller's.
    unsafe { enum_devices(device_name(device, true), number, out as *mut u8, flags, true) }
}

/// # Safety
/// `device` is null or a string, `out` a DISPLAY_DEVICEW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplayDevicesW(device: usize, number: u32, out: usize, flags: u32) -> i32 {
    // SAFETY: the caller's.
    unsafe { enum_devices(device_name(device, false), number, out as *mut u8, flags, false) }
}

// ------------------------------------------- a screen of another size ----

const WM_DISPLAYCHANGE: u32 = 0x007E;
/// WM_SETTINGCHANGE's wParam when the work area has changed.
pub const SPI_SETWORKAREA: usize = 0x002F;

/// The largest width (low half) and height the screen had while this
/// process had windows; 0: it had none.
static LARGEST: AtomicU64 = AtomicU64::new(0);

fn largest() -> (i32, i32) {
    let v = LARGEST.load(Ordering::Relaxed);
    (v as u32 as i32, (v >> 32) as i32)
}

fn note() {
    let ((w, h), (lw, lh)) = (window::screen(), largest());
    LARGEST.store(w.max(lw) as u64 | (h.max(lh) as u64) << 32, Ordering::Relaxed);
}

/// The process makes a top-level window.
pub fn window_made() {
    if LARGEST.load(Ordering::Relaxed) == 0 {
        note();
    }
}

/// Before the procedure of `hwnd`, of this thread, gets a sent message: if
/// it says that the screen or the work area has changed, the window is put
/// where it belongs now, so that its procedure finds it there.
pub fn before(hwnd: usize, msg: u32, wp: usize) {
    if msg == WM_DISPLAYCHANGE || msg == window::WM_SETTINGCHANGE && wp == SPI_SETWORKAREA {
        crate::minmax::refit(hwnd, largest());
        note();
    }
}
