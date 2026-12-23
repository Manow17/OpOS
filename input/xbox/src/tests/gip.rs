//! The Gaming Input Protocol against the tables of MS-GIPUSB: the packets
//! below are written out from them, not made by the builders.

use crate::gip::*;
use crate::{Error, State, button};

/// Table 27, with the IDs of its example controller (table 1).
const HELLO_PACKET: [u8; 32] = [
    0x02, 0x20, 0x01, 0x1C, 0x7E, 0xED, 0x82, 0x48, 0x0F, 0xD6, 0x00, 0x00, 0x5E, 0x04, 0x00, 0x0B, //
    0x05, 0x00, 0x11, 0x00, 0x34, 0x12, 0x02, 0x00, 0x03, 0x04, 0x01, 0x00, 0x01, 0x00, 0x01, 0x00,
];
const HELLO_READ: Hello = Hello {
    device: 0x0000_D60F_4882_ED7E,
    vendor: 0x045E,
    product: 0x0B00,
    firmware: [5, 0x11, 0x1234, 2],
    hardware: [3, 4],
    radio: [1, 0],
    security: [1, 0],
    protocol: [1, 0],
};
/// Table 57: A and the left bumper, half and full triggers, the sticks at
/// four different places.
const REPORT_PACKET: [u8; 18] = [
    0x20, 0x00, 0x2A, 0x0E, 0x10, 0x10, 0x00, 0x02, 0xFF, 0x03, 0xFF, 0x7F, 0x00, 0x80, 0x01, 0x00, 0xFF, 0xFF,
];
const REPORT_READ: State = State {
    buttons: button::A | button::LEFT_SHOULDER,
    left_trigger: 128,
    right_trigger: 255,
    left_x: 32767,
    left_y: -32768,
    right_x: 1,
    right_y: -1,
};
/// Tables 29 and 30: a wired pad without a battery.
const STATUS_PACKET: [u8; 8] = [0x03, 0x20, 0x07, 0x04, 0x80, 0x01, 0x00, 0x00];
const START_PACKET: [u8; 5] = [0x05, 0x20, 0x01, 0x01, 0x00];
const LED_PACKET: [u8; 7] = [0x0A, 0x20, 0x02, 0x03, 0x00, 0x01, 0x14];

/// The one message of a packet.
fn one(packet: &[u8]) -> Result<Message<'_>, Error> {
    let mut all = messages(packet);
    let m = all.next().expect("a message");
    assert!(all.next().is_none(), "one message in {packet:02x?}");
    m
}

fn from_pad(packet: &[u8]) -> Result<Input<'_>, Error> {
    one(packet).and_then(|m| input(&m))
}

fn from_host(packet: &[u8]) -> Result<Output, Error> {
    one(packet).and_then(|m| output(&m))
}

/// The state of a plain input report.
fn state_of(packet: &[u8]) -> State {
    match from_pad(packet) {
        Ok(Input::Gamepad { state, rest: [] }) => state,
        other => panic!("{other:?}"),
    }
}

/// Gives `host` a packet; what it says of it, and what it sends.
fn give(host: &mut Host, packet: &[u8]) -> (Result<bool, Error>, Vec<Vec<u8>>) {
    let mut sent = Vec::new();
    let r = host.packet(packet, &mut |p| sent.push(p.to_vec()));
    (r, sent)
}

/// Random bytes (xorshift64).
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn state(&mut self) -> State {
        let (a, b) = (self.next(), self.next());
        State {
            buttons: a as u16 & button::ALL & !button::GUIDE,
            left_trigger: (a >> 16) as u8,
            right_trigger: (a >> 24) as u8,
            left_x: b as i16,
            left_y: (b >> 16) as i16,
            right_x: (b >> 32) as i16,
            right_y: (b >> 48) as i16,
        }
    }
}

// ------------------------------------------------------- the headers ----

#[test]
fn a_header_in_one_packet() {
    let m = Message { kind: STATUS, flags: SYSTEM, sequence: 7, part: Part::Whole, payload: &[0x80, 1, 0, 0] };
    assert_eq!(one(&STATUS_PACKET), Ok(m));
    // A length made longer by an extension byte of 0 is the same length.
    assert_eq!(one(&[0x03, 0x20, 0x07, 0x84, 0x00, 0x80, 1, 0, 0]), Ok(m));
}

