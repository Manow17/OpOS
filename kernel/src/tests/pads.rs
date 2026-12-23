//! Self-tests of the controllers' table and of the USB gamepads the
//! harness plays (`xtask/src/usbpeer`, where the injection specs and the
//! questions are listed). Every test unplugs what it plugged in.

use super::{TestResult, Tests};
use crate::arch::cpu;
use crate::drivers::usb::{self, Role, UsbError, xhci};
use crate::ntstatus::*;
use crate::sync::SpinLock;
use crate::{gui, pads, sched, time};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use alloc::{format, vec};
use core::sync::atomic::Ordering;
use opos_winabi::gui as gabi;
use opos_winabi::pads::{self as abi, ANY};
use opos_winabi::plain::Plain;
use opos_winabi::rawinput::TYPE_MOUSE;

pub const TESTS: Tests = &[
    ("injected_pads_are_read_back", injected_pads_are_read_back),
    ("pads_keep_each_reports_bytes", pads_keep_each_reports_bytes),
    ("pads_stop_with_their_handle", pads_stop_with_their_handle),
    ("usb_pads_report_every_control", || with_pads(usb_pads_report_every_control)),
    ("usb_pads_fill_the_slots", || with_pads(usb_pads_fill_the_slots)),
    ("usb_pad_gets_a_wireless_ones_slot", || with_pads(usb_pad_gets_a_wireless_ones_slot)),
    ("usb_pad_beside_a_keyboard", || with_pads(usb_pad_beside_a_keyboard)),
    ("usb_pad_beside_a_mouse", || with_pads(usb_pad_beside_a_mouse)),
    ("usb_pad_unplugged_in_a_report", || with_pads(usb_pad_unplugged_in_a_report)),
    ("usb_pad_pipes_recover", || with_pads(usb_pad_pipes_recover)),
    ("usb_pad_rumble", || with_pads(usb_pad_rumble)),
    ("usb_pad_out_pipe_queues", || with_pads(usb_pad_out_pipe_queues)),
    ("usb_pad_latency", || with_pads(usb_pad_latency)),
];

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(format!("check failed: {}", stringify!($cond)));
        }
    };
    ($cond:expr, $($arg:tt)*) => {
        if !$cond {
            return Err(format!($($arg)*));
        }
    };
}

fn call<I: Plain, O: Plain>(h: &pads::Handle, code: u32, inp: &I) -> Result<O, NtStatus> {
    let mut o = O::zeroed();
    pads::ioctl(h, code, inp.as_bytes(), o.as_bytes_mut()).map(|_| o)
}

fn list(h: &pads::Handle) -> Result<abi::Pads, NtStatus> {
    let mut v = abi::Pads::zeroed();
    pads::ioctl(h, abi::LIST, &[], v.as_bytes_mut()).map(|_| v)
}

fn inject(h: &pads::Handle, slot: u32, what: u32, buttons: u16) -> Result<(), NtStatus> {
    let state = abi::PadState { buttons, left_x: -32768, ..abi::PadState::zeroed() };
    pads::ioctl(h, abi::INJECT, abi::Inject { slot, what, state }.as_bytes(), &mut []).map(|_| ())
}

/// A program as a controller: attached, read back exactly, its
/// packets counting changes and its reports all, a waiter woken by one, and gone with its handle.
fn injected_pads_are_read_back() -> TestResult {
    let nt = |e: NtStatus| format!("{} ({:#x})", name(e), e as u32);
    let (reader, writer) = (pads::open(), pads::open());
    let before = list(&reader).map_err(nt)?;
    inject(&writer, ANY, 1, 0x1000).map_err(nt)?;
    let after = list(&reader).map_err(nt)?;
    let slot = (after.present & !before.present).trailing_zeros();
    check!((slot as usize) < abi::SLOTS && after.serial != before.serial);
    let pad = &after.pads[slot as usize];
    check!(pad.kind == abi::INJECTED && pad.instance != 0 && pad.flags == abi::CAN_RUMBLE && pad.report == 12);

    let first: abi::PadState = call(&reader, abi::STATE, &slot).map_err(nt)?;
    check!(first.buttons == 0x1000 && first.left_x == -32768 && first.time != 0 && first.instance == pad.instance);
    inject(&writer, slot, 0, 0x1000).map_err(nt)?;
    let same: abi::PadState = call(&reader, abi::STATE, &slot).map_err(nt)?;
    check!(same.packet == first.packet && same.reports == first.reports + 1 && same.time >= first.time);
    let mut raw = [0u8; 12];
    let n = pads::ioctl(&reader, abi::REPORT, abi::ReportRequest { slot, what: 0 }.as_bytes(), &mut raw).map_err(nt)?;
    check!(n == 12 && raw[..2] == 0x1000u16.to_le_bytes() && raw[4..6] == (-32768i16).to_le_bytes());

    // A waiter: its time runs out, then a report wakes it early.
    let wait = |timeout| call::<_, abi::PadsNow>(&reader, abi::WAIT, &abi::WaitPads { serial: after.serial, slot, reports: same.reports, timeout });
    let start = time::now_us();
    check!(wait(20).map_err(nt)?.reports == same.reports && time::now_us() - start >= 20_000);
    let other = writer.clone();
    let t = sched::spawn("pad", move || {
        sched::sleep_ms(20);
        let _ = inject(&other, slot, 0, 0x1000);
    });
    let now = wait(10_000).map_err(nt)?;
    t.join();
    check!(now.reports == same.reports + 1 && now.serial == after.serial);

    // What is refused.
    check!(call::<_, abi::PadState>(&reader, abi::STATE, &8u32).err() == Some(INVALID_PARAMETER));
    check!(call::<_, abi::PadState>(&reader, abi::STATE, &0u64).err() == Some(INFO_LENGTH_MISMATCH));
    check!(pads::ioctl(&reader, abi::REPORT, abi::ReportRequest { slot, what: 0 }.as_bytes(), &mut raw[..11]) == Err(BUFFER_TOO_SMALL));
    check!(pads::ioctl(&reader, 0x8001_0007, &[], &mut []) == Err(INVALID_DEVICE_REQUEST));
    check!(pads::ioctl(&reader, abi::REPORT, abi::ReportRequest { slot, what: abi::WITH_ID | 1 }.as_bytes(), &mut raw) == Err(INVALID_PARAMETER));
    check!(inject(&writer, slot, 1, 0) == Err(INVALID_DEVICE_STATE));

    // Closing the handle that attached it unplugs it.
    drop(writer);
    check!(list(&reader).map_err(nt)?.present == before.present);
    check!(call::<_, abi::PadState>(&reader, abi::STATE, &slot).err() == Some(DEVICE_NOT_CONNECTED));
    Ok(())
}

