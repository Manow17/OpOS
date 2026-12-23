//! Self-tests of Xbox controllers on USB (Phase 7, piece 10). The harness
//! plays them (`xtask/src/usbpeer/xbox.rs`): a wired 360 pad, the receiver
//! of wireless ones with a pad, an Xbox One pad and a Series one, whose
//! packets come in over the bus and are read back from the table of
//! controllers.
//!
//! * `xbox_pads_are_like_hid_pads`: each button, trigger and stick gives
//!   the same state on all of them as on a HID pad.
//! * `xbox_pads_rumble`: the motors do what they are told, each its own.
//! * `xbox_pads_come_and_go`: unplugged with buttons held and plugged back
//!   (a new instance, nothing held); the wireless pad also turned off and
//!   on while its receiver stays.
//! * `xbox_pads_pass_every_report_on`: reports without the controls reach
//!   the table too, and leave the state as it was.
//! * `xbox_pads_refuse_nonsense`: malformed reports change nothing, and the
//!   next good one counts; a pad that resets itself is started again.

use super::pads::{Reader, ask, tell, with_pads};
use super::{TestResult, Tests};
use crate::drivers::usb;
use crate::{pads, sched, time};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use opos_winabi::pads as abi;
use opos_winabi::plain::Plain;

pub const TESTS: Tests = &[
    ("xbox_pads_are_like_hid_pads", xbox_pads_are_like_hid_pads),
    ("xbox_pads_rumble", xbox_pads_rumble),
    ("xbox_pads_come_and_go", xbox_pads_come_and_go),
    ("xbox_pads_pass_every_report_on", xbox_pads_pass_every_report_on),
    ("xbox_pads_refuse_nonsense", xbox_pads_refuse_nonsense),
];

macro_rules! check {
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

/// A pad of the harness: its model, and what the table should say of it.
struct Model {
    name: &'static str,
    kind: u32,
    product: u16,
}

const XBOX: [Model; 4] = [
    Model { name: "xbox360", kind: abi::XUSB, product: 0x028E },
    Model { name: "xbox360w", kind: abi::XUSB, product: 0x0291 },
    Model { name: "xboxone", kind: abi::GIP, product: 0x02EA },
    Model { name: "xboxseries", kind: abi::GIP, product: 0x0B12 },
];

/// The wireless pad's number, in the harness and in [`XBOX`].
const WIRELESS: usize = 1;

/// Buttons, triggers, sticks.
type Controls = (u16, [u8; 2], [i16; 4]);
const NEUTRAL: Controls = (0, [0; 2], [0; 4]);

/// The Xbox pads, plugged in as the harness's pads 0 to 3.
struct Xbox<'a> {
    table: &'a Reader,
    slots: Vec<u32>,
}

impl Xbox<'_> {
    fn pads(&self) -> impl Iterator<Item = (usize, &'static Model, u32)> {
        XBOX.iter().zip(&self.slots).enumerate().map(|(n, (m, &slot))| (n, m, slot))
    }

    fn controls(&self, slot: u32) -> Result<Controls, String> {
        let s = self.table.state(slot)?;
        Ok((s.buttons, [s.left_trigger, s.right_trigger], [s.left_x, s.left_y, s.right_x, s.right_y]))
    }

    /// Waits until the controls in `slot` are `want`.
    fn expect(&self, name: &str, slot: u32, want: Controls) -> TestResult {
        let same = wait(|| self.controls(slot) == Ok(want));
        check!(same, "{name}: {:x?} instead of {want:x?}", self.controls(slot));
        Ok(())
    }

    fn instance(&self, slot: u32) -> Result<u32, String> {
        Ok(self.table.list()?.pads[slot as usize].instance)
    }
}

/// Polls until `done`; false if that takes 20 s.
fn wait(mut done: impl FnMut() -> bool) -> bool {
    let end = time::now_us() + 20_000_000;
    loop {
        if done() {
            return true;
        }
        if time::now_us() > end {
            return false;
        }
        sched::sleep_ms(2);
    }
}

/// Plugs `m` in as `pad<n>`, and waits for its slot. An Xbox One pad has
/// none before its first report; the others say what they are without one.
fn plug(table: &Reader, n: usize, m: &Model) -> Result<u32, String> {
    if m.kind != abi::GIP {
        return table.plug(n, m.name);
    }
    let before = table.list()?.present;
    tell(&format!("pad{n}:plug:{}", m.name));
    // The START, and the light.
    check!(ask(&format!("pad{n}:out:1"))?.starts_with("1 0a20"), "{}: its Hello was not answered", m.name);
    check!(table.list()?.present == before, "{}: in the table before its first report", m.name);
    tell(&format!("pad{n}:neutral"));
    let after = table.until(m.name, |l| l.present & !before != 0)?.present;
    Ok((after & !before).trailing_zeros())
}