/// Tables 21 to 25 and 38: the length may be the two-byte field, or the
/// total or offset.
#[test]
fn headers_of_fragments() {
    let packet = |header: &[u8], len: usize| [header, &vec![0xAB; len][..]].concat();
    let part = |header: &[u8], len: usize| {
        let p = packet(header, len);
        let m = one(&p).unwrap();
        assert_eq!((m.kind, m.sequence, m.payload), (METADATA, 9, &vec![0xAB; len][..]));
        assert_eq!(input(&m), Ok(Input::Other));
        m.part
    };
    // First fragments: 58 bytes of 100, and of 182 (54 + 1 * 128).
    assert_eq!(part(&[0x04, 0xF0, 9, 0xBA, 0x00, 100], 58), Part::First { total: 100 });
    assert_eq!(part(&[0x04, 0xF0, 9, 58, 0xB6, 0x01], 58), Part::First { total: 182 });
    // Middle ones at 58 and 116, the last at 174, and the completion.
    assert_eq!(part(&[0x04, 0xA0, 9, 0xBA, 0x00, 58], 58), Part::Next { offset: 58 });
    assert_eq!(part(&[0x04, 0xA0, 9, 58, 0xF4, 0x00], 58), Part::Next { offset: 116 });
    assert_eq!(part(&[0x04, 0xB0, 9, 8, 0xAE, 0x01], 8), Part::Next { offset: 174 });
    assert_eq!(part(&[0x04, 0xA0, 9, 0, 0xB6, 0x01], 0), Part::Next { offset: 182 });
    // A first fragment longer than its message.
    assert_eq!(one(&packet(&[0x04, 0xF0, 9, 0xBA, 0x00, 57], 58)), Err(Error::Length));
}

#[test]
fn lengths_have_an_end() {
    // Four extension bytes, all of them 0, then five.
    assert_eq!(one(&[0x03, 0x20, 1, 0x81, 0x80, 0x80, 0x80, 0x00, 0x80]).map(|m| m.payload), Ok(&[0x80][..]));
    assert_eq!(one(&[0x03, 0x20, 1, 0x81, 0x80, 0x80, 0x80, 0x80, 0x00, 0x80]), Err(Error::Length));
    // More than 32 bits, the most 32 bits hold, and a length never ended.
    assert_eq!(one(&[0x03, 0x20, 1, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F, 0]), Err(Error::Length));
    assert_eq!(one(&[0x03, 0x20, 1, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F, 0]), Err(Error::Short));
    assert_eq!(one(&[0x03, 0x20, 1, 0x81]), Err(Error::Short));
}

#[test]
fn bad_headers() {
    let with = |at: usize, v: u8| {
        let mut p = STATUS_PACKET;
        p[at] = v;
        p
    };
    assert_eq!(one(&with(1, SYSTEM | 0x08)), Err(Error::Value));
    assert_eq!(one(&with(2, 0)), Err(Error::Value));
    assert_eq!(one(&with(0, 0x80)), Err(Error::Unknown));
    assert_eq!(one(&with(3, 5)), Err(Error::Short));
}

#[test]
fn several_messages_in_a_packet() {
    let packet = [&STATUS_PACKET[..], &REPORT_PACKET, &[0x07, 0x20, 8, 2, 1, 0x5B]].concat();
    let read: Vec<_> = messages(&packet).map(|m| input(&m.unwrap()).unwrap()).collect();
    let status = Status { field: 0x80, active: true, events: 0 };
    assert_eq!(read, [Input::Status(status), Input::Gamepad { state: REPORT_READ, rest: &[] }, Input::Guide(true)]);
    // What follows the last one is an error, and the end.
    let all: Vec<_> = messages(&[&packet[..], &[0, 0]].concat()).map(|m| m.map(|m| m.kind)).collect();
    assert_eq!(all, [Ok(STATUS), Ok(GAMEPAD), Ok(GUIDE), Err(Error::Short)]);
    assert!(messages(&[]).next().is_none());
}

