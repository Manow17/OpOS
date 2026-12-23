//! Xbox controllers as Microsoft's documents describe them ([MS-XUSBI],
//! [MS-GIPUSB]): their descriptors, their side of the conversation and
//! their motors. The packets are `opos-xbox`'s, whose own tests compare
//! them with the documents byte by byte.

use super::State;
use super::device::{Describe, Model, Packet};
use super::redir::Setup;
use opos_xbox::{State as Controls, button, gip, xusb};

/// The controller called `name` in `padN:plug:<name>`:
///
/// | Name | What it is |
/// | --- | --- |
/// | `xbox360` | a wired Xbox 360 pad |
/// | `xbox360kbd` | one with a second interface after the pad's: a boot keyboard, whose keys are never pressed |
/// | `xbox360w` | the receiver of wireless ones, with a pad in the first of its four places (`padN:raw:0800` turns it off, `raw:0880` on) |
/// | `xboxone` | an Xbox One pad |
/// | `xboxseries` | one with a share button, whose reports are longer |
pub fn model(name: &str) -> Option<Box<dyn Model>> {
    Some(match name {
        "xbox360" => Box::new(Wired { keyboard: false, motors: (0, 0) }),
        "xbox360kbd" => Box::new(Wired { keyboard: true, motors: (0, 0) }),
        "xbox360w" => Box::new(Receiver { motors: (0, 0) }),
        "xboxone" => Box::new(Gip::new(false)),
        "xboxseries" => Box::new(Gip::new(true)),
        _ => return None,
    })
}

const MICROSOFT: u16 = 0x045E;

fn controls(s: &State) -> Controls {
    Controls {
        buttons: s.buttons,
        left_trigger: s.left_trigger,
        right_trigger: s.right_trigger,
        left_x: s.left_x,
        left_y: s.left_y,
        right_x: s.right_x,
        right_y: s.right_y,
    }
}

/// A device descriptor: USB 2.0, version 1.14, strings 1 to 3, one
/// configuration.
fn device(class: [u8; 3], max_packet0: u8, product: u16) -> [u8; 18] {
    let ([v0, v1], [p0, p1]) = (MICROSOFT.to_le_bytes(), product.to_le_bytes());
    [18, 1, 0, 2, class[0], class[1], class[2], max_packet0, v0, v1, p0, p1, 0x14, 1, 1, 2, 3, 1]
}

/// A configuration descriptor around its interfaces' ones: bus powered,
/// remote wakeup, 500 mA.
fn configuration(interfaces: &[Vec<u8>]) -> Vec<u8> {
    let body = interfaces.concat();
    let [l0, l1] = (body.len() as u16 + 9).to_le_bytes();
    [&[9, 2, l0, l1, interfaces.len() as u8, 1, 0, 0xA0, 250][..], &body].concat()
}

/// An interface with an interrupt IN and an interrupt OUT endpoint, and
/// `extra` between its descriptor and theirs. `ends`: address and polling
/// interval.
fn interface(number: u8, class: [u8; 3], extra: &[u8], max_packet: u8, ends: [(u8, u8); 2]) -> Vec<u8> {
    let mut d = vec![9, 4, number, 0, 2, class[0], class[1], class[2], 0];
    d.extend(extra);
    for (address, interval) in ends {
        d.extend([7, 5, address, 3, max_packet, 0, interval]);
    }
    d
}

/// A motor of 256 speeds, in XInput's 65536.
fn wide(speed: u8) -> u16 {
    u16::from(speed) * 257
}

// --------------------------------------------------------- Xbox 360 ----

struct Wired {
    /// It is a keyboard too, in interface 1.
    keyboard: bool,
    motors: (u8, u8),
}

/// The keyboard's report descriptor: the boot protocol's eight modifiers, a
/// byte for nothing and an array of six keys.
const KEYBOARD: &[u8] = &[
    0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, //
    0x75, 0x08, 0x95, 0x01, 0x81, 0x03, 0x19, 0x00, 0x29, 0x65, 0x25, 0x65, 0x95, 0x06, 0x81, 0x00, 0xC0,
];

