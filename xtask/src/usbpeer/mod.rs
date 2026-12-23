//! USB devices the harness plays itself, as [`crate::netpeer`] plays a
//! network: QEMU's `usb-redir` device brings the transfers of the guest's
//! driver over a socket on 127.0.0.1 to a [`Peer`], which asks a [`Device`]
//! for the answers. QEMU has no gamepad of its own.
//!
//! The protocol (usbredir 0.7) is written from its public description. A
//! packet is a type, a length and an id, each 32 bits (the id 64 bits once
//! both sides said they can), then its body, all little-endian. Both sides
//! begin with a hello that carries their capabilities.
//!
//! | Here now | Piece 9 adds |
//! | --- | --- |
//! | the listener, the hello, [`Device`], injection specs and the state they make | everything after the hello: announcing the device, control and interrupt transfers, faults, unplugging, HID pads |
//!
//! [`xbox`] (piece 10) has the Xbox controllers.
//!
//! What the planning session's trial learnt: QEMU's xHCI refuses the device
//! unless the peer can do [`CAP_MAX_PACKET`], [`CAP_64_BIT_IDS`] and
//! [`CAP_32_BIT_BULK`]; after QEMU's hello it wants, in this order,
//! interface information (type 4), endpoint information (type 5: 32
//! types, intervals, interfaces and 16-bit packet sizes, OUT endpoints
//! first) and the connection (type 1); `set_configuration` (6) is answered
//! with 8, `start_interrupt_receiving` (15) and its stop (16) with 17,
//! control transfers are type 100, interrupt packets type 103.

// No run plays a USB device yet: piece 9 takes this line out.
#![allow(dead_code)]

pub mod xbox;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

/// Capability bits of the hello.
const CAP_CONNECT_VERSION: u32 = 1 << 1;
const CAP_DISCONNECT_ACK: u32 = 1 << 3;
const CAP_MAX_PACKET: u32 = 1 << 4;
const CAP_64_BIT_IDS: u32 = 1 << 5;
const CAP_32_BIT_BULK: u32 = 1 << 6;
const CAPABILITIES: u32 = CAP_CONNECT_VERSION | CAP_DISCONNECT_ACK | CAP_MAX_PACKET | CAP_64_BIT_IDS | CAP_32_BIT_BULK;

const HELLO: u32 = 0;
/// The hello's body: a version text of 64 bytes, then capabilities.
const VERSION_BYTES: usize = 64;
/// More than any packet of a device here: a longer one is refused.
const LONGEST: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speed {
    Low,
    Full,
    High,
}

/// A device's descriptors as the wire has them.
pub struct Descriptors {
    pub device: [u8; 18],
    /// The configuration with its interfaces, class descriptors and
    /// endpoints.
    pub configuration: Vec<u8>,
    /// The strings from index 1.
    pub strings: Vec<String>,
}

/// The eight bytes that begin a control transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    pub request_type: u8,
    pub request: u8,
    pub value: u16,
    pub index: u16,
    pub length: u16,
}

/// The endpoint refused the transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stall;

/// One device. The peer calls it from its own thread, a call at a time.
pub trait Device: Send {
    fn speed(&self) -> Speed {
        Speed::Full
    }

    fn descriptors(&self) -> Descriptors;

    /// A control transfer the peer does not answer from
    /// [`Device::descriptors`] itself: class and vendor requests, and
    /// descriptors of the interface (a HID report descriptor). `data` is
    /// what the host sent; the answer is what it reads.
    fn control(&mut self, setup: Setup, data: &[u8]) -> Result<Vec<u8>, Stall>;

    /// The next report on IN endpoint `endpoint` (0x81 and up), if one
    /// waits.
    fn interrupt_in(&mut self, endpoint: u8) -> Option<Vec<u8>>;

    /// What the host sent to OUT endpoint `endpoint`: rumble, lights.
    fn interrupt_out(&mut self, endpoint: u8, data: &[u8]) -> Result<(), Stall>;

    /// The controls were moved: the device queues the reports that say so.
    fn moved(&mut self, state: &PadState);
}

/// A device on its socket.
pub struct Peer {
    /// Which device (0, 1, ...): `pad0` in injection specs, `usbpeer0` in
    /// QEMU.
    pub number: usize,
    port: u16,
    device: Arc<Mutex<Box<dyn Device>>>,
    state: PadState,
    /// QEMU's version and capabilities, once it said hello, or why the
    /// connection ended.
    hello: Arc<Mutex<Option<Result<(String, u32), String>>>>,
}