#[test]
fn every_cut_is_refused() {
    let guide = [0x07, 0x20, 8, 2, 1, 0x5B];
    for packet in [&HELLO_PACKET[..], &REPORT_PACKET, &STATUS_PACKET, &guide, &START_PACKET, &LED_PACKET] {
        for n in 1..packet.len() {
            assert_eq!(one(&packet[..n]), Err(Error::Short), "{n} bytes of {packet:02x?}");
        }
    }
}

// ------------------------------------------------------ from the pad ----

#[test]
fn hello_is_read() {
    assert_eq!(from_pad(&HELLO_PACKET), Ok(Input::Hello(HELLO_READ)));
    assert_eq!(hello(1, &HELLO_READ), HELLO_PACKET);
    let with = |changes: &[(usize, u8)]| {
        let mut p = HELLO_PACKET;
        changes.iter().for_each(|&(at, v)| p[at] = v);
        from_pad(&p).err()
    };
    // The ID's two highest bytes, firmware 0.0.0.0, another protocol.
    assert_eq!(with(&[(10, 1)]), Some(Error::Value));
    assert_eq!(with(&[(11, 0x80)]), Some(Error::Value));
    assert_eq!(with(&[(16, 0), (18, 0), (20, 0), (21, 0), (22, 0)]), Some(Error::Value));
    assert_eq!(with(&[(16, 0), (18, 0), (20, 0), (21, 0)]), None);
    assert_eq!(with(&[(30, 2)]), Some(Error::Value));
}

#[test]
fn payloads_of_the_wrong_length() {
    for (kind, flags, right) in [(HELLO, SYSTEM, &[28][..]), (STATUS, SYSTEM, &[1, 4][..]), (GUIDE, SYSTEM, &[2][..])] {
        for len in (0..=60).filter(|n| !right.contains(n)) {
            let packet = [&[kind, flags, 1, len as u8][..], &vec![0; len][..]].concat();
            // 35, 45 and 55 bytes of status must say that events follow.
            assert_eq!(from_pad(&packet), Err(Error::Length), "kind {kind:#x}, {len} bytes");
        }
    }
    for len in 0..14 {
        let packet = [&[GAMEPAD, 0, 1, len as u8][..], &vec![0; len][..]].concat();
        assert_eq!(from_pad(&packet), Err(Error::Length));
    }
}

#[test]
fn statuses() {
    let read = |p: &[u8]| from_pad(&[&[0x03, 0x20, 1, p.len() as u8][..], p].concat()).map(|i| match i {
        Input::Status(s) => s,
        other => panic!("{other:?}"),
    });
    // The old one byte (table 28): full power, a rechargeable battery that
    // is charging, medium.
    let s = read(&[0b1001_1010]).unwrap();
    assert_eq!(s, Status { field: 0x9A, active: false, events: 0 });
    assert!(!s.powering_off());
    assert!(read(&[0]).unwrap().powering_off());
    assert!(read(&[0b0000_0111, 0, 0, 0]).unwrap().powering_off());
    // Events (table 29): room for three to five.
    let events = |len: usize, extended: u8, count: u8| {
        let mut p = vec![0; len];
        (p[0], p[1], p[4]) = (0x80, extended, count);
        read(&p).map(|s| s.events)
    };
    assert_eq!(events(35, 2, 1), Ok(1));
    assert_eq!(events(35, 3, 3), Ok(3));
    assert_eq!(events(35, 2, 4), Err(Error::Value));
    assert_eq!(events(45, 2, 4), Ok(4));
    assert_eq!(events(55, 2, 5), Ok(5));
    assert_eq!(events(55, 2, 255), Err(Error::Value));
    assert_eq!(events(35, 0, 1), Err(Error::Length));
    assert_eq!(read(&[0x80, 2, 0, 0]), Err(Error::Length));
    // Reserved values and bits (tables 30 and 32).
    for field in [0b1100_0000, 0b1011_0000, 0b1000_1100] {
        assert_eq!(read(&[field, 0, 0, 0]), Err(Error::Value), "{field:#010b}");
    }
    assert_eq!(read(&[0x80, 4, 0, 0]), Err(Error::Value));
    assert_eq!(status(7, 0x80), [0x03, 0x20, 0x07, 0x04, 0x80, 0, 0, 0]);
}

