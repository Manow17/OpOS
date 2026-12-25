//! Controllers in raw input: the HID devices GetRawInputDeviceList names
//! beside the keyboard and the mouse, what GetRawInputDeviceInfo says of
//! them, who asked for their WM_INPUT and what GetRawInputData gives.
//!
//! The calls and their checks are `rawinput.rs`'s, which comes here for
//! everything about controllers:
//!
//! * **Devices.** The kernel's table (`opos-pads`) has them. An Xbox pad is
//!   no HID device; it appears as the gamepad of `opos_hidp::pad`, as in
//!   DirectInput. Handles are even numbers, made from the number the
//!   kernel gives each controller; the kernel's own handles, for mice,
//!   keyboards and their input, are odd.
//! * **Registrations** are the process's, one for each usage. The first one
//!   for controllers starts a thread that waits for controllers to come and
//!   go; each controller has a thread that waits for its reports, for as
//!   long as anybody is registered.
//! * **Delivery.** A report that differs from the last one with its ID
//!   becomes a RAWINPUT, kept here under its handle, and a WM_INPUT is
//!   posted with that handle. (By ID, so that no report of another kind that
//!   follows at once hides a button's release.) The last [`KEPT`] stay, so a program that is behind with
//!   its messages can still read them.
//!
//! A program gets input while its window is in front, or always if it
//! registered as a sink.

use crate::focus;
use crate::message::PostMessageW;
use crate::sys::{ERROR_INVALID_PARAMETER, GetCurrentProcessId, Lock, query};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_hidp::pad;
use opos_hidp::preparsed::{self, Preparsed};
use opos_pads::abi::{self as pads, ANY, PadsNow, SLOTS};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateThread(security: usize, stack: usize, start: usize, parameter: usize, flags: u32, id: usize) -> usize;
    fn CloseHandle(handle: usize) -> i32;
}

const ERROR_INVALID_HANDLE: u32 = 6;

const RIDI_PREPARSEDDATA: u32 = 0x2000_0005;
const RIDI_DEVICENAME: u32 = 0x2000_0007;
const RIDI_DEVICEINFO: u32 = 0x2000_000B;
const RID_HEADER: u32 = 0x1000_0005;

const RIDEV_REMOVE: u32 = 0x1;
const RIDEV_EXCLUDE: u32 = 0x10;
/// RIDEV_EXCLUDE and RIDEV_PAGEONLY, which together are RIDEV_NOLEGACY.
const RIDEV_MODE: u32 = 0x30;
/// RIDEV_INPUTSINK or RIDEV_EXINPUTSINK.
const RIDEV_SINK: u32 = 0x1100;
const RIDEV_DEVNOTIFY: u32 = 0x2000;

const WM_INPUT_DEVICE_CHANGE: u32 = 0x00FE;
const WM_INPUT: u32 = 0x00FF;
const GIDC_ARRIVAL: usize = 1;
const GIDC_REMOVAL: usize = 2;
const RIM_INPUT: usize = 0;
const RIM_INPUTSINK: usize = 1;
const RIM_TYPEHID: u32 = 2;

/// Generic Desktop, and its usages for controllers.
const PAGE_GENERIC: u16 = 0x01;
const JOYSTICK: u16 = 0x04;
const GAMEPAD: u16 = 0x05;

/// GUID_DEVINTERFACE_HID, which ends the devices' names.
const HID_INTERFACE: &str = "{4d1e55b2-f16f-11cf-88cb-001111000030}";

/// The controllers in the first slots are XInput's too.
const XINPUT_USERS: u32 = 4;

/// RAWINPUTHEADER's size, and that of RAWHID before its bytes.
const HEADER: usize = 24;
const RAWHID: usize = 8;

/// How many reports stay readable.
const KEPT: usize = 1024;

// ------------------------------------------------------- controllers ----

/// A controller as raw input shows it.
struct Pad {
    slot: u32,
    about: pads::Pad,
    usage: u16,
    preparsed: Vec<u8>,
    /// The IDs its input reports begin with, 0 for reports without one.
    /// Not those of the interface's other collections (a mouse's).
    ids: Vec<u8>,
    /// Bytes of its longest input report, with the ID's.
    length: usize,
}