impl Peer {
    /// Listens for QEMU on 127.0.0.1 (never the wildcard address: the
    /// host's firewall would ask about it), on a port the system chooses.
    pub fn listen(number: usize, device: Box<dyn Device>) -> Result<Peer, String> {
        let error = |e: std::io::Error| format!("USB peer {number}: listening: {e}");
        let listener = TcpListener::bind("127.0.0.1:0").map_err(error)?;
        let port = listener.local_addr().map_err(error)?.port();
        let hello = Arc::new(Mutex::new(None));
        let said = hello.clone();
        thread::spawn(move || {
            let result = listener.accept().map_err(|e| e.to_string()).and_then(|(mut s, _)| exchange_hello(&mut s));
            // Piece 9: goes on from here with `device`. Until then the
            // connection closes and the guest sees no device.
            *said.lock().unwrap() = Some(result);
        });
        Ok(Peer { number, port, device: Arc::new(Mutex::new(device)), state: PadState::default(), hello })
    }

    /// QEMU's arguments for this device on port `usb_port` of the
    /// controller `xhci` ([`crate::qemu::usb_args`]).
    pub fn qemu_args(&self, usb_port: &str) -> Vec<String> {
        let id = format!("usbpeer{}", self.number);
        vec![
            "-chardev".into(),
            format!("socket,id={id}-link,host=127.0.0.1,port={}", self.port),
            "-device".into(),
            format!("usb-redir,id={id},bus=xhci.0,port={usb_port},chardev={id}-link"),
        ]
    }

    /// Moves a control of this device.
    pub fn inject(&mut self, change: Change) {
        self.state.apply(change);
        self.device.lock().unwrap().moved(&self.state);
    }
}

/// Sends our hello and reads the other side's: its version text and
/// capabilities.
fn exchange_hello(s: &mut TcpStream) -> Result<(String, u32), String> {
    s.set_nodelay(true).ok();
    let mut body = [0u8; VERSION_BYTES + 4];
    body[..12].copy_from_slice(b"opos usbpeer");
    body[VERSION_BYTES..].copy_from_slice(&CAPABILITIES.to_le_bytes());
    s.write_all(&packet(HELLO, 0, &body, false)).map_err(|e| format!("sending the hello: {e}"))?;
    let (kind, _, body) = read_packet(s, false)?;
    if kind != HELLO || body.len() < VERSION_BYTES {
        return Err(format!("QEMU began with packet {kind} of {} bytes, not a hello", body.len()));
    }
    let version = String::from_utf8_lossy(&body[..VERSION_BYTES]).trim_end_matches('\0').to_string();
    let capabilities = body.get(VERSION_BYTES..VERSION_BYTES + 4).map_or(0, |c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]));
    Ok((version, capabilities))
}

/// A packet's bytes; `wide` when both sides can do 64-bit ids.
fn packet(kind: u32, id: u64, body: &[u8], wide: bool) -> Vec<u8> {
    let mut p = Vec::with_capacity(16 + body.len());
    p.extend(kind.to_le_bytes());
    p.extend((body.len() as u32).to_le_bytes());
    p.extend(&id.to_le_bytes()[..if wide { 8 } else { 4 }]);
    p.extend(body);
    p
}

/// The next packet: its type, id and body.
fn read_packet(s: &mut impl Read, wide: bool) -> Result<(u32, u64, Vec<u8>), String> {
    let mut head = [0u8; 16];
    let error = |e: std::io::Error| format!("reading a packet: {e}");
    s.read_exact(&mut head[..if wide { 16 } else { 12 }]).map_err(error)?;
    let word = |o: usize| u32::from_le_bytes([head[o], head[o + 1], head[o + 2], head[o + 3]]);
    let (kind, length) = (word(0), word(4) as usize);
    if length > LONGEST {
        return Err(format!("packet {kind} says it has {length} bytes"));
    }
    let mut body = vec![0; length];
    s.read_exact(&mut body).map_err(error)?;
    // The upper half stays 0 when ids have 32 bits.
    Ok((kind, u64::from(word(8)) | u64::from(word(12)) << 32, body))
}

/// A digital control, by its name in injection specs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Up,
    Down,
    Left,
    Right,
    Start,
    Back,
    LeftStick,
    RightStick,
    LeftShoulder,
    RightShoulder,
    Guide,
    A,
    B,
    X,
    Y,
}

