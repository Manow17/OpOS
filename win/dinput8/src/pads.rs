//! Controllers as DirectInput devices, over the kernel's table of them
//! (`opos-pads`).
//!
//! A controller that is no HID device (an Xbox pad) appears as the gamepad
//! that `opos_hidp::pad` describes, as it does in raw input. While a device
//! is acquired and its program wants to be told of changes, a thread waits
//! for reports; a device that is only asked needs none.

use crate::abi::*;
use crate::device::Shared;
use crate::source::{Caps, Hid, Instance, Motors, Source};
use crate::sync::{Guard, Lock};
use crate::sys;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec;
use alloc::vec::Vec;
use opos_com::{Guid, guid};
use opos_dinput::object::Object;
use opos_dinput::pad::Pad;
use opos_pads::abi::{self as pads, ANY, CAN_RUMBLE, PadState, SLOTS};

/// The product GUID of a HID device, whose first number is the product and
/// the vendor: "PIDVID" at the end.
const PIDVID: Guid = guid("00000000-0000-0000-0000-504944564944");
/// Instance GUIDs: the same first number, then the slot. A program that
/// keeps one finds the controller again when it is plugged in there again.
const OPOS_PAD: Guid = guid("00000000-0000-4F53-8F70-4F5350414400");
/// OpOS's rumble as a force feedback driver.
const FF_DRIVER: Guid = guid("0F0552B1-7C1E-4D2F-9A44-4F534646524D");

const DIDC_EMULATED: u32 = 0x4;
const DIDC_FFATTACK: u32 = 0x200;
const DIDC_FFFADE: u32 = 0x400;
const DIDC_STARTDELAY: u32 = 0x8000;

/// How long the thread waits at most before it sees that its turn is over or
/// the window has gone to the back (ms).
const WAIT: u32 = 100;

/// The controllers there are now, by their slots.
pub fn enumerate() -> Vec<Arc<dyn Source>> {
    let Ok(list) = opos_pads::list() else { return Vec::new() };
    let open = |slot: usize| Controller::open(slot as u32, &list.pads[slot], list.serial);
    (0..SLOTS).filter(|slot| list.present & 1 << slot != 0).filter_map(open).map(|c| Arc::new(c) as Arc<dyn Source>).collect()
}

struct Controller(Arc<Slot>);

/// What the controller and its thread share.
struct Slot {
    slot: u32,
    about: pads::Pad,
    /// The IDs of its input reports, 0 for reports without one; empty for a
    /// controller without a report descriptor.
    ids: Vec<u8>,
    instance: Instance,
    pad: Pad,
    session: Lock<Session>,
}

struct Session {
    /// The controller in the slot that this one is.
    instance: u32,
    /// The table's serial when it was last seen there.
    serial: u32,
    /// How many reports had come when `values` were read.
    reports: u32,
    values: Vec<i32>,
    /// The device that the thread feeds.
    watched: Option<Weak<Shared>>,
    /// Counts `acquire` and `release`: a thread ends when it is not its own
    /// turn any more.
    turn: u32,
}

impl Controller {
    /// None: no joystick or gamepad (or gone already).
    fn open(slot: u32, about: &pads::Pad, serial: u32) -> Option<Controller> {
        let mut ids = Vec::new();
        let descriptor = if about.descriptor != 0 {
            let mut bytes = vec![0; about.descriptor as usize];
            let n = opos_pads::report(slot, 1, &mut bytes).ok()?;
            let descriptor = opos_hid::parse(&bytes[..n]).ok()?;
            ids.extend(descriptor.fields.iter().filter(|f| f.kind == opos_hid::Kind::Input).map(|f| f.id));
            ids.sort_unstable();
            ids.dedup();
            descriptor
        } else {
            opos_hidp::pad::descriptor()
        };
        let rumbles = about.flags & CAN_RUMBLE != 0;
        let pad = Pad::new(descriptor, rumbles)?;
        let end = about.name.iter().position(|&c| c == 0).unwrap_or(about.name.len());
        let name = if end == 0 { "Controller".into() } else { String::from_utf16_lossy(&about.name[..end]) };
        let product = u32::from(about.product) << 16 | u32::from(about.vendor);
        let instance = Instance {
            instance: Guid { a: product, b: slot as u16 + 1, ..OPOS_PAD },
            product: Guid { a: product, ..PIDVID },
            dev_type: pad.dev_type,
            instance_name: name.clone(),
            product_name: name,
            ff_driver: if rumbles { FF_DRIVER } else { NO_GUID },
            usage_page: 1,
            usage: pad.usage,
        };
        let session = Session { instance: about.instance, serial, reports: 0, values: pad.rest(), watched: None, turn: 0 };
        Some(Controller(Arc::new(Slot { slot, about: *about, ids, instance, pad, session: Lock::new(session) })))
    }
}