impl Model for Wired {
    /// Tables 13, 14 and 45 to 48.
    fn describe(&self) -> Describe {
        let reports = [0x11, 0x21, 0, 1, 1, 0x25, 0x81, 0x14, 0, 0, 0, 0, 0x13, 0x02, 0x08, 0, 0];
        let class = [xusb::CLASS, xusb::SUBCLASS, xusb::PROTOCOL_WIRED];
        let mut interfaces = vec![interface(0, class, &reports, 32, [(0x81, 4), (0x02, 8)])];
        if self.keyboard {
            // HID, boot, keyboard: its HID descriptor and an IN endpoint.
            let hid = [9, 0x21, 0x11, 1, 0, 1, 0x22, KEYBOARD.len() as u8, 0];
            interfaces.push([&[9, 4, 1, 0, 1, 3, 1, 1, 0][..], &hid, &[7, 5, 0x83, 3, 8, 0, 10]].concat());
        }
        Describe {
            device: device([0xFF; 3], 8, 0x028E),
            configuration: configuration(&interfaces),
            strings: vec!["OpOS Test", "Harness Xbox 360 pad", "1"],
            report: Vec::new(),
        }
    }

    fn report(&mut self, state: &State) -> Vec<Packet> {
        vec![Packet { endpoint: 0x81, data: xusb::device::controls(&controls(state)).to_vec() }]
    }

    fn output(&mut self, _endpoint: u8, data: &[u8]) -> Vec<Packet> {
        if let Ok(xusb::device::Output::Motors { big, small }) = xusb::device::output(data) {
            self.motors = (big, small);
        }
        Vec::new()
    }

    /// The keyboard's: its report descriptor, SET_IDLE and SET_PROTOCOL.
    fn control(&mut self, setup: &Setup, _data: &[u8]) -> Option<Vec<u8>> {
        if !self.keyboard || setup.index != 1 {
            return None;
        }
        match (setup.request_type, setup.request) {
            (0x81, 6) if setup.value == 0x2200 => Some(KEYBOARD.to_vec()),
            (0x21, 0x0A | 0x0B) => Some(Vec::new()),
            _ => None,
        }
    }

    fn rumble(&self) -> Option<(u16, u16)> {
        Some((wide(self.motors.0), wide(self.motors.1)))
    }
}

/// The receiver without its voice interfaces, which carry headsets.
struct Receiver {
    motors: (u8, u8),
}

/// The first place's endpoints.
const PLACE_IN: u8 = 0x81;
const PLACE_OUT: u8 = 0x02;

impl Model for Receiver {
    /// Tables 22, 23 and 94 to 97.
    fn describe(&self) -> Describe {
        let place = |n: u8| {
            let (input, output) = (PLACE_IN + 2 * n, PLACE_OUT + 2 * n);
            let reports = [0x14, 0x22, 0, 1, 0x13, input, 0x1D, 0, 0x1C, 1, 2, 8, 0x13, output, 0x0C, 0, 0x0C, 1, 2, 8];
            let class = [xusb::CLASS, xusb::SUBCLASS, xusb::PROTOCOL_WIRELESS];
            interface(n, class, &reports, 32, [(input, 1), (output, 8)])
        };
        let mut device = device([0xFF; 3], 8, 0x0291);
        device[14..17].fill(0); // no strings
        Describe { device, configuration: configuration(&[0, 1, 2, 3].map(place)), strings: Vec::new(), report: Vec::new() }
    }

    fn report(&mut self, state: &State) -> Vec<Packet> {
        vec![Packet { endpoint: PLACE_IN, data: xusb::wireless::device::controls(&controls(state)).to_vec() }]
    }

    fn output(&mut self, endpoint: u8, data: &[u8]) -> Vec<Packet> {
        use xusb::wireless::device::{Output, connection, link, output};
        let here = endpoint == PLACE_OUT;
        let answer = |data: &[u8]| Packet { endpoint: 0x80 | (endpoint - 1), data: data.to_vec() };
        match output(data) {
            Ok(Output::Motors { big, small }) if here => self.motors = (big, small),
            Ok(Output::Query) if here => return vec![answer(&connection(true)), answer(&link(MICROSOFT, 1))],
            Ok(Output::Query) => return vec![answer(&connection(false))],
            _ => {}
        }
        Vec::new()
    }

    fn rumble(&self) -> Option<(u16, u16)> {
        Some((wide(self.motors.0), wide(self.motors.1)))
    }
}

// ---------------------------------------------- Xbox One and Series ----

struct Gip {
    /// It has a share button.
    share: bool,
    /// The host said START: until then it only says Hello.
    started: bool,
    /// What it told last.
    told: State,
    /// Of the last system message, and of the last vendor's.
    sequences: (u8, u8),
    /// The vibration motors' speeds in percent.
    motors: (u8, u8),
}

impl Gip {
    fn new(share: bool) -> Gip {
        Gip { share, started: false, told: State::default(), sequences: (0, 0), motors: (0, 0) }
    }

