//! Raw input for programs: what a mouse or a keyboard reported, before
//! the cursor's speed, its clip or a layout touched it (WM_INPUT).
//!
//! * **Devices.** The PS/2 keyboard and mouse have fixed handles; a USB
//!   device gets one when its driver starts ([`attach`]) and loses it with
//!   the driver ([`detach`]). Both put an event into the raw input queue,
//!   so that programs hear of them (WM_INPUT_DEVICE_CHANGE) in order with
//!   the device's input.
//! * **Registrations** (RegisterRawInputDevices) belong to a process, one
//!   for each usage. The program in front gets the input of the devices
//!   it registered; others only as sinks (RIDEV_INPUTSINK, or
//!   RIDEV_EXINPUTSINK while the program in front did not register).
//! * **Delivery.** The raw input thread turns each event into the bytes of
//!   Windows's RAWINPUT and queues them with a WM_INPUT, in front of the
//!   key or mouse message of the same event ([`queue::post_raw`]).
//!   GetRawInputData and GetRawInputBuffer read the bytes from there.
//! * **RIDEV_NOLEGACY** keeps key or mouse messages from the windows of
//!   the process that asked for it ([`legacy`]).
//!
//! The rules are Windows 11's, measured (win/tests/c/rawreg.c, rawinput.c).

use super::input;
use super::queue::{self, Queue};
use super::wm::{self, WM, Wm};
use crate::drivers::ps2;
use crate::mm::uaccess::{copy_from_user, copy_to_user};
use crate::ntstatus::*;
use crate::sync::SpinLock;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_winabi::gui::{self as gabi, InputEvent};
use opos_winabi::rawinput::*;
use opos_winabi::user::win32_error;

const ERROR_INVALID_HANDLE: u32 = 6;

// ----------------------------------------------------------- devices ----

/// The PS/2 devices' handles.
pub const PS2_KEYBOARD: u32 = 0x1_0001;
pub const PS2_MOUSE: u32 = 0x1_0003;

/// The USB devices attached now.
static DEVICES: SpinLock<Vec<RawDevice>> = SpinLock::new(Vec::new());
static NEXT: AtomicU32 = AtomicU32::new(0x1_0005);

/// A USB mouse or keyboard came: returns its handle (0 if there is no
/// memory to list it).
pub fn attach(mut d: RawDevice) -> u32 {
    d.handle = NEXT.fetch_add(2, Ordering::Relaxed);
    {
        let mut list = DEVICES.lock();
        if list.try_reserve(1).is_err() {
            return 0;
        }
        list.push(d);
    }
    changed(&d, false);
    d.handle
}

/// The device `handle` went (from any context; 0 is none).
pub fn detach(handle: u32) {
    let gone = {
        let mut list = DEVICES.lock();
        list.iter().position(|d| d.handle == handle).map(|i| list.remove(i))
    };
    if let Some(d) = gone {
        changed(&d, true);
    }
}

fn changed(d: &RawDevice, gone: bool) {
    let flags = if gone { gabi::KEY_BREAK } else { 0 };
    input::push(InputEvent { kind: gabi::INPUT_DEVICE, device: d.bus as u8, flags, code: d.kind as u16, instance: d.handle, ..input::EMPTY });
}

/// The mice and keyboards there are now.
pub fn devices() -> Vec<RawDevice> {
    let mut out = Vec::new();
    let ps2 = RawDevice { bus: u32::from(gabi::DEVICE_PS2), ..RawDevice::default() };
    if ps2::present() {
        out.push(RawDevice { handle: PS2_KEYBOARD, kind: TYPE_KEYBOARD, ..ps2 });
        if let Some(id) = ps2::mouse_id() {
            out.push(RawDevice { handle: PS2_MOUSE, kind: TYPE_MOUSE, buttons: if id == 4 { 5 } else { 3 }, ..ps2 });
        }
    }
    out.extend_from_slice(&DEVICES.lock());
    out
}

fn usage_of(kind: u32) -> u16 {
    if kind == TYPE_MOUSE { USAGE_MOUSE } else { USAGE_KEYBOARD }
}

// ----------------------------------------------------- registrations ----

/// One process's registration of a usage (or, with RIDEV_PAGEONLY, of a
/// whole page).
struct Registration {
    pid: u64,
    r: RawRegistration,
    /// The target window's queue: input still goes there, with the old
    /// handle, when the window is gone (as on Windows).
    queue: Option<Arc<Queue>>,
}

/// What the processes registered.
pub struct Table {
    list: Vec<Registration>,
}

impl Table {
    pub const fn new() -> Table {
        Table { list: Vec::new() }
    }