impl Pad {
    /// None: no joystick or gamepad, or it is gone already.
    fn open(slot: u32, about: &pads::Pad) -> Option<Pad> {
        let descriptor = if about.kind == pads::HID {
            let mut bytes = vec![0; about.descriptor as usize];
            let n = opos_pads::report(slot, 1, &mut bytes).ok()?;
            opos_hid::parse(&bytes[..n]).ok()?
        } else {
            pad::descriptor()
        };
        let top = descriptor.collections.iter().position(|c| c.parent.is_none() && c.page == PAGE_GENERIC && matches!(c.usage, JOYSTICK | GAMEPAD))?;
        let preparsed = preparsed::build(&descriptor, top);
        let length = usize::from(Preparsed::from_bytes(&preparsed)?.report_bytes(0));
        let outermost = |mut c: usize| {
            while let Some(parent) = descriptor.collections[c].parent {
                c = usize::from(parent);
            }
            c
        };
        let inputs = descriptor.fields.iter().filter(|f| f.kind == opos_hid::Kind::Input && outermost(usize::from(f.collection)) == top);
        let mut ids: Vec<u8> = inputs.map(|f| f.id).collect();
        ids.sort_unstable();
        ids.dedup();
        Some(Pad { slot, about: *about, usage: descriptor.collections[top].usage, preparsed, ids, length })
    }

    fn handle(&self) -> usize {
        2 * self.about.instance as usize
    }

    /// Waits until controllers have come or gone since `now`, or this one
    /// has sent a report.
    fn wait(&self, now: &PadsNow) -> Result<PadsNow, i32> {
        opos_pads::wait(now.serial, self.slot, now.reports, u32::MAX)
    }

    /// What [`wait`](Pad::wait) is to begin with.
    fn now(&self) -> Result<PadsNow, i32> {
        opos_pads::wait(0, self.slot, 0, 0)
    }

    /// The last input report with each of its IDs.
    fn reports(&self) -> Vec<Option<Vec<u8>>> {
        self.ids.iter().map(|&id| self.report(id)).collect()
    }

    /// The last input report with an ID in the form Windows's programs see:
    /// as long as its longest one, and with a 0 in front if it has no IDs.
    /// None: there was none yet.
    fn report(&self, id: u8) -> Option<Vec<u8>> {
        let mut out = vec![0; self.length];
        let body = out.get_mut(usize::from(id == 0)..)?;
        if self.about.kind == pads::HID {
            let mut raw = vec![0; self.about.report as usize];
            let what = if id == 0 { 0 } else { pads::WITH_ID | u32::from(id) };
            let n = opos_pads::report(self.slot, what, &mut raw).ok().filter(|&n| n != 0)?.min(body.len());
            body[..n].copy_from_slice(&raw[..n]);
        } else {
            body.copy_from_slice(&pad::report(&opos_pads::state(self.slot).ok()?));
        }
        Some(out)
    }

    /// RIDI_DEVICENAME: a path in Windows's form, the same whenever this
    /// kind of controller is in this slot. `IG_` in it tells programs that
    /// XInput has the controller as well.
    fn name(&self) -> Vec<u8> {
        let xinput = if self.slot < XINPUT_USERS { format!("&IG_{:02X}", self.slot) } else { Default::default() };
        let name = format!(r"\\?\HID#VID_{:04X}&PID_{:04X}{xinput}#8&{:x}&0&0000#{HID_INTERFACE}", self.about.vendor, self.about.product, self.slot);
        name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
    }

    /// RIDI_DEVICEINFO: RID_DEVICE_INFO.
    fn info(&self) -> Vec<u8> {
        let a = &self.about;
        let usage = u32::from(self.usage) << 16 | u32::from(PAGE_GENERIC);
        [32, RIM_TYPEHID, a.vendor.into(), a.product.into(), a.version.into(), usage, 0, 0].into_iter().flat_map(u32::to_le_bytes).collect()
    }
}