#[test]
fn the_guide_button() {
    let read = |a: u8, b: u8| match from_pad(&[0x07, 0x20, 1, 2, a, b]) {
        Ok(Input::Guide(down)) => Ok(down),
        Ok(other) => panic!("{other:?}"),
        Err(e) => Err(e),
    };
    // The document does not say which byte is the key.
    assert_eq!(read(1, 0x5B), Ok(true));
    assert_eq!(read(0x5B, 1), Ok(true));
    assert_eq!(read(0, 0x5B), Ok(false));
    assert_eq!(read(0x5B, 0), Ok(false));
    for (a, b) in [(0x5B, 0x5B), (1, 1), (0, 0), (2, 0x5B), (0x5B, 0xFF), (1, 0x5C)] {
        assert_eq!(read(a, b), Err(Error::Value), "{a:#x} {b:#x}");
    }
    for down in [false, true] {
        assert_eq!(from_pad(&guide(3, down)), Ok(Input::Guide(down)));
    }
}

/// Every bit of table 57's two button bytes.
#[test]
fn every_button() {
    let bits = [
        (0x01, 0x00, 0),
        (0x02, 0x00, 0),
        (0x04, 0x00, button::START),
        (0x08, 0x00, button::BACK),
        (0x10, 0x00, button::A),
        (0x20, 0x00, button::B),
        (0x40, 0x00, button::X),
        (0x80, 0x00, button::Y),
        (0x00, 0x01, button::UP),
        (0x00, 0x02, button::DOWN),
        (0x00, 0x04, button::LEFT),
        (0x00, 0x08, button::RIGHT),
        (0x00, 0x10, button::LEFT_SHOULDER),
        (0x00, 0x20, button::RIGHT_SHOULDER),
        (0x00, 0x40, button::LEFT_THUMB),
        (0x00, 0x80, button::RIGHT_THUMB),
    ];
    for (low, high, expected) in bits {
        let mut p = [0; 18];
        p[..6].copy_from_slice(&[0x20, 0, 1, 14, low, high]);
        let state = State { buttons: expected, ..State::default() };
        assert_eq!(state_of(&p), state, "{low:#04x} {high:#04x}");
        if expected != 0 {
            assert_eq!(gamepad(1, &state), p);
        }
    }
    let every = bits.iter().fold(0u16, |all, b| all | b.2);
    assert_eq!(every, button::ALL & !button::GUIDE);
    let mut p = [0; 18];
    p[..6].copy_from_slice(&[0x20, 0, 1, 14, 0xFF, 0xFF]);
    assert_eq!(state_of(&p).buttons, every);
    // The guide button is not in the report.
    assert_eq!(state_of(&gamepad(1, &State { buttons: button::ALL, ..State::default() })).buttons, every);
}

#[test]
fn triggers_and_sticks() {
    assert_eq!(state_of(&REPORT_PACKET), REPORT_READ);
    let report = |at: usize, v: u16| {
        let mut p = [0; 18];
        p[..4].copy_from_slice(&[0x20, 0, 1, 14]);
        p[at..at + 2].copy_from_slice(&v.to_le_bytes());
        state_of(&p)
    };
    let rest = State::default();
    for (raw, value) in [(0, 0), (3, 0), (4, 1), (511, 127), (512, 128), (1020, 255), (1023, 255), (1024, 255), (0xFFFF, 255)] {
        assert_eq!(report(6, raw), State { left_trigger: value, ..rest }, "{raw}");
        assert_eq!(report(8, raw), State { right_trigger: value, ..rest }, "{raw}");
    }
    for v in [i16::MIN, -1, 0, 1, 0x1234, i16::MAX] {
        assert_eq!(report(10, v as u16), State { left_x: v, ..rest });
        assert_eq!(report(12, v as u16), State { left_y: v, ..rest });
        assert_eq!(report(14, v as u16), State { right_x: v, ..rest });
        assert_eq!(report(16, v as u16), State { right_y: v, ..rest });
    }
}