impl Button {
    const NAMES: [(&'static str, Button); 15] = [
        ("up", Button::Up),
        ("down", Button::Down),
        ("left", Button::Left),
        ("right", Button::Right),
        ("start", Button::Start),
        ("back", Button::Back),
        ("ls", Button::LeftStick),
        ("rs", Button::RightStick),
        ("lb", Button::LeftShoulder),
        ("rb", Button::RightShoulder),
        ("guide", Button::Guide),
        ("a", Button::A),
        ("b", Button::B),
        ("x", Button::X),
        ("y", Button::Y),
    ];

    /// Its XINPUT_GAMEPAD_* bit (0x0400 for the guide button), as
    /// `win/abi/src/pads.rs` has them.
    pub fn bit(self) -> u16 {
        match self {
            Button::Up => 0x0001,
            Button::Down => 0x0002,
            Button::Left => 0x0004,
            Button::Right => 0x0008,
            Button::Start => 0x0010,
            Button::Back => 0x0020,
            Button::LeftStick => 0x0040,
            Button::RightStick => 0x0080,
            Button::LeftShoulder => 0x0100,
            Button::RightShoulder => 0x0200,
            Button::Guide => 0x0400,
            Button::A => 0x1000,
            Button::B => 0x2000,
            Button::X => 0x4000,
            Button::Y => 0x8000,
        }
    }
}

/// An analogue control: the sticks from -32768 to 32767 (right and up are
/// positive), the triggers from 0 to 255.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    LeftTrigger,
    RightTrigger,
}

impl Axis {
    const NAMES: [(&'static str, Axis); 6] =
        [("lx", Axis::LeftX), ("ly", Axis::LeftY), ("rx", Axis::RightX), ("ry", Axis::RightY), ("lt", Axis::LeftTrigger), ("rt", Axis::RightTrigger)];

    fn range(self) -> std::ops::RangeInclusive<i32> {
        match self {
            Axis::LeftTrigger | Axis::RightTrigger => 0..=255,
            _ => -32768..=32767,
        }
    }
}

/// One control moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Button { button: Button, down: bool },
    Axis { axis: Axis, value: i32 },
}

/// One token of an injection spec: which pad, and what moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inject {
    pub pad: usize,
    pub change: Change,
}

/// Reads one token, the guest's `OPOS-INJECT` lines may have several with
/// spaces between:
/// * `pad<n>:<button>:down`, `pad<n>:<button>:up` ([`Button::NAMES`]);
/// * `pad<n>:<axis>:<value>` ([`Axis::NAMES`], within the axis's range).
pub fn parse_inject(token: &str) -> Result<Inject, String> {
    let bad = |why: &str| format!("bad controller token {token:?}: {why}");
    let parts: Vec<&str> = token.split(':').collect();
    let [pad, control, value] = parts[..] else { return Err(bad("not pad<n>:<control>:<value>")) };
    let pad = pad.strip_prefix("pad").and_then(|n| n.parse().ok()).ok_or_else(|| bad("no pad<n>"))?;
    let change = if let Some((_, button)) = Button::NAMES.iter().find(|(n, _)| *n == control) {
        let down = match value {
            "down" => true,
            "up" => false,
            _ => return Err(bad("a button goes `down` or `up`")),
        };
        Change::Button { button: *button, down }
    } else if let Some((_, axis)) = Axis::NAMES.iter().find(|(n, _)| *n == control) {
        let value = value.parse().ok().filter(|v| axis.range().contains(v)).ok_or_else(|| bad("the value is out of the axis's range"))?;
        Change::Axis { axis: *axis, value }
    } else {
        return Err(bad("no such button or axis"));
    };
    Ok(Inject { pad, change })
}

/// Where a pad's controls are: every kind of pad makes its reports from
/// this, so that the same specs give the same state in OpOS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PadState {
    /// XINPUT_GAMEPAD_* bits.
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub left_x: i16,
    pub left_y: i16,
    pub right_x: i16,
    pub right_y: i16,
}