impl Slot {
    /// Whether the session's controller is still in its slot.
    fn there(&self, session: &mut Session) -> bool {
        // (Without a time to wait it only tells the serial.)
        match opos_pads::wait(session.serial, ANY, 0, 0) {
            Ok(now) if now.serial == session.serial => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
        let Ok(list) = opos_pads::list() else { return false };
        let there = list.present & 1 << self.slot != 0 && list.pads[self.slot as usize].instance == session.instance;
        if there {
            session.serial = list.serial;
        }
        there
    }

    /// Takes in the last report, of each ID: the tick count (ms) the newest
    /// dates from. With `motion` the relative axes move by what a new one
    /// says. (Only the last report is there to be read: the motion of one
    /// that another followed at once is lost.)
    fn sample(&self, session: &mut Session, motion: bool) -> Result<u32, i32> {
        if !self.there(session) {
            return Err(DIERR_INPUTLOST);
        }
        let now = || opos_pads::state(self.slot).map_err(|_| DIERR_INPUTLOST);
        let mut state: PadState = now()?;
        if motion && self.pad.moves() && state.reports != session.reports {
            let mut newest = vec![0; self.about.report as usize];
            loop {
                let n = opos_pads::report(self.slot, 0, &mut newest).map_err(|_| DIERR_INPUTLOST)?;
                // Is it the one that `state` counted last?
                let after = now()?;
                if after.reports == state.reports {
                    self.pad.moved(&newest[..n], &mut session.values);
                    break;
                }
                state = after;
            }
        }
        if self.ids.is_empty() {
            self.pad.read(&opos_hidp::pad::report(&state), &mut session.values);
        }
        let mut report = vec![0; self.about.report as usize];
        for &id in &self.ids {
            let what = if id == 0 { 0 } else { pads::WITH_ID | u32::from(id) };
            let n = opos_pads::report(self.slot, what, &mut report).map_err(|_| DIERR_INPUTLOST)?;
            self.pad.read(&report[..n], &mut session.values);
        }
        session.reports = state.reports;
        // Both count from the same moment.
        Ok((state.time / 10_000) as u32)
    }

    /// The thread: feeds `device` with every new report until its turn is
    /// over, its window is not in front any more or the controller is gone.
    fn watch(&self, device: &Arc<Shared>, turn: u32) {
        loop {
            // (Lost, it is not this thread's turn any more.)
            device.check_front();
            let (serial, reports) = {
                let mut session = self.session.lock();
                if session.turn != turn {
                    return;
                }
                match self.sample(&mut session, true) {
                    // Under the lock, so that no older report comes after a
                    // newer one that `read` fed.
                    Ok(time) => device.feed(time, &session.values),
                    Err(_) => break,
                }
                (session.serial, session.reports)
            };
            // Whatever ends the wait, the next look finds out.
            let _ = opos_pads::wait(serial, self.slot, reports, WAIT);
        }
        device.lost();
    }

    fn session(&self) -> Guard<'_, Session> {
        self.session.lock()
    }
}

impl Source for Controller {
    fn instance(&self) -> &Instance {
        &self.0.instance
    }

    fn caps(&self) -> Caps {
        let version = u32::from(self.0.about.version);
        let caps = Caps { flags: DIDC_EMULATED, firmware: version, hardware: version, ..Caps::default() };
        if self.0.about.flags & CAN_RUMBLE == 0 {
            return caps;
        }
        let period = crate::effect::PERIOD_MS * 1000;
        let flags = caps.flags | DIDC_FORCEFEEDBACK | DIDC_FFATTACK | DIDC_FFFADE | DIDC_STARTDELAY;
        Caps { flags, ff_sample_period: period, ff_min_time: period, ff_driver: 1, ..caps }
    }