/// A controller of the test's own, unplugged when dropped.
struct Plugged(u32);

impl Plugged {
    fn new(descriptor: &[u8], motors: Option<Arc<dyn pads::Motors>>) -> Result<Self, &'static str> {
        let pad = abi::Pad { kind: abi::HID, flags: abi::CAN_RUMBLE, report: 4, ..abi::Pad::zeroed() };
        pads::attach(&pad, descriptor, motors).map(Self).ok_or("no free slot")
    }
}

impl Drop for Plugged {
    fn drop(&mut self) {
        pads::detach(self.0);
    }
}

/// A controller with two report IDs: each one's last report is kept.
fn pads_keep_each_reports_bytes() -> TestResult {
    // Report IDs 1 and 7, a long item and an item with 0x85 as its data.
    const DESCRIPTOR: &[u8] = &[0x05, 0x01, 0x85, 0x01, 0xFE, 0x02, 0x10, 0x85, 0x09, 0x26, 0x85, 0x0A, 0x85, 0x07];
    let h = pads::open();
    let pad = Plugged::new(DESCRIPTOR, None)?;
    let read = |what: u32| {
        let mut b = [0u8; 64];
        pads::ioctl(&h, abi::REPORT, abi::ReportRequest { slot: pad.0, what }.as_bytes(), &mut b).map(|n| b[..n].to_vec())
    };
    check!(read(0) == Ok(Vec::new()) && read(1).as_deref() == Ok(DESCRIPTOR) && read(abi::WITH_ID | 7) == Ok(Vec::new()));
    for raw in [&[1u8, 0x11][..], &[7, 0x22, 0x33], &[1, 0x44, 0x55, 0x66, 0x77], &[7, 0x88]] {
        pads::report(pad.0, abi::PadState::zeroed(), raw);
        check!(read(0).as_deref() == Ok(&raw[..raw.len().min(4)]));
    }
    check!(read(abi::WITH_ID | 1).as_deref() == Ok(&[1, 0x44, 0x55, 0x66][..]) && read(abi::WITH_ID | 7).as_deref() == Ok(&[7, 0x88][..]));
    for what in [2, abi::WITH_ID, abi::WITH_ID | 9, abi::WITH_ID | 10, 0x200 | 1, u32::MAX] {
        check!(read(what) == Err(INVALID_PARAMETER));
    }
    // An ID the descriptor lacks counts, but has no bytes.
    pads::report(pad.0, abi::PadState::zeroed(), &[9, 9]);
    let state: abi::PadState = call(&h, abi::STATE, &pad.0).map_err(name)?;
    check!(state.reports == 5 && state.packet == 0 && read(0).as_deref() == Ok(&[7, 0x88][..]));
    Ok(())
}

/// The motors stop when the handle that last set them closes, not when
/// another does; CANCEL ends a handle's waits, now and later, and no other's.
fn pads_stop_with_their_handle() -> TestResult {
    struct Heard(SpinLock<Vec<(u16, u16)>>);
    impl pads::Motors for Heard {
        fn rumble(&self, low: u16, high: u16) {
            self.0.lock().push((low, high));
        }
    }
    let heard = Arc::new(Heard(SpinLock::new(Vec::with_capacity(8))));
    let pad = Plugged::new(&[], Some(heard.clone()))?;
    let slot = pad.0;
    let (first, second) = (pads::open(), pads::open());
    let rumble = |h: &pads::Handle, low, high| pads::ioctl(h, abi::RUMBLE, abi::Rumble { slot, low, high }.as_bytes(), &mut []);
    check!(rumble(&first, 1, 2) == Ok(0) && rumble(&second, 3, 4) == Ok(0));
    drop(first);
    check!(heard.0.lock()[..] == [(1, 2), (3, 4)]);
    drop(second);
    check!(heard.0.lock()[..] == [(1, 2), (3, 4), (0, 0)]);

    let (h, other) = (pads::open(), pads::open());
    let serial = list(&h).map_err(name)?.serial;
    let wait = move |h: &pads::Handle, timeout| call::<_, abi::PadsNow>(h, abi::WAIT, &abi::WaitPads { serial, slot, reports: 0, timeout }).map(|n| n.reports);
    let (theirs, start) = (h.clone(), time::now_us());
    let ended = Arc::new(SpinLock::new(None));
    let result = ended.clone();
    let t = sched::spawn("pad", move || {
        let r = wait(&theirs, 10_000);
        *result.lock() = Some(r);
    });
    sched::sleep_ms(20);
    check!(pads::ioctl(&h, abi::CANCEL, &[0], &mut []) == Err(INFO_LENGTH_MISMATCH));
    check!(pads::ioctl(&h, abi::CANCEL, &[], &mut []) == Ok(0));
    t.join();
    check!(*ended.lock() == Some(Err(CANCELLED)) && time::now_us() - start < 9_000_000);
    check!(wait(&h, u32::MAX) == Err(CANCELLED) && wait(&other, 1) == Ok(0));
    Ok(())
}