// ------------------------------------------------------------- state ----

/// What the process registered for one usage; usage 0: all of the page.
#[derive(Clone, Copy)]
struct Registration {
    usage: u16,
    flags: u32,
    window: usize,
}

/// The RAWINPUT of a WM_INPUT.
struct Input {
    handle: usize,
    bytes: Vec<u8>,
}

struct State {
    /// The controllers, and the kernel's serial when they were listed.
    pads: Vec<Arc<Pad>>,
    serial: u32,
    /// The handles of the controllers that have a thread.
    read: Vec<usize>,
    /// The thread that waits for controllers was started.
    watched: bool,
    registrations: Vec<Registration>,
    inputs: VecDeque<Input>,
    /// The last input's handle.
    last: usize,
}

/// Held for moments only, and never while calling the kernel.
static STATE: Lock<State> =
    Lock::new(State { pads: Vec::new(), serial: 0, read: Vec::new(), watched: false, registrations: Vec::new(), inputs: VecDeque::new(), last: 0 });

impl State {
    /// The registration that decides about `usage`: its own, else the
    /// page's.
    fn wants(&self, usage: u16) -> Option<Registration> {
        let find = |usage| self.registrations.iter().find(|r| r.usage == usage).copied();
        find(usage).or_else(|| find(0)).filter(|r| r.flags & RIDEV_MODE != RIDEV_EXCLUDE)
    }

    /// Whether `pad`'s thread is still needed; if not, it has none from
    /// now on.
    fn goes_on(&mut self, pad: &Arc<Pad>) -> bool {
        let needed = !self.registrations.is_empty() && self.pads.iter().any(|p| Arc::ptr_eq(p, pad));
        if !needed {
            self.read.retain(|&h| h != pad.handle());
        }
        needed
    }

    /// Keeps a RAWINPUT; its handle.
    fn keep(&mut self, bytes: Vec<u8>) -> usize {
        if self.inputs.len() == KEPT {
            self.inputs.pop_front();
        }
        self.last += 2;
        self.inputs.push_back(Input { handle: self.last, bytes });
        self.last
    }
}

/// Lists the controllers anew and tells who asked to be told what came and
/// went.
fn update() {
    let Ok(list) = opos_pads::list() else { return };
    let is_there = |p: &Pad| list.present >> p.slot & 1 != 0 && list.pads[p.slot as usize].instance == p.about.instance;
    let known: Vec<u32> = STATE.with(|s| s.pads.iter().map(|p| p.about.instance).collect());
    let new: Vec<Arc<Pad>> = (0..SLOTS)
        .filter(|&i| list.present >> i & 1 != 0 && !known.contains(&list.pads[i].instance))
        .filter_map(|i| Pad::open(i as u32, &list.pads[i]).map(Arc::new))
        .collect();
    let changes = STATE.with(|s| {
        // Another thread may have been faster, and with a newer list.
        if (list.serial.wrapping_sub(s.serial) as i32) < 0 {
            return Vec::new();
        }
        s.serial = list.serial;
        let (stay, gone): (Vec<_>, Vec<_>) = core::mem::take(&mut s.pads).into_iter().partition(|p| is_there(p));
        s.pads = stay;
        let mut changes: Vec<_> = gone.into_iter().map(|p| (GIDC_REMOVAL, p)).collect();
        for p in new {
            if !s.pads.iter().any(|q| q.handle() == p.handle()) {
                s.pads.push(p.clone());
                changes.push((GIDC_ARRIVAL, p));
            }
        }
        changes
    });
    if changes.is_empty() {
        return;
    }
    // (The threads first: who hears of a controller may count on it.)
    start_readers();
    for (what, p) in changes {
        let name: Vec<u16> = p.name().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).filter(|&c| c != 0).collect();
        crate::notify::hid_changed(&name, what == GIDC_ARRIVAL);
        if let Some(r) = STATE.with(|s| s.wants(p.usage)).filter(|r| r.flags & RIDEV_DEVNOTIFY != 0) {
            tell(&r, what, p.handle());
        }
    }
}