    fn product(&self) -> u16 {
        if self.share { 0x0B12 } else { 0x02EA }
    }

    fn system(&mut self) -> u8 {
        self.sequences.0 = gip::next(self.sequences.0);
        self.sequences.0
    }

    fn vendor(&mut self) -> u8 {
        self.sequences.1 = gip::next(self.sequences.1);
        self.sequences.1
    }

    fn hello(&mut self) -> Vec<Packet> {
        (self.started, self.told) = (false, State::default());
        let hello = gip::Hello {
            device: 0x0000_4F70_4F53_0001,
            vendor: MICROSOFT,
            product: self.product(),
            firmware: [5, 0, 1, 0],
            hardware: [1, 0],
            radio: [1, 0],
            security: [1, 0],
            protocol: [1, 0],
        };
        let sequence = self.system();
        vec![packet(&gip::hello(sequence, &hello))]
    }
}

fn packet(data: &[u8]) -> Packet {
    Packet { endpoint: 0x81, data: data.to_vec() }
}

impl Model for Gip {
    /// Tables 7 to 11.
    fn describe(&self) -> Describe {
        let class = [0xFF, 0x47, 0xD0];
        Describe {
            device: device(class, 64, self.product()),
            configuration: configuration(&[interface(0, class, &[], 64, [(0x01, 4), (0x81, 4)])]),
            strings: vec!["OpOS Test", if self.share { "Harness Xbox Series pad" } else { "Harness Xbox One pad" }, "00004F704F530001"],
            report: Vec::new(),
        }
    }

    fn polled(&mut self, _endpoint: u8) -> Vec<Packet> {
        if self.started { Vec::new() } else { self.hello() }
    }

    /// The guide button has a message of its own; one that only moved it
    /// brings no input report.
    fn report(&mut self, state: &State) -> Vec<Packet> {
        if !self.started {
            return Vec::new();
        }
        let moved = State { buttons: state.buttons ^ self.told.buttons, ..*state };
        let only_guide = moved == State { buttons: button::GUIDE, ..self.told };
        self.told = *state;
        let mut packets = Vec::new();
        if moved.buttons & button::GUIDE != 0 {
            let sequence = self.system();
            packets.push(packet(&gip::guide(sequence, state.buttons & button::GUIDE != 0)));
        }
        if !only_guide {
            let sequence = self.vendor();
            let s = controls(state);
            packets.push(if self.share { packet(&gip::gamepad_share(sequence, &s, false)) } else { packet(&gip::gamepad(sequence, &s)) });
        }
        packets
    }

    fn output(&mut self, _endpoint: u8, data: &[u8]) -> Vec<Packet> {
        let mut answers = Vec::new();
        for m in gip::messages(data).map_while(Result::ok) {
            match gip::output(&m) {
                Ok(gip::Output::SetState(gip::START)) => {
                    self.started = true;
                    let sequence = self.system();
                    // Full power, on the cable.
                    answers.push(packet(&gip::status(sequence, 0x80)));
                }
                Ok(gip::Output::SetState(gip::RESET)) => {
                    self.motors = (0, 0);
                    answers.extend(self.hello());
                }
                Ok(gip::Output::SetState(gip::STOP | gip::QUIESCE | gip::OFF)) => self.started = false,
                Ok(gip::Output::Motors { duration: 0, .. }) => self.motors = (0, 0),
                Ok(gip::Output::Motors { mask, levels: [_, _, left, right], .. }) => {
                    if mask & 2 != 0 {
                        self.motors.0 = left;
                    }
                    if mask & 1 != 0 {
                        self.motors.1 = right;
                    }
                }
                _ => {}
            }
        }
        answers
    }