// ------------------------------------------------------- USB pads ----

/// The root port of the harness's pad 0; the others follow it.
const PAD_PORT: u8 = 11;

/// Whether the harness plays USB controllers in this run.
fn has_pads() -> bool {
    super::usb::has_usb()
}

/// A test with the harness's controllers, if it plays any in this run. A
/// test that fails leaves none plugged in for the next one.
pub(super) fn with_pads(test: impl FnOnce(&Reader) -> TestResult) -> TestResult {
    if !has_pads() {
        return Ok(());
    }
    check!(usb::wait_idle(20_000), "the USB thread was still busy after 20 s");
    let r = Reader::new();
    let result = test(&r);
    if result.is_err() {
        for d in usb::devices().iter().filter(|d| d.root_port >= PAD_PORT) {
            tell(&format!("pad{}:unplug", d.root_port - PAD_PORT));
        }
        let _ = r.until("unplugged", |l| l.present == 0);
        usb::wait_idle(20_000);
    }
    result
}

/// Has the harness do `spec` (`xtask/src/usbpeer`).
pub(super) fn tell(spec: &str) {
    kprintln!("OPOS-INJECT {spec}");
}

/// The harness's answer to a question about its devices. What it was told
/// before is done by then.
pub(super) fn ask(question: &str) -> Result<String, String> {
    let mut line = None;
    for _ in 0..5 {
        while crate::input::try_read_byte().is_some() {}
        kprintln!("OPOS-USBPEER {question}");
        line = super::net::serial_line(cpu::rdtsc() + time::us_to_ticks(30_000_000));
        let answer = line.as_deref().and_then(|l| l.strip_prefix("usbpeer: ")).and_then(|l| l.rsplit_once(" |"));
        if let Some((text, _)) = answer.filter(|(text, len)| len.parse() == Ok(text.len())) {
            return Ok(text.into());
        }
    }
    Err(format!("{question}: the harness's answer never came whole ({line:?})"))
}

/// The table read through a handle, as programs do.
pub(super) struct Reader(Arc<pads::Handle>);

impl Reader {
    pub(super) fn new() -> Reader {
        Reader(pads::open())
    }

    pub(super) fn list(&self) -> Result<abi::Pads, String> {
        list(&self.0).map_err(nt)
    }

    pub(super) fn state(&self, slot: u32) -> Result<abi::PadState, String> {
        call(&self.0, abi::STATE, &slot).map_err(nt)
    }

    pub(super) fn rumble(&self, slot: u32, low: u16, high: u16) -> Result<(), NtStatus> {
        pads::ioctl(&self.0, abi::RUMBLE, abi::Rumble { slot, low, high }.as_bytes(), &mut []).map(|_| ())
    }

    fn bytes(&self, slot: u32, what: u32) -> Result<Vec<u8>, String> {
        let mut b = vec![0; 1024];
        let n = pads::ioctl(&self.0, abi::REPORT, abi::ReportRequest { slot, what }.as_bytes(), &mut b).map_err(nt)?;
        b.truncate(n);
        Ok(b)
    }

    /// Waits until `done` says so of the table, which changes in between.
    pub(super) fn until(&self, what: &str, done: impl Fn(&abi::Pads) -> bool) -> Result<abi::Pads, String> {
        let end = time::now_us() + 20_000_000;
        loop {
            let l = self.list()?;
            if done(&l) {
                return Ok(l);
            }
            check!(time::now_us() < end, "{what}: not within 20 s (slots {:#b})", l.present);
            let w = abi::WaitPads { serial: l.serial, slot: ANY, reports: 0, timeout: 1000 };
            call::<_, abi::PadsNow>(&self.0, abi::WAIT, &w).map_err(nt)?;
        }
    }

    /// Has the harness plug `model` in as its pad `n`: the slot it gets.
    pub(super) fn plug(&self, n: usize, model: &str) -> Result<u32, String> {
        let before = self.list()?;
        tell(&format!("pad{n}:plug:{model}"));
        let after = self.until(model, |l| l.present & !before.present != 0)?;
        // The rest of the enumeration: then it is listed as a device too.
        check!(usb::wait_idle(20_000), "the USB thread was still busy after 20 s");
        // Of the reports before its first poll a pad keeps only the last.
        check!(ask(&format!("pad{n}:polled"))? == "yes", "{model}: nothing polls it");
        Ok((after.present & !before.present).trailing_zeros())
    }

    pub(super) fn unplug(&self, n: usize, slot: u32) -> TestResult {
        tell(&format!("pad{n}:unplug"));
        self.until("unplugged", |l| l.present & 1 << slot == 0)?;
        // The rest of the detaching.
        check!(usb::wait_idle(20_000), "the USB thread was still busy after 20 s");
        Ok(())
    }