/// Posts a WM_INPUT_DEVICE_CHANGE.
fn tell(r: &Registration, what: usize, device: usize) {
    if let Some(window) = target(r, in_front()) {
        PostMessageW(window, WM_INPUT_DEVICE_CHANGE, what, device as isize);
    }
}

/// The window in front, if it is this process's.
fn in_front() -> Option<usize> {
    let window = focus::foreground();
    // SAFETY: a plain call.
    query(window).filter(|w| w.process == unsafe { GetCurrentProcessId() }).map(|_| window)
}

/// Where a registration's messages go: its window, or without one the
/// window in front.
fn target(r: &Registration, front: Option<usize>) -> Option<usize> {
    if r.window != 0 { Some(r.window) } else { front }
}

// ----------------------------------------------------------- threads ----

/// Starts a thread at `start`; false: there is none.
fn spawn(start: unsafe extern "system" fn(usize) -> u32, parameter: usize) -> bool {
    // SAFETY: a thread function, and the handle that CreateThread gave.
    unsafe {
        let thread = CreateThread(0, 0, start as *const () as usize, parameter, 0, 0);
        thread != 0 && CloseHandle(thread) != 0
    }
}

/// The thread that waits for controllers to come and go. It lasts as long
/// as the process.
unsafe extern "system" fn watch(_: usize) -> u32 {
    while opos_pads::wait(STATE.with(|s| s.serial), ANY, 0, u32::MAX).is_ok() {
        update();
    }
    0
}

/// Starts the thread that waits for controllers, unless it was started.
fn start_watching(already: bool) {
    if !already && !spawn(watch, 0) {
        STATE.with(|s| s.watched = false);
    }
}

/// Somebody wants to hear of controllers that come and go from now on
/// (RegisterDeviceNotification).
pub fn watch_devices() {
    update();
    start_watching(STATE.with(|s| core::mem::replace(&mut s.watched, true)));
}

/// What a controller's thread begins with: where the controller stood when
/// the thread was started, so that nothing after that is missed.
struct Reader {
    pad: Arc<Pad>,
    now: PadsNow,
    last: Vec<Option<Vec<u8>>>,
}

/// Starts a thread for each controller without one, if anybody is
/// registered.
fn start_readers() {
    let idle: Vec<Arc<Pad>> = STATE.with(|s| {
        if s.registrations.is_empty() {
            return Vec::new();
        }
        let idle: Vec<_> = s.pads.iter().filter(|p| !s.read.contains(&p.handle())).cloned().collect();
        s.read.extend(idle.iter().map(|p| p.handle()));
        idle
    });
    for pad in idle {
        let handle = pad.handle();
        let started = pad.now().is_ok_and(|now| {
            let last = pad.reports();
            let reader = Box::into_raw(Box::new(Reader { pad, now, last }));
            let started = spawn(read, reader as usize);
            if !started {
                // SAFETY: the box from above, which no thread got.
                drop(unsafe { Box::from_raw(reader) });
            }
            started
        });
        if !started {
            STATE.with(|s| s.read.retain(|&h| h != handle));
        }
    }
}

/// A controller's thread: `reader` is a boxed [`Reader`].
unsafe extern "system" fn read(reader: usize) -> u32 {
    // SAFETY: the box is this thread's (`start_readers`).
    let Reader { pad, mut now, mut last } = *unsafe { Box::from_raw(reader as *mut Reader) };
    while let Ok(next) = pad.wait(&now) {
        if next.serial != now.serial {
            update();
        }
        now = next;
        if !STATE.with(|s| s.goes_on(&pad)) {
            return 0;
        }
        let reports = pad.reports();
        for (report, _) in reports.iter().zip(&last).filter(|(new, old)| new != old) {
            if let Some(bytes) = report {
                deliver(&pad, bytes);
            }
        }
        last = reports;
    }
    STATE.with(|s| s.read.retain(|&h| h != pad.handle()));
    0
}

