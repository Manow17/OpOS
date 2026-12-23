//! The harness's USB devices: game controllers it plays itself over QEMU's
//! `usb-redir`, one local socket each, as [`crate::netpeer`] plays a
//! network. QEMU has no gamepad of its own, and the host gets no driver.
//!
//! [`Pads::qemu_args`] adds [`PADS`] `usb-redir` devices to the xHCI
//! controller of [`crate::qemu::usb_args`]. Nothing is on them until a test
//! plugs a device in, so other tests see no difference. The guest asks with
//! `OPOS-INJECT <spec>` lines, whose tokens for pad N (0 to 8) are done in
//! order:
//!
//! | Token | What happens |
//! | --- | --- |
//! | `padN:plug:<model>` | a device of that model ([`pad::KINDS`], [`xbox`]) appears, everything released |
//! | `padN:unplug` | it disappears |
//! | `padN:<button>:down`, `:up`, `padN:<button>` | `a b x y lb rb back start ls rs guide up down left right`; without a direction: pressed in one report, released in the next |
//! | `padN:lx:<v>`, `ly`, `rx`, `ry` | a stick, -32768 to 32767, right and up positive |
//! | `padN:lt:<v>`, `rt` | a trigger, 0 to 255 |
//! | `padN:neutral` | everything released |
//! | `padN:raw:<hex>` | exactly these bytes as a report |
//! | `padN:burst:<n>` | n reports at once, the last with the controls as they are |
//! | `padN:stall:in` | after the reports before it, the IN endpoint is halted until the host clears it |
//! | `padN:fail:in` | one failed transaction on it |
//! | `padN:stall:out[:n]`, `padN:stall:control[:n]` | the next n (1) OUT packets or control requests are stalled |
//! | `padN:hang:out`, `padN:hang:control` | they get no answer |
//! | `padN:resume:out`, `padN:resume:control` | the fault ends, and what waited is answered |
//!
//! Controls named one after the other for the same pad go into one report.
//!
//! What a device got is asked with an `OPOS-USBPEER <question>` line and
//! typed back on the serial port as `usbpeer: <answer> |<its length>`; a
//! guest that gets it garbled asks again, since a question changes nothing:
//!
//! | Question | Answer |
//! | --- | --- |
//! | `padN:out:<n>` | the nth packet (from 0) since it was plugged in, waited for: `<endpoint> <hex>`, or `none` |
//! | `padN:outs` | how many there were |
//! | `padN:rumble` | what the motors do: `<low> <high>`, 0 to 65535, or `none` |
//! | `padN:rumble:<low>:<high>` | the same, once they do this (or after 20 s) |
//! | `padN:polled` | `yes` once the host polls it (`no` after 20 s) |
//! | `padN:halts` | how often the host cleared a halted endpoint |
//!
//! A program, which has no serial port, says what it expects instead:
//! `OPOS-USBPEER <question> = <answer>` ([`Pads::check`], in the steps of
//! [`crate::sound`]).
//!
//! [`redir`] has the protocol's packets, [`device`] what every device does
//! and the [`device::Model`] trait, [`pad`] the HID pads.

pub mod device;
pub mod pad;
pub mod redir;
pub mod xbox;

use device::{Device, Model};

/// Devices a run has: one more than the guest has slots for controllers.
pub const PADS: usize = 9;

/// The first one's port on the controller `xhci`; the devices of
/// [`crate::qemu::USB_DEVICES`] are on those before.
pub const FIRST_PORT: usize = 6;

/// A controller's controls, in XInput's terms.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// XINPUT_GAMEPAD_* bits, 0x0400 the guide button.
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    /// Right and up are positive.
    pub left_x: i16,
    pub left_y: i16,
    pub right_x: i16,
    pub right_y: i16,
}

const BUTTONS: [(&str, u16); 15] = [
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

fn model(name: &str) -> Option<Box<dyn Model>> {
    pad::model(name).or_else(|| xbox::model(name))
}

/// One control and its new value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Button(u16, bool),
    LeftX(i16),
    LeftY(i16),
    RightX(i16),
    RightY(i16),
    LeftTrigger(u8),
    RightTrigger(u8),
    Neutral,
}