    /// Waits until the packet is not `packet` any more: the state then.
    fn next(&self, slot: u32, packet: u32) -> Result<abi::PadState, String> {
        let (serial, end) = (self.list()?.serial, time::now_us() + 10_000_000);
        loop {
            let s = self.state(slot)?;
            if s.packet != packet {
                return Ok(s);
            }
            check!(time::now_us() < end, "no change within 10 s, {} reports", s.reports);
            call::<_, abi::PadsNow>(&self.0, abi::WAIT, &abi::WaitPads { serial, slot, reports: s.reports, timeout: 1000 }).map_err(nt)?;
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn nt(e: NtStatus) -> String {
    format!("{} ({:#x})", name(e), e as u32)
}

/// The controls of a state, for comparing.
type Controls = (u16, u8, u8, i16, i16, i16, i16);

fn controls(s: &abi::PadState) -> Controls {
    (s.buttons, s.left_trigger, s.right_trigger, s.left_x, s.left_y, s.right_x, s.right_y)
}

/// The tokens that make pad 0's controls `c` in one report.
fn spec(c: &Controls) -> String {
    let mut s = String::from("pad0:neutral");
    for (i, b) in ["up", "down", "left", "right", "start", "back", "ls", "rs", "lb", "rb", "guide", "", "a", "b", "x", "y"].iter().enumerate() {
        if c.0 & 1 << i != 0 {
            s += &format!(" pad0:{b}:down");
        }
    }
    s + &format!(" pad0:lt:{} pad0:rt:{} pad0:lx:{} pad0:ly:{} pad0:rx:{} pad0:ry:{}", c.1, c.2, c.3, c.4, c.5, c.6)
}

/// What `model` can say of `c`: sticks of 8 or 10 bits, no analog
/// triggers, fewer controls.
fn seen(model: &str, c: &Controls) -> Controls {
    let u = |v: i16| i32::from(v) + 32768;
    let eight = |v: i16| ((u(v) >> 8) * 257 - 32768) as i16;
    let ten = |v: i16, up: i32| (((u(v) >> 6) * 65535 + up) / 1023 - 32768) as i16;
    let pressed = |t: u8| if t != 0 { 255 } else { 0 };
    let sticks = |c: &Controls| (eight(c.3), eight(c.4), eight(c.5), eight(c.6));
    match model {
        "hid" | "modern" => *c,
        // (Y grows downwards in the report, so it rounds the other way.)
        "stick" => (c.0 & !0x0400, 0, 0, ten(c.3, 0), ten(c.4, 1022), eight(c.5), 0),
        "old" => {
            let s = sticks(c);
            (c.0 & !0x0400, pressed(c.1), pressed(c.2), s.0, s.1, s.2, s.3)
        }
        _ => {
            let s = sticks(c);
            (c.0, c.1, c.2, s.0, s.1, s.2, s.3)
        }
    }
}

/// Every button, hat value and axis of each kind of pad, a report at a
/// time: each report is one packet with exactly what was sent.
fn usb_pads_report_every_control(r: &Reader) -> TestResult {
    let mut all: Vec<Controls> = vec![(0, 0, 0, 0, 0, 0, 0)];
    // Each button alone, the hat's eight directions, everything at once.
    let hats = [1, 9, 8, 10, 2, 6, 4, 5];
    all.extend((4..16).filter(|&i| i != 11).map(|i| 1 << i).chain(hats).chain([0xF7F9]).map(|b| (b, 0, 0, 0, 0, 0, 0)));
    // The axes from end to end, each at another place, and their ends.
    for i in 0..=32i32 {
        let at = |k: i32| ((i * 2048 + k * 13_107) % 65536 - 32768) as i16;
        all.push((0, (i * 8 - i / 32) as u8, 255 - (i * 8 - i / 32) as u8, at(0), at(1), at(2), at(3)));
    }
    all.extend([(0, 255, 0, 32767, -32768, 32767, -32768), (0, 1, 254, -32768, 32767, -1, 1)]);
    for (model, vendor, product, subtype, report) in [
        ("hid", 0x1209, 1, 1, 13),
        ("modern", 0x1209, 2, 1, 16),
        ("stick", 0x1209, 3, 4, 7),
        ("old", 0x0079, 6, 1, 7),
        ("ds4", 0x054C, 0x05C4, 1, 64),
        ("dualsense", 0x054C, 0x0CE6, 1, 64),
    ] {
        let slot = r.plug(0, model)?;
        let p = r.list()?.pads[slot as usize];
        let motors = if vendor == 0x054C { abi::CAN_RUMBLE } else { 0 };
        let name = String::from_utf16_lossy(&p.name);
        check!(
            (p.kind, p.vendor, p.product, p.version, p.subtype, p.flags, p.report) == (abi::HID, vendor, product, 0x0100, subtype, motors, report),
            "{model}: kind {} {:04x}:{:04x} version {:#x} subtype {} flags {} report {}", p.kind, p.vendor, p.product, p.version, p.subtype, p.flags, p.report
        );
        check!(name.starts_with("Harness ") && p.instance != 0, "{model}: {name:?}, instance {}", p.instance);
        let d = r.bytes(slot, 1)?;
        check!(d.len() == p.descriptor as usize && d.starts_with(&[0x05, 0x01, 0x09]), "{model}: descriptor of {} bytes: {:x?}", d.len(), d.get(..8));
        let info = usb::devices().into_iter().find(|i| i.role == Role::Gamepad).ok_or("no USB device is a game controller")?;
        check!(info.product_name == name.trim_end_matches('\0'), "{model}: {}", info.product_name);
        let mut last = r.state(slot)?;
        for c in &all {
            let want = seen(model, c);
            tell(&spec(c));
            if want == controls(&last) {
                continue;
            }
            let s = r.next(slot, last.packet)?;
            check!(controls(&s) == want, "{model}: {:x?} instead of {want:x?}, sent {c:x?}", controls(&s));
            check!(s.packet == last.packet.wrapping_add(1) && s.time > last.time, "{model}: packet {} after {}", s.packet, last.packet);
            last = s;
        }
        r.unplug(0, slot)?;
        check!(call::<_, abi::PadState>(&r.0, abi::STATE, &slot).err() == Some(DEVICE_NOT_CONNECTED), "{model}: its slot still has a state");
    }

    // The report's own bytes, as they came; those of one cut short and of
    // one with another ID too, which leave the controls as they were.
    let slot = r.plug(0, "ds4")?;
    let mut whole = vec![0u8; 64];
    whole[..10].copy_from_slice(&[1, 0xFF, 0x80, 0x80, 0x80, 8, 0, 0, 0, 0xFF]);
    let mut other = whole.clone();
    (other[0], other[1]) = (2, 0);
    for bytes in [&[1, 0][..], &other] {
        tell(&format!("pad0:raw:{}", hex(bytes)));
        let end = time::now_us() + 10_000_000;
        while r.bytes(slot, 0)? != bytes {
            check!(time::now_us() < end, "a report without the controls never came: {:x?}", r.bytes(slot, 0)?);
            sched::sleep_ms(1);
        }
        let s = r.state(slot)?;
        check!(s.packet == 0 && controls(&s) == all[0], "a report without the controls changed them: {:x?}", controls(&s));
    }
    tell(&format!("pad0:raw:{}", hex(&whole)));
    let s = r.next(slot, 0)?;
    check!(s.packet == 1 && s.left_x == 32767 && s.right_trigger == 255, "raw reports: packet {}, {:x?}", s.packet, controls(&s));
    check!(r.bytes(slot, 0)? == whole, "the report's bytes {:x?}", r.bytes(slot, 0)?);
    r.unplug(0, slot)?;

    // A descriptor that is cut short: a device, but no controller.
    let (before, devices) = (r.list()?, usb::devices().len());
    tell("pad0:plug:bad");
    wait_devices(devices + 1)?;
    check!(usb::wait_idle(20_000) && r.list()?.present == before.present, "a pad with a bad descriptor got a slot");
    tell("pad0:unplug");
    wait_devices(devices)
}

fn wait_devices(n: usize) -> TestResult {
    let end = time::now_us() + 20_000_000;
    while usb::devices().len() != n {
        check!(time::now_us() < end, "{} USB devices instead of {n} after 20 s", usb::devices().len());
        sched::sleep_ms(2);
    }
    Ok(())
}

/// Nine pads for eight slots: all are enumerated, each slot reports
/// its own pad's values, and the ninth gets the first slot that is free.
fn usb_pads_fill_the_slots(r: &Reader) -> TestResult {
    let (before, devices) = (r.list()?, usb::devices().len());
    check!(before.present == 0, "controllers before the test: {:#b}", before.present);
    let models = ["hid", "modern", "ds4", "hid", "dualsense", "modern", "hid", "hid", "hid"];
    let each = |f: &dyn Fn(usize) -> String| (0..models.len()).map(f).collect::<Vec<_>>().join(" ");
    // Four first, as XInput has users.
    tell(&(0..4).map(|n| format!("pad{n}:plug:{}", models[n])).collect::<Vec<_>>().join(" "));
    r.until("four pads", |l| l.present == 0xF)?;
    tell(&(4..9).map(|n| format!("pad{n}:plug:{}", models[n])).collect::<Vec<_>>().join(" "));
    wait_devices(devices + 9)?;
    let full = r.until("eight pads", |l| l.present == 0xFF)?;
    // Pad n's left trigger is n + 1. All at once, 20 times over, the last
    // values stay; the pad without a slot has its reports read too.
    for round in 0..20 {
        tell(&each(&|n| format!("pad{n}:lt:{} pad{n}:rt:{round}", n + 1)));
    }
    check!(ask("pad8:halts")? == "0");
    let end = time::now_us() + 10_000_000;
    let owners = loop {
        let states: Vec<abi::PadState> = (0..8).map(|s| r.state(s)).collect::<Result<_, _>>()?;
        if states.iter().all(|s| s.right_trigger == 19) {
            break states.iter().map(|s| usize::from(s.left_trigger) - 1).collect::<Vec<_>>();
        }
        check!(time::now_us() < end, "the last reports: {:?}", states.iter().map(controls).collect::<Vec<_>>());
        sched::sleep_ms(2);
    };
    let mut pads: Vec<usize> = owners.clone();
    pads.sort_unstable();
    pads.dedup();
    check!(pads.len() == 8, "slots show pads {owners:?}");
    for (slot, &n) in owners.iter().enumerate() {
        let product = [1, 2, 0x05C4, 1, 0x0CE6, 2, 1, 1, 1][n];
        check!(full.pads[slot].product == product, "slot {slot} is a {:#x}, its reports are pad {n}'s", full.pads[slot].product);
    }
    // One goes out of the middle: the ninth, which waited, takes its slot
    // as a new controller, with what it said last while it waited, and the
    // others stay as they are.
    let (n, ninth) = (owners[2], (0..9).find(|n| !owners.contains(n)).unwrap_or(0));
    tell_waiting(ninth, "lt:200")?;
    tell(&format!("pad{n}:unplug"));
    let newest = full.pads.iter().map(|p| p.instance).max().unwrap_or(0);
    let now = r.until("the ninth pad's slot", |l| l.present == 0xFF && l.pads[2].instance > newest)?;
    check!((0..8).filter(|&s| s != 2).all(|s| now.pads[s].instance == full.pads[s].instance), "another controller changed");
    let s = r.next(2, 0)?;
    check!((s.left_trigger, s.right_trigger, s.reports) == (200, 19, 1), "slot 2 is not as the ninth pad said: {:x?}, {} reports", controls(&s), s.reports);
    check!(r.bytes(2, 0)?.len() == now.pads[2].report as usize, "the ninth pad's report has {} bytes", r.bytes(2, 0)?.len());
    tell(&format!("pad{ninth}:lt:201"));
    check!(r.next(2, s.packet)?.left_trigger == 201);
    // Plugged back it is one too many now.
    wait_devices(devices + 8)?;
    tell(&format!("pad{n}:plug:old"));
    wait_devices(devices + 9)?;
    check!(r.list()?.pads.iter().all(|p| p.product != 6), "a ninth controller for eight slots");
    tell(&each(&|n| format!("pad{n}:unplug")));
    r.until("all unplugged", |l| l.present == 0)?;
    wait_devices(devices)
}

/// Has the harness's pad `n` say `what`, and waits until its driver has heard
/// it. The table does not show that of a pad without a slot, so the pad halts
/// its endpoint after the report: once that is reset, the report was handled.
fn tell_waiting(n: usize, what: &str) -> TestResult {
    let restarts = usb::PIPE_RESTARTS.load(Ordering::Relaxed);
    tell(&format!("pad{n}:{what} pad{n}:stall:in"));
    let end = time::now_us() + 10_000_000;
    while usb::PIPE_RESTARTS.load(Ordering::Relaxed) == restarts {
        check!(time::now_us() < end, "pad {n}: its halted endpoint was not reset within 10 s");
        sched::sleep_ms(1);
    }
    check!(usb::wait_idle(20_000), "the USB thread was still busy after 20 s");
    Ok(())
}

/// Eight slots taken, one by a wireless pad, and a pad waits that is listed
/// before the receiver. The wireless pad is turned off, its receiver stays:
/// the one that waits gets the slot, with nothing else happening on the bus.
fn usb_pad_gets_a_wireless_ones_slot(r: &Reader) -> TestResult {
    let devices = usb::devices().len();
    // An Xbox One pad is no controller before its first input.
    tell("pad0:plug:xboxone");
    wait_devices(devices + 1)?;
    check!(ask("pad0:out:1")?.starts_with("1 0a20"), "the Xbox One pad was not started");
    let slot = r.plug(1, "xbox360w")?;
    tell(&(2..9).map(|n| format!("pad{n}:plug:hid")).collect::<Vec<_>>().join(" "));
    wait_devices(devices + 9)?;
    let full = r.until("eight pads", |l| l.present == 0xFF)?;
    tell_waiting(0, "a:down")?;
    check!(r.list()?.serial == full.serial, "a ninth controller for eight slots");
    tell("pad1:raw:0800");
    r.until("the waiting pad in the wireless one's slot", |l| l.present == 0xFF && l.pads[slot as usize].kind == abi::GIP)?;
    check!(r.next(slot, 0)?.buttons == 0x1000);
    tell(&(0..9).map(|n| format!("pad{n}:unplug")).collect::<Vec<_>>().join(" "));
    r.until("all unplugged", |l| l.present == 0)?;
    wait_devices(devices)
}

/// A device that is a keyboard after it is an Xbox pad, which gets its slot
/// from the USB thread later: the device's role is the keyboard's then.
fn usb_pad_beside_a_keyboard(r: &Reader) -> TestResult {
    let slot = r.plug(0, "xbox360kbd")?;
    let p = r.list()?.pads[slot as usize];
    check!((p.kind, p.vendor, p.product) == (abi::XUSB, 0x045E, 0x028E), "kind {} {:04x}:{:04x}", p.kind, p.vendor, p.product);
    let role = usb::devices().iter().find(|i| i.vendor == p.vendor).map(|i| i.role);
    check!(role == Some(Role::Keyboard), "the device is a {role:?}: the case is not tested");
    tell("pad0:a:down");
    check!(r.next(slot, 0)?.buttons == 0x1000);
    r.unplug(0, slot)
}

/// One interface with a mouse's report and a pad's: each does what it says,
/// and the mouse's leaves the pad as it was.
fn usb_pad_beside_a_mouse(r: &Reader) -> TestResult {
    let mut events = gui::input::Reader::new();
    let slot = r.plug(0, "withmouse")?;
    let vendor = r.list()?.pads[slot as usize].vendor;
    let mouse = gui::rawinput::devices().into_iter().find(|d| d.vendor == vendor && d.kind == TYPE_MOUSE).ok_or("raw input has no such mouse")?;
    check!(mouse.buttons == 3, "a mouse with {} buttons", mouse.buttons);
    tell("pad0:a:down");
    let held = r.next(slot, 0)?;
    check!(held.buttons == 0x1000);
    // Left down, 5 to the right and 7 up; then released.
    for (raw, want) in [("020105f9", (5, -7, gabi::MOUSE_LEFT_DOWN, 1)), ("02000000", (0, 0, gabi::MOUSE_LEFT_UP, 0))] {
        tell(&format!("pad0:raw:{raw}"));
        let deadline = cpu::rdtsc() + time::us_to_ticks(10_000_000);
        let mut e = [gui::input::EMPTY];
        while e[0].kind != gabi::INPUT_MOUSE || e[0].instance != mouse.handle {
            check!(events.wait_read(&mut e, Some(deadline), || false) == 1, "report {raw}: no mouse event within 10 s");
        }
        check!((e[0].x, e[0].y, e[0].code, e[0].buttons) == want, "report {raw}: ({}, {}) code {:#x} buttons {}", e[0].x, e[0].y, e[0].code, e[0].buttons);
    }
    tell("pad0:lt:9");
    let s = r.next(slot, held.packet)?;
    check!((s.buttons, s.left_trigger) == (0x1000, 9), "after the mouse's reports: {:x?}", controls(&s));
    r.unplug(0, slot)
}

/// Unplugged while its reports come in: whatever was on the way, the
/// controller goes and nothing of it stays.
fn usb_pad_unplugged_in_a_report(r: &Reader) -> TestResult {
    let (devices, detached) = (usb::devices().len(), usb::DETACHED.load(Ordering::Relaxed));
    let slots = xhci::controllers()[0].slots_in_use();
    for round in 0..8 {
        let model = ["hid", "ds4"][round % 2];
        let slot = r.plug(0, model)?;
        if round % 2 == 1 {
            // An output report on the way too, which the pad never takes.
            tell("pad0:hang:out");
            ask("pad0:outs")?;
            r.rumble(slot, 1000, 2000).map_err(nt)?;
        }
        tell("pad0:burst:5000");
        r.next(slot, 0)?;
        sched::sleep_ms(round as u64 * 3);
        r.unplug(0, slot)?;
        check!(r.rumble(slot, 0, 0) == Err(DEVICE_NOT_CONNECTED));
    }
    wait_devices(devices)?;
    check!(usb::DETACHED.load(Ordering::Relaxed) == detached + 8 && xhci::controllers()[0].slots_in_use() == slots, "{} slots in use", xhci::controllers()[0].slots_in_use());
    Ok(())
}

/// A stalled pipe and failed transactions: the pipe is reset, the device's
/// halt cleared, and the next report arrives.
fn usb_pad_pipes_recover(r: &Reader) -> TestResult {
    let slot = r.plug(0, "hid")?;
    let restarts = usb::PIPE_RESTARTS.load(Ordering::Relaxed);
    let mut last = r.state(slot)?;
    for (k, faults) in ["pad0:stall:in", "pad0:fail:in", "pad0:stall:in pad0:fail:in pad0:stall:in"].iter().enumerate() {
        tell(&format!("pad0:lx:{} {faults} pad0:lx:{}", 100 * k + 1, 100 * k + 2));
        for want in [100 * k + 1, 100 * k + 2] {
            let s = r.next(slot, last.packet)?;
            // (Two reports may be one step for a waiter that is late.)
            if s.packet == last.packet.wrapping_add(2) && s.left_x as usize == 100 * k + 2 {
                last = s;
                break;
            }
            check!(s.left_x as usize == want, "{faults}: {} instead of {want}", s.left_x);
            last = s;
        }
    }
    let n = usb::PIPE_RESTARTS.load(Ordering::Relaxed) - restarts;
    check!(n == 5, "{n} pipe restarts for 5 faults");
    let halts = ask("pad0:halts")?;
    check!(halts.parse::<u32>().is_ok_and(|n| n >= 3), "the host cleared {halts} halts of 3");
    r.unplug(0, slot)
}

/// Motors: the output report's bytes as the harness got them, only the
/// newest value of many, through stalls, and never waiting for a pad that
/// does not answer.
fn usb_pad_rumble(r: &Reader) -> TestResult {
    for (model, id, len, flags, high, low) in [("ds4", 5u8, 32usize, 1u8, 4usize, 5usize), ("dualsense", 2, 48, 3, 3, 4)] {
        let slot = r.plug(0, model)?;
        r.rumble(slot, 0x1234, 0xFFFF).map_err(nt)?;
        let mut want = vec![0u8; len];
        (want[0], want[1], want[high], want[low]) = (id, flags, 0xFF, 0x12);
        let got = ask("pad0:out:0")?;
        check!(got.ends_with(&format!(" {}", hex(&want))), "{model}: output report {got}");
        // A thousand values at once: the last one is what the motors do.
        for v in 1..=1000u16 {
            r.rumble(slot, v * 64, v).map_err(nt)?;
        }
        let want = format!("{} {}", 0xFA * 257, 3 * 257);
        let got = ask(&format!("pad0:rumble:{}", want.replace(' ', ":")))?;
        check!(got == want, "{model}: the motors do {got} instead of {want}");
        // Refused twice, taken the third time.
        tell("pad0:stall:out:2");
        ask("pad0:outs")?;
        r.rumble(slot, 0, 0x4000).map_err(nt)?;
        let got = ask("pad0:rumble:0:16448")?;
        check!(got == "0 16448", "{model}: after two stalls the motors do {got}");
        // Nobody waits for a pad that does not answer, and its reports go on.
        tell("pad0:hang:out");
        ask("pad0:outs")?;
        let start = time::now_us();
        for v in 0..100u16 {
            r.rumble(slot, v << 8, 0).map_err(nt)?;
        }
        let us = time::now_us() - start;
        check!(us < 1_000_000, "{model}: 100 calls took {us} us");
        let packet = r.state(slot)?.packet;
        tell("pad0:a:down");
        check!(r.next(slot, packet)?.buttons == 0x1000);
        tell("pad0:resume:out");
        let got = ask("pad0:rumble:25443:0")?;
        check!(got == "25443 0", "{model}: after it answered again the motors do {got}");
        // Refused for good: no more motors, but still a controller. The third
        // refusal of a packet closes the pipe, and nothing is sent after it.
        let (dev, out) = out_pipe()?;
        let failed = dev.out_stats(out).ok_or("no OUT pipe")?.2;
        tell("pad0:stall:out:100");
        ask("pad0:outs")?;
        for v in 1..=20 {
            r.rumble(slot, v << 8, 0).map_err(nt)?;
            sched::sleep_ms(5);
        }
        let end = time::now_us() + 10_000_000;
        while dev.out_stats(out).is_some_and(|s| s.2 < failed + 3) {
            check!(time::now_us() < end, "{model}: stats {:?} after {failed} failures, the pad refuses all", dev.out_stats(out));
            sched::sleep_ms(1);
        }
        check!(usb::wait_idle(20_000), "the USB thread was still busy after 20 s");
        check!(dev.send(out, &[0]) == Err(UsbError::Stall), "{model}: the OUT pipe is open after three refusals");
        let stats = dev.out_stats(out);
        check!(stats.is_some_and(|s| (s.1, s.2) == (0, failed + 3)), "{model}: stats {stats:?} after {failed} failures and three more");
        let packet = r.state(slot)?.packet;
        tell("pad0:b:down");
        check!(r.next(slot, packet)?.buttons == 0x3000);
        r.unplug(0, slot)?;
    }
    let slot = r.plug(0, "hid")?;
    check!(r.rumble(slot, 1, 1) == Err(NOT_SUPPORTED), "a pad without motors took a value for them");
    r.unplug(0, slot)
}

/// The device of the only pad plugged in, and its OUT endpoint (DCI).
fn out_pipe() -> Result<(Arc<usb::Device>, u8), String> {
    let info = usb::devices().into_iter().find(|i| i.role == Role::Gamepad).ok_or("no USB device is a game controller")?;
    let dev = usb::device(info.controller, info.slot).ok_or("its device is not listed")?;
    let out = info.interfaces.iter().flat_map(|i| &i.endpoints).find(|e| e.is_interrupt() && !e.is_in()).ok_or("no OUT endpoint")?.dci();
    Ok((dev, out))
}

/// The OUT pipe itself: packets go out in order, as many wait as there are
/// buffers, a value sent as the latest replaces the one that waits, and a
/// pad that has gone is told nothing.
fn usb_pad_out_pipe_queues(r: &Reader) -> TestResult {
    let slot = r.plug(0, "ds4")?;
    let (dev, out) = out_pipe()?;
    let usb_err = |e: UsbError| format!("{e:?}");
    tell("pad0:hang:out");
    check!(ask("pad0:outs")? == "0");
    for i in 0..xhci::OUT_SLOTS as u8 {
        dev.send(out, &[i; 9]).map_err(usb_err)?;
    }
    check!(dev.send(out, &[0xEE]) == Err(UsbError::Busy));
    check!(dev.send(out, &[0; 65]) == Err(UsbError::TooLong));
    check!(dev.send(out + 1, &[0]) == Err(UsbError::NoEndpoint));
    check!(dev.out_stats(out) == Some((0, xhci::OUT_SLOTS as u32, 0)), "stats {:?}", dev.out_stats(out));
    tell("pad0:resume:out");
    for i in 0..xhci::OUT_SLOTS as u8 {
        let got = ask(&format!("pad0:out:{i}"))?;
        check!(got.ends_with(&format!(" {}", hex(&[i; 9]))), "packet {i} is {got}");
    }
    tell("pad0:hang:out");
    ask("pad0:outs")?;
    // The first is on its way, the last waits.
    for i in 0..100 {
        dev.send_latest(out, &[i; 3]).map_err(usb_err)?;
    }
    tell("pad0:resume:out");
    let sent = [0, 1].map(|k| ask(&format!("pad0:out:{}", xhci::OUT_SLOTS + k)));
    check!(matches!(&sent, [Ok(a), Ok(b)] if a.ends_with(" 000000") && b.ends_with(" 636363")), "the latest values {sent:?}");
    check!(ask("pad0:outs")? == format!("{}", xhci::OUT_SLOTS + 2));
    r.unplug(0, slot)?;
    check!(dev.send(out, &[0]) == Err(UsbError::Gone));
    Ok(())
}

/// From a report's arrival in the interrupt handler to a waiting thread
/// that has its state (OPOS-METRIC `pad_latency`).
fn usb_pad_latency(r: &Reader) -> TestResult {
    let slot = r.plug(0, "hid")?;
    let mut us: Vec<u64> = Vec::new();
    let mut packet = r.state(slot)?.packet;
    for i in 1..=200 {
        tell(&format!("pad0:lx:{i}"));
        let s = r.next(slot, packet)?;
        us.push(time::now_100ns().saturating_sub(s.time) / 10);
        packet = s.packet;
    }
    us.sort_unstable();
    kprintln!("OPOS-METRIC pad_latency reports={} us_median={} us_p95={} us_max={}", us.len(), us[100], us[190], us[199]);
    r.unplug(0, slot)
}