/// Posts a report to the window that wants it.
fn deliver(pad: &Pad, report: &[u8]) {
    let Some(r) = STATE.with(|s| s.wants(pad.usage)) else { return };
    let front = in_front();
    if front.is_none() && r.flags & RIDEV_SINK == 0 {
        return;
    }
    let Some(window) = target(&r, front) else { return };
    let code = if front.is_some() { RIM_INPUT } else { RIM_INPUTSINK };
    let input = STATE.with(|s| s.keep(raw_input(pad.handle(), code, report)));
    PostMessageW(window, WM_INPUT, code, input as isize);
}

/// A RAWINPUT with one report: RAWINPUTHEADER, RAWHID.
fn raw_input(device: usize, code: usize, report: &[u8]) -> Vec<u8> {
    let size = HEADER + RAWHID + report.len();
    let mut out = Vec::with_capacity(size);
    [RIM_TYPEHID, size as u32].iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
    [device, code].iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
    [report.len() as u32, 1].iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
    out.extend_from_slice(report);
    out
}

// --------------------------------------------- what rawinput.rs asks ----

/// Copies what fits of `from`; the bytes needed.
fn copy(from: &[u8], to: &mut [u8]) -> u32 {
    let n = from.len().min(to.len());
    to[..n].copy_from_slice(&from[..n]);
    from.len() as u32
}

/// The controllers' hDevice values.
pub fn devices() -> Vec<usize> {
    update();
    STATE.with(|s| s.pads.iter().map(|p| p.handle()).collect())
}

/// GetRawInputDeviceInfoW's part (`command` RIDI_*) for `device`: writes
/// what fits into `data` and returns the bytes needed, or the error for
/// SetLastError.
pub fn info(device: usize, command: u32, data: &mut [u8]) -> Result<u32, u32> {
    let pad = STATE.with(|s| s.pads.iter().find(|p| p.handle() == device).cloned()).ok_or(ERROR_INVALID_HANDLE)?;
    match command {
        RIDI_DEVICENAME => Ok(copy(&pad.name(), data)),
        RIDI_DEVICEINFO => Ok(copy(&pad.info(), data)),
        RIDI_PREPARSEDDATA => Ok(copy(&pad.preparsed, data)),
        _ => Err(ERROR_INVALID_PARAMETER),
    }
}

/// RegisterRawInputDevices's part: `window` wants (or, by `flags`, no
/// longer wants) the input of the devices of this usage. False: the usage
/// is not a controller's.
pub fn register(page: u16, usage: u16, flags: u32, window: usize) -> bool {
    // Usage 0 comes with RIDEV_PAGEONLY.
    if page != PAGE_GENERIC || !matches!(usage, 0 | JOYSTICK | GAMEPAD) {
        return false;
    }
    if flags & RIDEV_REMOVE != 0 {
        STATE.with(|s| s.registrations.retain(|r| r.usage != usage));
        return true;
    }
    let r = Registration { usage, flags, window };
    // First the controllers there are, then what is new to this window.
    update();
    let (present, watched) = STATE.with(|s| {
        s.registrations.retain(|r| r.usage != usage);
        s.registrations.push(r);
        let present: Vec<usize> = s.pads.iter().filter(|p| p.usage == usage).map(|p| p.handle()).collect();
        (present, core::mem::replace(&mut s.watched, true))
    });
    start_watching(watched);
    start_readers();
    // A window that asks to be told hears of the ones that are there, but
    // not for a whole page (measured).
    if flags & RIDEV_DEVNOTIFY != 0 {
        present.into_iter().for_each(|device| tell(&r, GIDC_ARRIVAL, device));
    }
    true
}

/// GetRawInputData's part (`command` RID_*) for the WM_INPUT handle `raw`:
/// writes what fits into `data` and returns the bytes needed; None: the
/// handle is not a controller's input.
pub fn input(raw: usize, command: u32, data: &mut [u8]) -> Option<u32> {
    STATE.with(|s| {
        let input = s.inputs.iter().find(|i| i.handle == raw)?;
        Some(copy(if command == RID_HEADER { &input.bytes[..HEADER] } else { &input.bytes }, data))
    })
}