    /// The registration that decides about `usage` of the generic desktop
    /// page for process `pid`: its own, else the page's.
    fn find(&self, pid: u64, usage: u16) -> Option<&Registration> {
        let mine = || self.list.iter().filter(|x| x.pid == pid && x.r.page == PAGE_GENERIC);
        match mine().find(|x| mode(&x.r) != RIDEV_PAGEONLY && x.r.usage == usage) {
            Some(x) => (mode(&x.r) != RIDEV_EXCLUDE).then_some(x),
            None => mine().find(|x| mode(&x.r) == RIDEV_PAGEONLY),
        }
    }

    /// Registers `r` for process `pid` in place of what it had for the
    /// same usage, or removes that (RIDEV_REMOVE).
    fn set(&mut self, pid: u64, r: RawRegistration, queue: Option<Arc<Queue>>) {
        let at = self.list.iter().position(|x| x.pid == pid && (x.r.page, x.r.usage) == (r.page, r.usage));
        match at {
            Some(i) if r.flags & RIDEV_REMOVE != 0 => {
                self.list.remove(i);
            }
            Some(i) => self.list[i] = Registration { pid, r, queue },
            None if r.flags & RIDEV_REMOVE != 0 => {}
            None => self.list.push(Registration { pid, r, queue }),
        }
    }

    /// The flags process `pid` registered `usage` with (0: it did not).
    fn flags(&self, pid: u64, usage: u16) -> u32 {
        self.find(pid, usage).map_or(0, |x| x.r.flags)
    }

    /// Process `pid` ended.
    pub fn process_gone(&mut self, pid: u64) {
        self.list.retain(|x| x.pid != pid);
    }
}

/// RIDEV_EXCLUDE, RIDEV_PAGEONLY, RIDEV_NOLEGACY (which is both bits) or 0.
fn mode(r: &RawRegistration) -> u32 {
    r.flags & RIDEV_NOLEGACY
}

/// The process whose window is in front.
fn front(m: &Wm) -> Option<u64> {
    m.get(u64::from(m.foreground)).map(|w| w.pid)
}

/// The key and mouse messages RIDEV_NOLEGACY and RIDEV_CAPTUREMOUSE treat
/// differently.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Legacy {
    Key,
    Move,
    Button,
    Wheel,
}

/// Whether the key or mouse message `what` of an event may go to window
/// `h`: not to a process that turned them off, nor, while such a process
/// is in front, a move to any window, or (if it captured the mouse) a
/// click, which would activate another one.
pub fn legacy(m: &Wm, h: u32, what: Legacy) -> bool {
    if m.raw.list.is_empty() {
        return true;
    }
    let usage = if what == Legacy::Key { USAGE_KEYBOARD } else { USAGE_MOUSE };
    let flags = |pid: Option<u64>| pid.map_or(0, |p| m.raw.flags(p, usage));
    let off = |f: u32| f & RIDEV_NOLEGACY == RIDEV_NOLEGACY;
    let to = m.get(u64::from(h)).map(|w| w.pid);
    if off(flags(to)) {
        return false;
    }
    let f = front(m);
    match what {
        Legacy::Move => !off(flags(f)),
        Legacy::Button => f == to || flags(f) & RIDEV_CAPTUREMOUSE == 0,
        Legacy::Key | Legacy::Wheel => true,
    }
}

/// Whether the program in front turned other programs' hot keys off.
pub fn no_hot_keys(m: &Wm) -> bool {
    !m.raw.list.is_empty() && front(m).is_some_and(|f| m.raw.flags(f, USAGE_KEYBOARD) & RIDEV_NOHOTKEYS != 0)
}

// ---------------------------------------------------------- delivery ----

/// The bytes of a RAWINPUT (x64), the header's wParam left 0.
pub type Bytes = [u8; RAW_MAX];

fn header(kind: u32, size: usize, device: u32) -> Bytes {
    let mut b = [0; RAW_MAX];
    b[0..4].copy_from_slice(&kind.to_le_bytes());
    b[4..8].copy_from_slice(&(size as u32).to_le_bytes());
    b[8..12].copy_from_slice(&device.to_le_bytes());
    b
}

/// The device an event came from.
fn device_of(e: &InputEvent) -> u32 {
    match (e.device, e.kind) {
        (gabi::DEVICE_PS2, gabi::INPUT_KEYBOARD) => PS2_KEYBOARD,
        (gabi::DEVICE_PS2, _) => PS2_MOUSE,
        _ => e.instance,
    }
}

/// RI_MOUSE_HWHEEL (the event's own code says MOUSE_WHEEL for both).
const RI_MOUSE_HWHEEL: u16 = 0x0800;
/// RAWMOUSE's MOUSE_MOVE_NOCOALESCE.
const RAW_NOCOALESCE: u16 = 0x08;