#[test]
fn states_come_back() {
    let mut r = Random(0x0010_9155);
    for t in 0..=255u8 {
        let s = State { left_trigger: t, right_trigger: 255 - t, ..State::default() };
        assert_eq!(state_of(&gamepad(1, &s)), s);
    }
    for i in 0..20_000 {
        let s = r.state();
        assert_eq!(state_of(&gamepad(1 + (i % 255) as u8, &s)), s);
    }
    // 1023 is the most a trigger is sent as.
    let full = gamepad(1, &State { left_trigger: 255, right_trigger: 255, ..State::default() });
    assert_eq!(full[6..10], [0xFF, 0x03, 0xFF, 0x03]);
}

/// Table 62, and what a maker's own data in the middle does to it.
#[test]
fn the_share_button_and_data_of_the_maker() {
    let mut packet = [0; 36];
    packet[..18].copy_from_slice(&REPORT_PACKET);
    packet[3] = 0x20;
    for down in [false, true] {
        packet[18] = u8::from(down);
        let Ok(Input::Gamepad { state, rest }) = from_pad(&packet) else { panic!() };
        assert_eq!((state, rest.len()), (REPORT_READ, 18));
        assert_eq!(functions(rest).map(share), Some(down));
        let built = gamepad_share(0x2A, &REPORT_READ, down);
        assert_eq!(built[..6], packet[..6]);
        assert_eq!(built[18..], packet[18..]);
        assert_eq!(from_pad(&built), from_pad(&packet));
    }
    // Three bytes of the maker's before the functions, one of them 1.
    let long = [&[0x20, 0, 1, 14 + 3 + 18][..], &[0; 14], &[1, 1, 1], &[0; 18]].concat();
    let Ok(Input::Gamepad { rest, .. }) = from_pad(&long) else { panic!() };
    assert_eq!(rest.len(), 21);
    assert_eq!(functions(rest).map(share), Some(false));
    assert_eq!(functions(&[0; 17]), None);
    // The overflow message of table 65.
    let mut overflow = [0; 22];
    overflow[..5].copy_from_slice(&[0x26, 0, 1, 0x12, 1]);
    let Ok(Input::Overflow(p)) = from_pad(&overflow) else { panic!() };
    assert_eq!(functions(p).map(share), Some(true));
}

#[test]
fn messages_that_are_not_for_us() {
    // A device behind the pad says Hello; a security message; metadata.
    let mut behind = HELLO_PACKET;
    behind[1] |= 1;
    assert_eq!(from_pad(&behind), Ok(Input::Other));
    assert_eq!(from_pad(&[0x06, 0x20, 1, 2, 1, 0]), Ok(Input::Other));
    assert_eq!(from_pad(&[0x04, 0x20, 1, 1, 0]), Ok(Input::Other));
    // Of the wrong side, or the wrong sort.
    for packet in [&START_PACKET[..], &LED_PACKET, &rumble(1, 1, 1), &[0x20, 0x20, 1, 0], &[0x03, 0, 1, 1, 0x80], &[0x05, 0, 1, 1, 0]] {
        assert_eq!(from_pad(packet), Err(Error::Unknown), "{packet:02x?}");
    }
    for packet in [&HELLO_PACKET[..], &STATUS_PACKET, &REPORT_PACKET, &guide(1, true), &[0x09, 0x20, 1, 0], &[0x0A, 0, 1, 0]] {
        assert_eq!(from_host(packet), Err(Error::Unknown), "{packet:02x?}");
    }
}

// -------------------------------------------------------- to the pad ----