    fn objects(&self) -> &[Object] {
        &self.0.pad.objects
    }

    fn attached(&self) -> bool {
        self.0.there(&mut self.0.session())
    }

    /// The controller may have been unplugged and plugged in again: any of
    /// its kind in the slot is taken for it.
    fn acquire(&self, device: &Arc<Shared>, watch: bool) -> Result<Option<Vec<i32>>, i32> {
        let slot = &self.0;
        let list = opos_pads::list().map_err(|_| DIERR_UNPLUGGED)?;
        let now = &list.pads[slot.slot as usize];
        if list.present & 1 << slot.slot == 0 || (now.vendor, now.product) != (slot.about.vendor, slot.about.product) {
            return Err(DIERR_UNPLUGGED);
        }
        let (turn, values) = {
            let mut session = slot.session();
            if session.instance != now.instance {
                session.values = slot.pad.rest();
            }
            (session.instance, session.serial) = (now.instance, list.serial);
            // (What moved while nobody had it does not count.)
            slot.sample(&mut session, false)?;
            session.turn += 1;
            session.watched = watch.then(|| Arc::downgrade(device));
            (session.turn, session.values.clone())
        };
        if !watch {
            return Ok(Some(values));
        }
        let watcher = Box::into_raw(Box::new(Watcher { slot: slot.clone(), device: device.clone(), turn }));
        if sys::thread(run, watcher as usize) {
            return Ok(Some(values));
        }
        // SAFETY: no thread has it: ours again.
        drop(unsafe { Box::from_raw(watcher) });
        self.release(device);
        Err(E_FAIL)
    }

    fn release(&self, _device: &Arc<Shared>) {
        let mut session = self.0.session();
        session.turn += 1;
        session.watched = None;
    }

    /// With a thread the values go the thread's way, in order with its own.
    fn read(&self) -> Option<Result<(u32, Vec<i32>), i32>> {
        let mut session = self.0.session();
        let time = match self.0.sample(&mut session, true) {
            Ok(time) => time,
            Err(e) => return Some(Err(e)),
        };
        if let Some(device) = session.watched.as_ref().and_then(Weak::upgrade) {
            device.feed(time, &session.values);
            // (`ready` holds the device too: this is not its last reference.)
            return None;
        }
        Some(Ok((time, session.values.clone())))
    }

    fn hid(&self) -> Option<Hid> {
        let pads::Pad { vendor, product, .. } = self.0.about;
        // Raw input's name for it (user32's rawhid.rs), in small letters as
        // Windows gives it here. Programs that use XInput too look for "IG_"
        // to leave out the controllers that XInput has, as Microsoft tells
        // them to: those in its four slots.
        let slot = self.0.slot;
        let xinput = if slot < 4 { format!("&ig_{slot:02x}") } else { String::new() };
        let path = format!(r"\\?\hid#vid_{vendor:04x}&pid_{product:04x}{xinput}#8&{slot:x}&0&0000#{{4d1e55b2-f16f-11cf-88cb-001111000030}}");
        Some(Hid { vendor, product, path, number: self.0.slot })
    }

    fn motors(&self) -> Option<Arc<dyn Motors>> {
        (self.0.about.flags & CAN_RUMBLE != 0).then(|| self.0.clone() as Arc<dyn Motors>)
    }
}

impl Motors for Slot {
    fn rumble(&self, low: u16, high: u16) {
        // Not another controller that has come into the slot.
        if self.there(&mut self.session()) {
            // One that has just been pulled out does not turn any more.
            let _ = opos_pads::rumble(self.slot, low, high);
        }
    }
}

/// What a thread is given.
struct Watcher {
    slot: Arc<Slot>,
    device: Arc<Shared>,
    turn: u32,
}

unsafe extern "system" fn run(watcher: usize) -> u32 {
    {
        // SAFETY: the box `acquire` made for this thread.
        let w = unsafe { Box::from_raw(watcher as *mut Watcher) };
        w.slot.watch(&w.device, w.turn);
    }
    sys::end_thread()
}