/// Runs `f` with the four pads plugged in.
fn with_xbox(f: impl FnOnce(&Xbox) -> TestResult) -> TestResult {
    with_pads(|table| {
        let before = table.list()?.present;
        let slots = XBOX.iter().enumerate().map(|(n, m)| plug(table, n, m)).collect::<Result<_, _>>()?;
        f(&Xbox { table, slots })?;
        tell("pad0:unplug pad1:unplug pad2:unplug pad3:unplug");
        table.until("the pads unplugged", |l| l.present == before).map(|_| ())
    })
}

fn xbox_pads_are_like_hid_pads() -> TestResult {
    with_xbox(|x| {
        let l = x.table.list()?;
        for (_, m, slot) in x.pads() {
            let p = &l.pads[slot as usize];
            check!((p.kind, p.vendor, p.product) == (m.kind, 0x045E, m.product), "{}: kind {}, {:04x}:{:04x}", m.name, p.kind, p.vendor, p.product);
            check!((p.version, p.subtype, p.flags, p.descriptor) == (0x0114, 1, abi::CAN_RUMBLE, 0), "{}: version {:#x}, subtype {}, flags {}", m.name, p.version, p.subtype, p.flags);
            x.expect(m.name, slot, NEUTRAL)?;
        }
        // The receiver's three other places have no pad.
        let count = l.pads.iter().zip(0..).filter(|(p, i)| l.present & 1 << i != 0 && p.vendor == 0x045E).count();
        check!(count == XBOX.len(), "{count} pads in the table instead of {}", XBOX.len());
        let hid = x.table.plug(4, "hid")?;
        let result = same_states(x, hid);
        x.table.unplug(4, hid)?;
        result
    })
}

/// Moves every control of the Xbox pads and of the HID pad in slot `hid`
/// together.
fn same_states(x: &Xbox, hid: u32) -> TestResult {
    let buttons = [
        ("up", 0x0001),
        ("down", 0x0002),
        ("left", 0x0004),
        ("right", 0x0008),
        ("start", 0x0010),
        ("back", 0x0020),
        ("ls", 0x0040),
        ("rs", 0x0080),
        ("lb", 0x0100),
        ("rb", 0x0200),
        ("guide", 0x0400),
        ("a", 0x1000),
        ("b", 0x2000),
        ("x", 0x4000),
        ("y", 0x8000),
    ];
    let mut steps: Vec<(String, Controls)> = buttons.iter().map(|(name, bit)| (format!("neutral {name}:down"), (*bit, [0; 2], [0; 4]))).collect();
    for (what, want) in [
        ("neutral lt:255", (0, [255, 0], [0; 4])),
        ("neutral rt:1", (0, [0, 1], [0; 4])),
        ("neutral lx:-32768", (0, [0; 2], [-32768, 0, 0, 0])),
        ("neutral ly:32767", (0, [0; 2], [0, 32767, 0, 0])),
        ("neutral rx:1", (0, [0; 2], [0, 0, 1, 0])),
        ("neutral ry:-1", (0, [0; 2], [0, 0, 0, -1])),
        ("a:down rb:down guide:down up:down lt:128 rt:127 lx:1000 ly:-2000 rx:-3000 ry:4000", (0x1601, [128, 127], [1000, -2000, -3000, 4000])),
        ("neutral", NEUTRAL),
    ] {
        steps.push((what.into(), want));
    }
    for (what, want) in &steps {
        let mut spec = String::new();
        for n in 0..=XBOX.len() {
            for control in what.split(' ') {
                spec.push_str(&format!("pad{n}:{control} "));
            }
        }
        tell(spec.trim_end());
        for (name, slot) in x.pads().map(|(_, m, slot)| (m.name, slot)).chain([("hid", hid)]) {
            x.expect(name, slot, *want).map_err(|e| format!("{what}: {e}"))?;
        }
    }
    Ok(())
}

fn xbox_pads_rumble() -> TestResult {
    with_xbox(|x| {
        for (n, m, slot) in x.pads() {
            // What a pad makes of a speed: one of 256, or percent.
            let speed = |v: u16| if m.kind == abi::GIP { ((u32::from(v) * 100 + 0x7FFF) / 0xFFFF * 0xFFFF / 100) as u16 } else { (v >> 8) * 257 };
            for (low, high) in [(0xFFFF, 0), (0, 0xFFFF), (0x8000, 0x4000), (0, 0)] {
                x.table.rumble(slot, low, high).map_err(|e| format!("{}: rumble: {e:?}", m.name))?;
                let want = format!("{} {}", speed(low), speed(high));
                let got = ask(&format!("pad{n}:rumble:{}:{}", speed(low), speed(high)))?;
                check!(got == want, "{}: rumble {low:#x} {high:#x} moves the motors at {got} instead of {want}", m.name);
            }
        }
        Ok(())
    })
}

/// The packet of a wireless pad's link: Microsoft's, a gamepad.
const LINK: &str = "000f000000cc000000000000000000000000000000005e040100ffffff";