#[test]
fn what_the_host_sends() {
    assert_eq!(set_state(1, START), START_PACKET);
    assert_eq!(led(2, LED_ON, 20), LED_PACKET);
    assert_eq!(led(2, LED_ON, 200)[6], LED_BRIGHTEST);
    assert_eq!(from_host(&LED_PACKET), Ok(Output::Led { pattern: 1, intensity: 20 }));
    for state in [START, STOP, FULL_POWER, OFF, QUIESCE, RESET] {
        assert_eq!(from_host(&set_state(9, state)), Ok(Output::SetState(state)));
    }
    for state in [2, 6, 8, 255] {
        assert_eq!(from_host(&set_state(9, state)), Err(Error::Value));
    }
    assert_eq!(from_host(&[0x04, 0x20, 1, 0]), Ok(Output::Metadata));
    assert_eq!(from_host(&[0x04, 0x20, 1, 1, 0]), Err(Error::Length));
    // The long Set Device State and the infrared light of table 26.
    let long = [&[0x05, 0x20, 1, 0x0F][..], &[0; 15]].concat();
    assert_eq!(from_host(&long), Ok(Output::SetState(START)));
    assert_eq!(from_host(&[0x0A, 0x20, 1, 6, 1, 0, 0, 0, 0, 0]), Ok(Output::Other));
    for packet in [&[0x05, 0x20, 1, 0][..], &[0x05, 0x20, 1, 2, 0, 0], &[0x0A, 0x20, 1, 2, 0, 1], &[0x09, 0, 1, 1, 0]] {
        assert_eq!(from_host(packet), Err(Error::Length), "{packet:02x?}");
    }
    for light in [[1, 1, 20], [0, 5, 20], [0, 1, 48]] {
        assert_eq!(from_host(&[&[0x0A, 0x20, 1, 3][..], &light].concat()), Err(Error::Value));
    }
}

/// Table 56.
#[test]
fn motors() {
    assert_eq!(rumble(5, 0xFFFF, 0), [0x09, 0x00, 0x05, 0x09, 0, 0b0011, 0, 0, 100, 0, 255, 0, 255]);
    assert_eq!(rumble(5, 0, 0x8000), [0x09, 0x00, 0x05, 0x09, 0, 0b0011, 0, 0, 0, 50, 255, 0, 255]);
    assert_eq!(rumble(5, 0, 0), [0x09, 0x00, 0x05, 0x09, 0, 0b0011, 0, 0, 0, 0, 0, 0, 0]);
    let mut before = 0;
    for v in 0..=u16::MAX {
        let level = rumble(1, v, 0)[8];
        assert!(level >= before && level <= 100 && (level == 0) == (v == 0), "{v}: {level}");
        before = level;
    }
    assert_eq!(before, 100);
    let read = Output::Motors { mask: 3, levels: [0, 0, 100, 50], duration: 255, delay: 0, repeat: 255 };
    assert_eq!(from_host(&rumble(1, 0xFFFF, 0x8000)), Ok(read));
    // Not the command, a reserved motor, more than all there is.
    for (at, v) in [(4, 1), (5, 0x10), (6, 101), (9, 255)] {
        let mut p = rumble(1, 1, 1);
        p[at] = v;
        assert_eq!(from_host(&p), Err(Error::Value));
    }
}

#[test]
fn sequences_skip_0() {
    assert_eq!((next(0), next(1), next(254), next(255)), (1, 2, 255, 1));
}

// ---------------------------------------------------------- the host ----

#[test]
fn a_pad_is_started_and_plays() {
    let mut host = Host::new();
    assert!(!host.ready());
    assert_eq!(give(&mut host, &HELLO_PACKET), (Ok(false), vec![START_PACKET.to_vec(), LED_PACKET.to_vec()]));
    assert!(host.ready());
    assert_eq!(host.state(), None);
    assert_eq!(give(&mut host, &STATUS_PACKET), (Ok(false), vec![]));
    assert_eq!(give(&mut host, &REPORT_PACKET), (Ok(true), vec![]));
    assert_eq!(host.state(), Some(REPORT_READ));
    // The guide button and the reports are one state.
    let with_guide = State { buttons: REPORT_READ.buttons | button::GUIDE, ..REPORT_READ };
    assert_eq!(give(&mut host, &guide(1, true)).0, Ok(true));
    assert_eq!(host.state(), Some(with_guide));
    assert_eq!(give(&mut host, &guide(2, true)).0, Ok(false));
    assert_eq!(give(&mut host, &REPORT_PACKET).0, Ok(true));
    assert_eq!(host.state(), Some(with_guide));
    assert_eq!(give(&mut host, &guide(3, false)).0, Ok(true));
    assert_eq!(host.state(), Some(REPORT_READ));
}