    fn rumble(&self) -> Option<(u16, u16)> {
        let wide = |percent: u8| (u32::from(percent) * 0xFFFF / 100) as u16;
        Some((wide(self.motors.0), wide(self.motors.1)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELD: State = State { buttons: 0x1101, left_trigger: 255, right_trigger: 1, left_x: -32768, left_y: 32767, right_x: 0, right_y: -1 };

    /// What the driver reads out of a pad's packets.
    fn gip_state(host: &mut gip::Host, pad: &mut dyn Model, packets: Vec<Packet>) -> Option<Controls> {
        let mut waiting = packets;
        while !waiting.is_empty() {
            let mut sent = Vec::new();
            for p in waiting.drain(..) {
                assert_eq!(p.endpoint, 0x81);
                host.packet(&p.data, &mut |d| sent.push(d.to_vec())).unwrap();
            }
            waiting = sent.iter().flat_map(|d| pad.output(1, d)).collect();
        }
        host.state()
    }

    #[test]
    fn configurations_are_as_long_as_they_say() {
        for (name, interfaces, endpoints) in [("xbox360", 1, 2), ("xbox360kbd", 2, 3), ("xbox360w", 4, 8), ("xboxone", 1, 2), ("xboxseries", 1, 2)] {
            let c = model(name).unwrap().describe().configuration;
            let (mut at, mut seen, mut ends) = (0, 0, Vec::new());
            while at < c.len() {
                match c[at + 1] {
                    4 => seen += 1,
                    5 => ends.push(c[at + 2]),
                    _ => {}
                }
                at += usize::from(c[at]);
            }
            assert_eq!((at, usize::from(c[2]), usize::from(c[4])), (c.len(), c.len(), interfaces), "{name}");
            assert_eq!((seen, ends.len()), (interfaces, endpoints), "{name}");
            let all = ends.len();
            ends.sort();
            ends.dedup();
            assert_eq!(ends.len(), all, "{name}: an endpoint twice");
        }
        assert!(model("xbox").is_none());
    }

    #[test]
    fn a_wired_360_pad() {
        let mut p = model("xbox360").unwrap();
        assert_eq!(xusb::subtype(&p.describe().configuration, 0), Some(1));
        assert_eq!(xusb::input(&p.report(&HELD)[0].data), Ok(xusb::Input::Controls(controls(&HELD))));
        assert_eq!(p.rumble(), Some((0, 0)));
        p.output(2, &xusb::rumble(0xFFFF, 0x4040));
        assert_eq!(p.rumble(), Some((0xFFFF, 0x4040)));
        p.output(2, &[1, 3, 0]); // its lights
        assert_eq!(p.rumble(), Some((0xFFFF, 0x4040)));
    }

    #[test]
    fn a_receiver_with_one_pad() {
        use xusb::wireless::{Input, QUERY, input, rumble};
        let mut p = model("xbox360w").unwrap();
        let first = p.output(2, &QUERY);
        assert!(first.iter().all(|p| p.endpoint == 0x81));
        let read: Vec<_> = first.iter().map(|p| input(&p.data)).collect();
        assert_eq!(read, [Ok(Input::Connection { pad: true, voice: false }), Ok(Input::Link { vendor: MICROSOFT, subtype: 1 })]);
        for place in 1..4 {
            let none = p.output(2 + 2 * place, &QUERY);
            assert_eq!(none, [Packet { endpoint: 0x81 + 2 * place, data: vec![8, 0] }]);
        }
        assert_eq!(input(&p.report(&HELD)[0].data), Ok(Input::Controls(controls(&HELD))));
        p.output(4, &rumble(0xFFFF, 0xFFFF)); // of a pad that is not there
        assert_eq!(p.rumble(), Some((0, 0)));
        p.output(2, &rumble(0, 0xFFFF));
        assert_eq!(p.rumble(), Some((0, 0xFFFF)));
    }

    #[test]
    fn gip_pads_wait_for_the_start() {
        for name in ["xboxone", "xboxseries"] {
            let mut p = model(name).unwrap();
            let mut host = gip::Host::new();
            assert!(p.report(&HELD).is_empty(), "a report before the start");
            let hello = p.polled(0x81);
            assert_eq!(gip_state(&mut host, &mut *p, hello), None);
            assert!(host.ready());
            let packets = p.report(&HELD);
            assert_eq!(gip_state(&mut host, &mut *p, packets), Some(controls(&HELD)), "{name}");
            // The guide button, alone and with the others.
            for (buttons, count) in [(0x1501, 1), (0x0400, 1), (0x1000, 2), (0x1000, 1)] {
                let s = State { buttons, ..HELD };
                let packets = p.report(&s);
                assert_eq!(packets.len(), count, "{buttons:#x}");
                assert_eq!(gip_state(&mut host, &mut *p, packets), Some(controls(&s)), "{name}");
            }
            p.output(1, &gip::rumble(1, 0xFFFF, 0));
            assert_eq!(p.rumble(), Some((0xFFFF, 0)));
            p.output(1, &gip::rumble(2, 0, 0));
            assert_eq!(p.rumble(), Some((0, 0)));
            // A reset: Hello again, and silence until it is answered.
            assert_eq!(p.output(1, &gip::set_state(9, gip::RESET)).len(), 1);
            assert!(p.report(&HELD).is_empty());
        }
    }
}