/// The RAWINPUT of a mouse event.
pub fn mouse_bytes(e: &InputEvent) -> Bytes {
    let mut b = header(TYPE_MOUSE, RAW_MOUSE, device_of(e));
    let mut flags = e.flags & (gabi::MOUSE_MOVE_ABSOLUTE | gabi::MOUSE_VIRTUAL_DESKTOP);
    if e.flags & gabi::MOUSE_NOCOALESCE != 0 {
        flags |= RAW_NOCOALESCE;
    }
    let mut code = e.code;
    if e.flags & gabi::MOUSE_HWHEEL != 0 && code & gabi::MOUSE_WHEEL != 0 {
        code = (code & !gabi::MOUSE_WHEEL) | RI_MOUSE_HWHEEL;
    }
    b[24..26].copy_from_slice(&flags.to_le_bytes());
    b[28..30].copy_from_slice(&code.to_le_bytes());
    b[30..32].copy_from_slice(&e.wheel.to_le_bytes());
    b[36..40].copy_from_slice(&e.x.to_le_bytes());
    b[40..44].copy_from_slice(&e.y.to_le_bytes());
    b[44..48].copy_from_slice(&e.extra.to_le_bytes());
    b
}

/// The RAWINPUT of a key event whose virtual key is `vk` and whose
/// message is `msg`.
pub fn key_bytes(e: &InputEvent, vk: u8, msg: u32) -> Bytes {
    let mut b = header(TYPE_KEYBOARD, RAW_KEYBOARD, device_of(e));
    let mut flags = e.flags & (gabi::KEY_BREAK | gabi::KEY_E0 | gabi::KEY_E1);
    if e.code >> 8 != 0 {
        flags &= !gabi::KEY_E0; // SendInput's scan code had the prefix, not its flags
    }
    b[24..26].copy_from_slice(&(e.code & 0xFF).to_le_bytes());
    b[26..28].copy_from_slice(&flags.to_le_bytes());
    b[30..32].copy_from_slice(&u16::from(vk).to_le_bytes());
    b[32..36].copy_from_slice(&msg.to_le_bytes());
    b[36..40].copy_from_slice(&e.extra.to_le_bytes());
    b
}

/// Whether anybody registered anything (events cost nothing otherwise).
pub fn wanted(m: &Wm) -> bool {
    !m.raw.list.is_empty()
}

/// Gives an event of `usage` to the processes that registered for it.
pub fn deliver(m: &Wm, usage: u16, bytes: &Bytes, time: u32) {
    let front = front(m);
    let front_has = front.is_some_and(|f| m.raw.find(f, usage).is_some());
    for (i, x) in m.raw.list.iter().enumerate() {
        // Each process once, for the registration that decides.
        if m.raw.list[..i].iter().any(|y| y.pid == x.pid) {
            continue;
        }
        let Some(x) = m.raw.find(x.pid, usage) else { continue };
        let r = &x.r;
        let in_front = front == Some(x.pid);
        if !in_front && r.flags & RIDEV_INPUTSINK == 0 && (r.flags & RIDEV_EXINPUTSINK == 0 || front_has) {
            continue;
        }
        let Some((q, h)) = target(m, x) else { continue };
        let code = if in_front { RIM_INPUT } else { RIM_INPUTSINK };
        queue::post_raw(&q, h, code, bytes, (m.input.x, m.input.y), time);
    }
}

/// Where a registration's input goes: its window, else the focus window
/// of the thread in front, or its active one.
fn target(m: &Wm, x: &Registration) -> Option<(Arc<Queue>, u32)> {
    if let Some(q) = &x.queue {
        return Some((q.clone(), x.r.target as u32));
    }
    let ui = m.thread_ui(m.fg_thread);
    let h = if ui.focus != 0 { ui.focus } else { ui.active };
    m.get(u64::from(h)).map(|w| (w.queue.clone(), h))
}

/// A device came or went: tells the windows that asked (RIDEV_DEVNOTIFY).
pub fn device_changed(m: &Wm, e: &InputEvent) {
    let gone = e.flags & gabi::KEY_BREAK != 0;
    let usage = usage_of(u32::from(e.code));
    for x in &m.raw.list {
        let decides = m.raw.find(x.pid, usage).is_some_and(|y| core::ptr::eq(x, y));
        if decides && x.r.flags & RIDEV_DEVNOTIFY != 0 {
            notify(m, &x.r, e.instance, gone);
        }
    }
}