#[test]
fn hello_again() {
    let mut host = Host::new();
    // Not heard yet: the pad repeats it, and is answered each time.
    let _ = give(&mut host, &HELLO_PACKET);
    let (_, sent) = give(&mut host, &HELLO_PACKET);
    assert_eq!(sent, [set_state(3, START).to_vec(), led(4, LED_ON, 20).to_vec()]);
    // After it had sent reports it was reset: nothing is held any more.
    let _ = give(&mut host, &REPORT_PACKET);
    let _ = give(&mut host, &guide(1, true));
    let (r, sent) = give(&mut host, &HELLO_PACKET);
    assert_eq!((r, sent.len()), (Ok(true), 2));
    assert_eq!(host.state(), Some(State::default()));
    // The sequence never is 0.
    for _ in 0..600 {
        let (_, sent) = give(&mut host, &HELLO_PACKET);
        assert!(sent.iter().all(|p| p[2] != 0));
    }
}

#[test]
fn the_guide_button_before_the_first_report() {
    let mut host = Host::new();
    assert_eq!(give(&mut host, &guide(1, true)), (Ok(false), vec![]));
    assert_eq!(host.state(), None);
    assert_eq!(give(&mut host, &REPORT_PACKET).0, Ok(true));
    assert!(host.ready(), "a pad that sends reports was started by someone");
    assert_eq!(host.state().unwrap().buttons, REPORT_READ.buttons | button::GUIDE);
}

#[test]
fn powering_off_lets_go() {
    let mut host = Host::new();
    assert_eq!(give(&mut host, &status(1, 0)).0, Ok(false));
    let _ = give(&mut host, &REPORT_PACKET);
    let _ = give(&mut host, &guide(1, true));
    assert_eq!(give(&mut host, &status(2, 0)).0, Ok(true));
    assert_eq!(host.state(), Some(State::default()));
    assert!(!host.ready());
}

#[test]
fn bad_messages_keep_the_good_ones() {
    let mut host = Host::new();
    let good_bad = [&REPORT_PACKET[..], &[0x20, 0, 1]].concat();
    assert_eq!(give(&mut host, &good_bad).0, Ok(true));
    assert_eq!(host.state(), Some(REPORT_READ));
    // A bad one first: what follows it is not read.
    let bad_good = [&[0x05, 0x20, 1, 1, 0][..], &gamepad(1, &State::default())].concat();
    assert_eq!(give(&mut host, &bad_good).0, Err(Error::Unknown));
    assert_eq!(host.state(), Some(REPORT_READ));
    assert_eq!(give(&mut host, &[]), (Ok(false), vec![]));
}

/// Whatever comes, nothing panics, and only a Hello is answered.
#[test]
fn garbage() {
    let mut r = Random(0x6A09_E667_F3BC_C908);
    let mut host = Host::new();
    let seeds = [&HELLO_PACKET[..], &REPORT_PACKET, &STATUS_PACKET, &guide(1, true), &START_PACKET, &rumble(1, 9, 9)];
    for len in 0..=80usize {
        for round in 0..400 {
            let mut p: Vec<u8> = if round % 2 == 0 {
                (0..len).map(|_| r.next() as u8).collect()
            } else {
                // Good messages one after another, a few bits changed.
                let mut p = Vec::new();
                while p.len() < len {
                    p.extend_from_slice(seeds[r.next() as usize % seeds.len()]);
                }
                p.truncate(len);
                p
            };
            for _ in 0..r.next() % 4 {
                if len > 0 {
                    p[r.next() as usize % len] ^= 1 << (r.next() % 8);
                }
            }
            let mut hellos = 0;
            for m in messages(&p) {
                let Ok(m) = m else { break };
                assert!(m.payload.len() <= p.len());
                let _ = output(&m);
                match input(&m) {
                    Ok(Input::Hello(_)) => hellos += 1,
                    Ok(Input::Gamepad { rest, .. }) => _ = functions(rest).map(share),
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            let (_, sent) = give(&mut host, &p);
            assert!(sent.len() <= 2 * hellos);
        }
    }
}