impl Control {
    fn apply(self, s: &mut State) {
        match self {
            Control::Button(b, true) => s.buttons |= b,
            Control::Button(b, false) => s.buttons &= !b,
            Control::LeftX(v) => s.left_x = v,
            Control::LeftY(v) => s.left_y = v,
            Control::RightX(v) => s.right_x = v,
            Control::RightY(v) => s.right_y = v,
            Control::LeftTrigger(v) => s.left_trigger = v,
            Control::RightTrigger(v) => s.right_trigger = v,
            Control::Neutral => *s = State::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Action {
    Plug(String),
    Unplug,
    /// One report with these changes.
    Report(Vec<Control>),
    Raw(Vec<u8>),
    Burst(u32),
    StallIn,
    FailIn,
    /// The control pipe (else the OUT endpoints), and how many.
    Stall(bool, u32),
    Hang(bool),
    Resume(bool),
}

/// The actions of an injection spec, by pad.
fn parse(spec: &str) -> Result<Vec<(usize, Action)>, String> {
    let mut out: Vec<(usize, Action)> = Vec::new();
    // Whether the last action is a report more controls can go into.
    let mut open = false;
    for t in spec.split_whitespace() {
        let bad = || format!("bad USB peer token {t:?} in {spec:?}");
        let parts: Vec<&str> = t.split(':').collect();
        let pad = parts[0].strip_prefix("pad").and_then(|n| n.parse().ok()).filter(|&n: &usize| n < PADS).ok_or_else(bad)?;
        let button = |name: &str| BUTTONS.iter().find(|b| b.0 == name).map(|b| b.1);
        let pipe = |p: &str| ["out", "control"].iter().position(|q| *q == p).map(|i| i == 1);
        let stick = |v: &str| v.parse::<i16>().map_err(|_| bad());
        let trigger = |v: &str| v.parse::<u8>().map_err(|_| bad());
        let count = |v: &str| v.parse::<u32>().ok().filter(|n| (1..=100_000).contains(n)).ok_or_else(bad);
        let control = match parts[1..] {
            ["neutral"] => Some(Control::Neutral),
            ["lx", v] => Some(Control::LeftX(stick(v)?)),
            ["ly", v] => Some(Control::LeftY(stick(v)?)),
            ["rx", v] => Some(Control::RightX(stick(v)?)),
            ["ry", v] => Some(Control::RightY(stick(v)?)),
            ["lt", v] => Some(Control::LeftTrigger(trigger(v)?)),
            ["rt", v] => Some(Control::RightTrigger(trigger(v)?)),
            [b, d @ ("down" | "up")] => Some(Control::Button(button(b).ok_or_else(bad)?, d == "down")),
            _ => None,
        };
        if let Some(c) = control {
            match out.last_mut() {
                Some((p, Action::Report(list))) if open && *p == pad => list.push(c),
                _ => out.push((pad, Action::Report(vec![c]))),
            }
            open = true;
            continue;
        }
        open = false;
        let action = match parts[1..] {
            ["plug", name] => Action::Plug(name.into()),
            ["unplug"] => Action::Unplug,
            ["raw", hex] => Action::Raw(from_hex(hex).ok_or_else(bad)?),
            ["burst", n] => Action::Burst(count(n)?),
            ["stall", "in"] => Action::StallIn,
            ["fail", "in"] => Action::FailIn,
            ["stall", p] => Action::Stall(pipe(p).ok_or_else(bad)?, 1),
            ["stall", p, n] => Action::Stall(pipe(p).ok_or_else(bad)?, count(n)?),
            ["hang", p] => Action::Hang(pipe(p).ok_or_else(bad)?),
            ["resume", p] => Action::Resume(pipe(p).ok_or_else(bad)?),
            [b] => {
                let b = button(b).ok_or_else(bad)?;
                out.push((pad, Action::Report(vec![Control::Button(b, true)])));
                Action::Report(vec![Control::Button(b, false)])
            }
            _ => return Err(bad()),
        };
        out.push((pad, action));
    }
    Ok(out)
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    if !s.is_ascii() || s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

fn to_hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// The question in a guest's line, if it has one.
pub fn parse_question(line: &str) -> Option<&str> {
    Some(line.split_once("OPOS-USBPEER ")?.1.trim())
}

/// A run's devices.
pub struct Pads(Vec<Device>);

impl Pads {
    pub fn listen() -> Result<Pads, String> {
        Ok(Pads((0..PADS).map(|_| Device::listen()).collect::<Result<_, _>>()?))
    }

    /// QEMU arguments for the devices; they go after
    /// [`crate::qemu::usb_args`], whose controller they are on.
    pub fn qemu_args(&self) -> Vec<String> {
        let mut a = Vec::new();
        for (n, d) in self.0.iter().enumerate() {
            a.extend(["-chardev".into(), format!("socket,id=pad{n}-link,host=127.0.0.1,port={}", d.port)]);
            a.extend(["-device".into(), format!("usb-redir,id=pad{n},bus=xhci.0,port={},chardev=pad{n}-link,debug=1", FIRST_PORT + n)]);
        }
        a
    }

    /// Whether an injection spec is for these devices (else it is for
    /// QEMU's own: [`crate::qemu::Qmp::inject`]).
    pub fn takes(spec: &str) -> bool {
        spec.trim_start().strip_prefix("pad").is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit()))
    }

    pub fn inject(&self, spec: &str) -> Result<(), String> {
        for (n, action) in parse(spec)? {
            let d = &self.0[n];
            match action {
                Action::Plug(name) => model(&name).ok_or(format!("no USB device model {name:?}")).and_then(|m| d.plug(m)),
                Action::Unplug => d.unplug(),
                Action::Report(list) => d.update(|s| list.iter().for_each(|c| c.apply(s))),
                Action::Raw(data) => d.raw(data),
                Action::Burst(count) => d.burst(count),
                Action::StallIn => d.stall_in(),
                Action::FailIn => d.fail_in(),
                Action::Stall(control, count) => {
                    d.stall(control, count);
                    Ok(())
                }
                Action::Hang(control) => {
                    d.hang(control);
                    Ok(())
                }
                Action::Resume(control) => d.resume(control),
            }
            .map_err(|e| format!("USB peer, pad{n}: {e}"))?;
        }
        Ok(())
    }

    /// The line that answers `question`.
    pub fn answer(&self, question: &str) -> Result<String, String> {
        self.look(question).map(|a| format!("usbpeer: {a} |{}", a.len()))
    }

    /// An error unless `claim`, `<question> = <answer>`, is true.
    pub fn check(&self, claim: &str) -> Result<(), String> {
        let (question, want) = claim.split_once(" = ").ok_or_else(|| format!("bad USB peer claim {claim:?}"))?;
        let is = self.look(question)?;
        if is == want { Ok(()) } else { Err(format!("{question} is {is:?} instead of {want:?}")) }
    }

    fn look(&self, question: &str) -> Result<String, String> {
        let bad = || format!("bad USB peer question {question:?}");
        let parts: Vec<&str> = question.split(':').collect();
        let n = parts[0].strip_prefix("pad").and_then(|n| n.parse::<usize>().ok()).ok_or_else(bad)?;
        let d = self.0.get(n).ok_or_else(bad)?;
        let motors = |m: Option<(u16, u16)>| m.map_or("none".into(), |(low, high)| format!("{low} {high}"));
        Ok(match parts[1..] {
            ["out", k] => d.out(k.parse().map_err(|_| bad())?)?.map_or("none".into(), |(ep, data)| format!("{ep} {}", to_hex(&data))),
            ["outs"] => d.outs().to_string(),
            ["rumble"] => motors(d.rumble(None)?),
            ["rumble", low, high] => motors(d.rumble(Some((low.parse().map_err(|_| bad())?, high.parse().map_err(|_| bad())?)))?),
            ["polled"] => (if d.polled()? { "yes" } else { "no" }).into(),
            ["halts"] => d.halts_cleared().to_string(),
            _ => return Err(bad()),
        })
    }

    /// Reports sent over the whole run.
    pub fn reports(&self) -> u64 {
        self.0.iter().map(Device::reports).sum()
    }
}

#[cfg(test)]
mod tests;