fn xbox_pads_come_and_go() -> TestResult {
    const HELD: Controls = (0x1010, [255, 0], [0, -32768, 0, 0]);
    with_xbox(|x| {
        for (n, m, slot) in x.pads() {
            let hold = format!("pad{n}:a:down pad{n}:start:down pad{n}:lt:255 pad{n}:ly:-32768");
            tell(&hold);
            x.expect(m.name, slot, HELD)?;
            let before = x.instance(slot)?;
            x.table.unplug(n, slot)?;
            check!(x.table.state(slot).is_err(), "{}: an empty slot has a state", m.name);
            let slot = plug(x.table, n, m)?;
            let after = x.instance(slot)?;
            check!(after != before, "{}: plugged back as instance {after}, which it was before", m.name);
            x.expect(m.name, slot, NEUTRAL)?;
            tell(&hold);
            x.expect(m.name, slot, HELD)?;
        }
        // The wireless pad goes, and its receiver stays. Back it is with
        // its controls, or with its link's packet alone: the receiver's
        // word that it is there may be lost.
        let devices = usb::devices().len();
        for back in [format!("raw:0880 pad{WIRELESS}:neutral"), format!("raw:{LINK}")] {
            let all = x.table.list()?.present;
            tell(&format!("pad{WIRELESS}:raw:0800"));
            let without = x.table.until("the wireless pad off", |l| l.present != all)?.present;
            tell(&format!("pad{WIRELESS}:{back}"));
            let with = x.table.until(&format!("the wireless pad on with {back}"), |l| l.present != without)?.present;
            x.expect("xbox360w", (with & !without).trailing_zeros(), NEUTRAL)?;
        }
        check!(usb::devices().len() == devices, "the receiver went with its pad");
        Ok(())
    })
}

/// The bytes the harness's `raw` takes.
fn from_hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).filter_map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

const HELD: Controls = (0x2000, [0, 9], [5, 0, 0, 0]);

/// Holds the controls of [`HELD`]: the state's packet then.
fn hold(x: &Xbox, n: usize, m: &Model, slot: u32) -> Result<u32, String> {
    tell(&format!("pad{n}:b:down pad{n}:rt:9 pad{n}:lx:5"));
    x.expect(m.name, slot, HELD)?;
    Ok(x.table.state(slot)?.packet)
}

fn xbox_pads_pass_every_report_on() -> TestResult {
    // The lights' pattern; the pad is there, the battery's text; a status.
    let reports: [&[&str]; 4] = [
        &["010302"],
        &["0880", "000a000000000000000000000000000000000000000000000000000000"],
        &["0320010480000000"],
        &["0320010480000000"],
    ];
    with_xbox(|x| {
        for (n, m, slot) in x.pads() {
            let packet = hold(x, n, m, slot)?;
            for raw in reports[n] {
                tell(&format!("pad{n}:raw:{raw}"));
                let want = from_hex(raw);
                let r = abi::ReportRequest { slot, what: 0 };
                let mut b = [0; 64];
                let came = wait(|| pads::ioctl(&pads::open(), abi::REPORT, r.as_bytes(), &mut b).is_ok_and(|len| b[..len] == want));
                check!(came, "{}: report {raw} did not reach the table", m.name);
                check!(x.controls(slot) == Ok(HELD) && x.table.state(slot)?.packet == packet, "{}: report {raw} changed the state", m.name);
            }
        }
        Ok(())
    })
}

fn xbox_pads_refuse_nonsense() -> TestResult {
    // Too short, a size that is not the report's, unknown ones; and for GIP
    // a reserved flag, sequence 0, a length past the end, one that never
    // ends.
    let wired: &[&str] = &["00", "0014", "00130010000000000000000000000000000000ff", "001400100000", "7f14001000000000000000000000000000000000"];
    let wireless: &[&str] = &["00", "0001000000", "0001000000ff0010000000000000000000000000000000000000000000", "770100"];
    let gip: &[&str] = &["20", "2000010d00", "2008010e1000000000000000000000000000", "2000000e1000000000000000000000000000", "2000010e1000", "200001ffffffffffff", "05200101"];
    with_xbox(|x| {
        for (n, m, slot) in x.pads() {
            let packet = hold(x, n, m, slot)?;
            for raw in [wired, wireless, gip, gip][n] {
                tell(&format!("pad{n}:raw:{raw}"));
            }
            // The next good report comes after them.
            tell(&format!("pad{n}:lx:6"));
            x.expect(m.name, slot, (HELD.0, HELD.1, [6, 0, 0, 0]))?;
            let changes = x.table.state(slot)?.packet - packet;
            check!(changes == 1, "{}: malformed reports made {} changes", m.name, changes - 1);
            if m.kind == abi::GIP {
                // Hello again: it has reset itself, and holds nothing.
                let outs: u32 = ask(&format!("pad{n}:outs"))?.parse().map_err(|e| format!("{e}"))?;
                tell(&format!("pad{n}:raw:0220011c0100534f704f00005e04ea0205000000010000000100010001000100"));
                x.expect(m.name, slot, NEUTRAL)?;
                check!(ask(&format!("pad{n}:out:{}", outs + 1))?.starts_with("1 0a20"), "{}: not started again after a reset", m.name);
            }
        }
        Ok(())
    })
}