impl PadState {
    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Button { button, down: true } => self.buttons |= button.bit(),
            Change::Button { button, down: false } => self.buttons &= !button.bit(),
            // In range: parse_inject saw to it.
            Change::Axis { axis, value } => match axis {
                Axis::LeftX => self.left_x = value as i16,
                Axis::LeftY => self.left_y = value as i16,
                Axis::RightX => self.right_x = value as i16,
                Axis::RightY => self.right_y = value as i16,
                Axis::LeftTrigger => self.left_trigger = value as u8,
                Axis::RightTrigger => self.right_trigger = value as u8,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn injection_specs_are_read() {
        let button = |button, down| Change::Button { button, down };
        let axis = |axis, value| Change::Axis { axis, value };
        for (token, pad, change) in [
            ("pad0:a:down", 0, button(Button::A, true)),
            ("pad3:down:up", 3, button(Button::Down, false)),
            ("pad12:guide:down", 12, button(Button::Guide, true)),
            ("pad0:lx:-32768", 0, axis(Axis::LeftX, -32768)),
            ("pad1:ry:32767", 1, axis(Axis::RightY, 32767)),
            ("pad0:rt:255", 0, axis(Axis::RightTrigger, 255)),
        ] {
            assert_eq!(parse_inject(token), Ok(Inject { pad, change }), "{token}");
        }
        for bad in ["", "pad0", "pad0:a", "pad:a:down", "pad-1:a:down", "0:a:down", "pad0:a:1", "pad0:c:down", "pad0:lx:down", "pad0:lx:32768", "pad0:lt:-1", "pad0:rt:256", "pad0:a:down:up", "key:a:down"] {
            assert!(parse_inject(bad).is_err(), "{bad:?} was accepted");
        }
    }

    #[test]
    fn changes_add_up_to_a_state() {
        let mut s = PadState::default();
        for t in ["pad0:a:down", "pad0:up:down", "pad0:lt:9", "pad0:a:up", "pad0:y:down", "pad0:ly:-5"] {
            s.apply(parse_inject(t).unwrap().change);
        }
        assert_eq!(s, PadState { buttons: 0x8001, left_trigger: 9, left_y: -5, ..PadState::default() });
        // Every button has a bit of its own.
        assert_eq!(Button::NAMES.iter().fold(0u32, |sum, (_, b)| sum + u32::from(b.bit())), 0xF7FF);
    }

    /// A device that does nothing.
    struct Idle;

    impl Device for Idle {
        fn descriptors(&self) -> Descriptors {
            Descriptors { device: [0; 18], configuration: Vec::new(), strings: Vec::new() }
        }
        fn control(&mut self, _: Setup, _: &[u8]) -> Result<Vec<u8>, Stall> {
            Err(Stall)
        }
        fn interrupt_in(&mut self, _: u8) -> Option<Vec<u8>> {
            None
        }
        fn interrupt_out(&mut self, _: u8, _: &[u8]) -> Result<(), Stall> {
            Err(Stall)
        }
        fn moved(&mut self, _: &PadState) {}
    }

    #[test]
    fn hellos_are_exchanged() {
        let peer = Peer::listen(2, Box::new(Idle)).unwrap();
        let args = peer.qemu_args("4");
        assert_eq!(args[1], format!("socket,id=usbpeer2-link,host=127.0.0.1,port={}", peer.port));
        assert_eq!(args[3], "usb-redir,id=usbpeer2,bus=xhci.0,port=4,chardev=usbpeer2-link");
        // We play QEMU.
        let mut s = TcpStream::connect(("127.0.0.1", peer.port)).unwrap();
        let (kind, id, body) = read_packet(&mut s, false).unwrap();
        assert_eq!((kind, id, body.len()), (HELLO, 0, 68));
        assert_eq!(body[64..], 0x7Au32.to_le_bytes());
        let mut hello = [0u8; 68];
        hello[..4].copy_from_slice(b"qemu");
        hello[64..].copy_from_slice(&0xFFu32.to_le_bytes());
        s.write_all(&packet(HELLO, 0, &hello, false)).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while peer.hello.lock().unwrap().is_none() && Instant::now() < end {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(*peer.hello.lock().unwrap(), Some(Ok(("qemu".to_string(), 0xFF))));
    }

    #[test]
    fn packets_have_either_width_of_id() {
        for wide in [false, true] {
            let id = if wide { 0x1_2345_6789 } else { 0x2345_6789 };
            let p = packet(103, id, b"report", wide);
            assert_eq!(p.len(), if wide { 22 } else { 18 });
            assert_eq!(read_packet(&mut &p[..], wide), Ok((103, id, b"report".to_vec())));
        }
        assert!(read_packet(&mut &packet(1, 0, &[], false)[..11], false).is_err());
        assert!(read_packet(&mut &[1, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0][..], false).is_err());
    }
}