fn notify(m: &Wm, r: &RawRegistration, device: u32, gone: bool) {
    if let Some(w) = m.get(r.target) {
        let what = if gone { GIDC_REMOVAL } else { GIDC_ARRIVAL };
        queue::post_device_change(&w.queue, w.hwnd, what, device);
    }
}

/// The flags process `pid` has registered `usage` with (self-tests wait
/// for a program's registration).
pub fn registered(pid: u64, usage: u16) -> Option<u32> {
    WM.lock().raw.find(pid, usage).map(|x| x.r.flags)
}

// ------------------------------------------------------ system calls ----

/// Most registrations one call takes, and a process has.
const MAX_REGISTRATIONS: usize = 256;

fn read_registration(at: u64) -> Result<RawRegistration, NtStatus> {
    let mut b = [0u8; size_of::<RawRegistration>()];
    copy_from_user(&mut b, at)?;
    let u16_at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let flags = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    let target = u64::from_le_bytes([b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]]);
    Ok(RawRegistration { page: u16_at(0), usage: u16_at(2), flags, target })
}

/// Copies up to `room` of `list` to user address `to`; how many there are.
fn write_list<T: Copy>(to: u64, room: u64, list: &[T]) -> Result<u64, NtStatus> {
    let n = list.len().min(room as usize);
    // SAFETY: repr(C) structures without padding, viewed as bytes.
    let bytes = unsafe { core::slice::from_raw_parts(list.as_ptr().cast::<u8>(), n * size_of::<T>()) };
    if n > 0 {
        copy_to_user(to, bytes)?;
    }
    Ok(list.len() as u64)
}

/// RegisterRawInputDevices: all of them, or none if one names a window
/// that is not the process's (ERROR_INVALID_PARAMETER, whatever is wrong
/// with it).
fn register(pid: u64, at: u64, count: u64) -> Result<u64, NtStatus> {
    if count > MAX_REGISTRATIONS as u64 {
        return Err(INVALID_PARAMETER);
    }
    let mut new = Vec::new();
    new.try_reserve_exact(count as usize).map_err(|_| NO_MEMORY)?;
    for i in 0..count {
        new.push(read_registration(at + i * size_of::<RawRegistration>() as u64)?);
    }
    let present = devices();
    let mut m = WM.lock();
    let mut queues = Vec::new();
    queues.try_reserve_exact(new.len()).map_err(|_| NO_MEMORY)?;
    for r in &mut new {
        queues.push(match r.target {
            0 => None,
            h => {
                let w = m.get(h).filter(|w| w.pid == pid).ok_or(win32_error(wm::ERROR_INVALID_PARAMETER))?;
                r.target = u64::from(w.hwnd);
                Some(w.queue.clone())
            }
        });
    }
    let had = m.raw.list.iter().filter(|x| x.pid == pid).count();
    if had + new.len() > MAX_REGISTRATIONS {
        return Err(NO_MEMORY);
    }
    m.raw.list.try_reserve(new.len()).map_err(|_| NO_MEMORY)?;
    for (r, queue) in new.into_iter().zip(queues) {
        m.raw.set(pid, r, queue);
        // The devices already there are told of at once.
        if r.flags & (RIDEV_DEVNOTIFY | RIDEV_REMOVE) == RIDEV_DEVNOTIFY {
            for d in &present {
                if r.page == PAGE_GENERIC && (mode(&r) == RIDEV_PAGEONLY || r.usage == usage_of(d.kind)) {
                    notify(&m, &r, d.handle, false);
                }
            }
        }
    }
    Ok(1)
}

/// The `IN_RAW_*` operations of NtUserInput.
pub fn call(op: u32, a: u64, b: u64) -> Result<u64, NtStatus> {
    let q = queue::current()?;
    match op {
        IN_RAW_REGISTER => register(q.pid, a, b),
        IN_RAW_REGISTERED => {
            let mut list: Vec<RawRegistration> = WM.lock().raw.list.iter().filter(|x| x.pid == q.pid).map(|x| x.r).collect();
            list.sort_unstable_by_key(|r| (r.page, r.usage));
            write_list(a, b, &list)
        }
        IN_RAW_DEVICES => write_list(a, b, &devices()),
        IN_RAW_DATA => {
            let (bytes, size) = queue::raw_data(&q, a).ok_or(win32_error(ERROR_INVALID_HANDLE))?;
            copy_to_user(b, &bytes[..size])?;
            Ok(size as u64)
        }
        IN_RAW_BUFFER if a == 0 => Ok(queue::raw_first(&q) as u64),
        IN_RAW_BUFFER => {
            let (bytes, count) = queue::raw_take(&q, b as usize)?;
            copy_to_user(a, &bytes)?;
            Ok(count as u64)
        }
        _ => Err(INVALID_PARAMETER),
    }
}
