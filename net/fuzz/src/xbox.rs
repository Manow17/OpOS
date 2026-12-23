//! Xbox controllers' packets (`opos-xbox`): the reports of 360 pads and
//! their receiver, and conversations of the Gaming Input Protocol. A
//! controller is something plugged in from outside, and its bytes are read
//! in the kernel's interrupt handler.

use crate::engine::{Memory, Target, bucket, features, join, records, sig, variant};
use crate::rng::Rng;
use opos_xbox::xusb::{self, wireless};
use opos_xbox::{Error, State, button, gip};

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![Box::new(Xusb), Box::new(Gip)]
}

/// The answer's name, or the error's after it.
fn outcome<T: core::fmt::Debug>(r: &Result<T, Error>) -> u64 {
    match r {
        Ok(v) => variant(&format!("{v:?}")),
        Err(e) => variant(&format!("{e:?}")) ^ 1,
    }
}

fn state(r: &mut Rng) -> State {
    let stick = |r: &mut Rng| r.edgy(16) as i16;
    State {
        buttons: r.u16() & button::ALL,
        left_trigger: r.edgy(8) as u8,
        right_trigger: r.edgy(8) as u8,
        left_x: stick(r),
        left_y: stick(r),
        right_x: stick(r),
        right_y: stick(r),
    }
}

/// Now and then a byte that is not what it was, or fewer or more of them.
fn wild(r: &mut Rng, mut b: Vec<u8>) -> Vec<u8> {
    if r.one_in(3) && !b.is_empty() {
        let at = r.below(b.len());
        b[at] = r.edgy(8) as u8;
    }
    if r.one_in(8) {
        b.truncate(r.below(b.len() + 1));
    }
    if r.one_in(8) {
        b.extend(r.bytes_upto(40));
    }
    b
}

// -------------------------------------------------------- Xbox 360 ----

/// One report, read as each of the four things it can be, and as a
/// configuration descriptor.
struct Xusb;

/// Descriptors of a configuration with XUSB interfaces, or like them.
fn configuration(r: &mut Rng) -> Vec<u8> {
    let mut d = vec![9, 2, 0, 0, 1, 1, 0, 0xA0, 250];
    for n in 0..1 + r.below(4) as u8 {
        d.extend([9, 4, n, 0, 2, 0xFF, if r.one_in(4) { r.byte() } else { 0x5D }, 1, 0]);
        let len = r.below(24) as u8;
        d.extend([len, if r.one_in(3) { r.byte() } else { 0x21 }]);
        d.extend(r.bytes(usize::from(len.saturating_sub(2))));
        d.extend([7, 5, 0x81, 3, 32, 0, 4]);
    }
    d
}

impl Target for Xusb {
    fn name(&self) -> &'static str {
        "xusb"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        let s = state(r);
        let b = match r.below(9) {
            0 => xusb::device::controls(&s).to_vec(),
            1 => vec![r.below(9) as u8, 3 + r.below(2) as u8, r.byte(), r.byte()],
            2 => wireless::device::controls(&s).to_vec(),
            3 => wireless::device::link(r.u16(), r.u16()).to_vec(),
            4 => [&[0, r.byte()][..], &r.bytes(27)].concat(),
            5 => vec![8, r.byte()],
            6 => xusb::rumble(r.u16(), r.u16()).to_vec(),
            7 => wireless::rumble(r.u16(), r.u16()).to_vec(),
            _ => configuration(r),
        };
        wild(r, b)
    }

    fn run(&mut self, b: &[u8]) -> Vec<u64> {
        let (wired, wireless) = (xusb::input(b), wireless::input(b));
        // Controls are the same after the way there and back.
        if let Ok(xusb::Input::Controls(s)) = wired {
            assert_eq!(xusb::input(&xusb::device::controls(&s)), wired);
        }
        if let Ok(wireless::Input::Controls(s)) = wireless {
            assert_eq!(wireless::input(&wireless::device::controls(&s)), wireless);
        }
        features(&[
            outcome(&wired),
            outcome(&wireless),
            outcome(&xusb::device::output(b)),
            outcome(&wireless::device::output(b)),
            (0..4).filter_map(|n| xusb::subtype(b, n)).count() as u64,
            bucket(b.len()),
        ])
    }

    fn max_input(&self) -> usize {
        1024
    }

    fn memory(&self) -> Memory {
        Memory::PerInput(16 << 10)
    }
}

// ---------------------------------------------- Xbox One and Series ----

/// A conversation: each record is a packet from the pad.
struct Gip;

/// A message with any header: fragments, extended lengths, other devices.
fn message(r: &mut Rng) -> Vec<u8> {
    let payload = r.bytes_upto(60);
    let flags = if r.one_in(3) { r.byte() } else { *r.pick(&[0, gip::SYSTEM, 0xF0, 0xA0, 0x21]) };
    let mut b = vec![r.below(0x30) as u8, flags, 1 + r.below(255) as u8];
    let mut number = |r: &mut Rng, mut n: usize| {
        for _ in 0..r.below(3) {
            b.push(n as u8 & 0x7F | 0x80);
            n >>= 7;
        }
        b.push(n as u8);
    };
    number(r, payload.len());
    if flags & gip::FRAGMENT != 0 {
        let n = r.edgy(12) as usize;
        number(r, n);
    }
    b.extend(payload);
    b
}

fn hello(r: &mut Rng) -> gip::Hello {
    gip::Hello {
        device: r.next() >> 16,
        vendor: r.u16(),
        product: r.u16(),
        firmware: [r.u16(), r.u16(), 0, 1],
        hardware: [1, 0],
        radio: [1, 0],
        security: [1, 0],
        protocol: [1, 0],
    }
}

impl Target for Gip {
    fn name(&self) -> &'static str {
        "gip"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        let mut packets = Vec::new();
        for _ in 0..1 + r.size(12) {
            let mut packet = Vec::new();
            for _ in 0..1 + r.below(3) {
                let (n, s) = (1 + r.below(255) as u8, state(r));
                match r.below(8) {
                    0 => packet.extend(gip::hello(n, &hello(r))),
                    1 => packet.extend(gip::status(n, r.byte())),
                    2 => packet.extend(gip::guide(n, r.one_in(2))),
                    3 | 4 => packet.extend(gip::gamepad(n, &s)),
                    5 => packet.extend(gip::gamepad_share(n, &s, r.one_in(2))),
                    6 => packet.extend(gip::rumble(n, r.u16(), r.u16())),
                    _ => packet.extend(message(r)),
                }
            }
            packets.push(wild(r, packet));
        }
        join(&packets)
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let mut host = gip::Host::new();
        let mut all = Vec::new();
        for packet in records(input) {
            let mut hellos = 0;
            for m in gip::messages(packet) {
                let read = m.and_then(|m| gip::input(&m));
                all.push(outcome(&read));
                all.push(outcome(&m.and_then(|m| gip::output(&m))));
                match read {
                    Ok(gip::Input::Hello(_)) => hellos += 1,
                    Ok(gip::Input::Gamepad { state, rest }) => {
                        let again = gip::gamepad(1, &state);
                        let m = gip::messages(&again).next().expect("a message");
                        assert_eq!(m.and_then(|m| gip::input(&m)), Ok(gip::Input::Gamepad { state, rest: &[] }));
                        all.push(gip::functions(rest).map(gip::share).map_or(2, u64::from));
                    }
                    _ => {}
                }
            }
            // What the host sends is what a pad understands, and it only
            // answers.
            let mut sent = 0;
            let news = host.packet(packet, &mut |p| {
                sent += 1;
                let m = gip::messages(p).next().expect("a message");
                assert!(m.and_then(|m| gip::output(&m)).is_ok(), "{p:02x?}");
            });
            assert!(sent <= 2 * hellos, "{sent} answers to {hellos} Hellos");
            all.push(outcome(&news) ^ u64::from(host.ready()) << 1 ^ u64::from(host.state().is_some()) << 2);
        }
        // Each thing that happened, and each after the one before it.
        all.iter().map(|&a| sig(&[a])).chain(all.windows(2).map(sig)).collect()
    }

    fn max_input(&self) -> usize {
        4096
    }

    fn memory(&self) -> Memory {
        Memory::PerInput(256 << 10)
    }

    fn records(&self) -> bool {
        true
    }
}
