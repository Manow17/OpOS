use super::Rng;
use crate::xusb::{self, Input, device, wireless};
use crate::{Error, State, button};

/// Table 52: A and the left bumper, triggers 0x40 and 0xFF, the left stick
/// at its lower left corner, the right one at its upper right.
const REPORT: [u8; 20] = [0x00, 0x14, 0x00, 0x11, 0x40, 0xFF, 0x00, 0x80, 0x00, 0x80, 0xFF, 0x7F, 0xFF, 0x7F, 0, 0, 0, 0, 0, 0];
const STATE: State = State {
    buttons: button::A | button::LEFT_SHOULDER,
    left_trigger: 0x40,
    right_trigger: 0xFF,
    left_x: -32768,
    left_y: -32768,
    right_x: 32767,
    right_y: 32767,
};

#[test]
fn a_report_of_the_controls() {
    assert_eq!(xusb::input(&REPORT), Ok(Input::Controls(STATE)));
    assert_eq!(device::controls(&STATE), REPORT);
    // Reports are 20 bytes of a 32-byte packet: more is not read.
    let mut long = REPORT.to_vec();
    long.extend([0xAA; 12]);
    assert_eq!(xusb::input(&long), Ok(Input::Controls(STATE)));
}

#[test]
fn every_button_has_its_bit() {
    // Table 53, in its order.
    let table = [
        button::UP,
        button::DOWN,
        button::LEFT,
        button::RIGHT,
        button::START,
        button::BACK,
        button::LEFT_THUMB,
        button::RIGHT_THUMB,
        button::LEFT_SHOULDER,
        button::RIGHT_SHOULDER,
        button::GUIDE,
        0, // the pairing button
        button::A,
        button::B,
        button::X,
        button::Y,
    ];
    for (bit, want) in table.into_iter().enumerate() {
        let mut b = [0u8; 20];
        b[1] = 20;
        b[2 + bit / 8] = 1 << (bit % 8);
        assert_eq!(xusb::input(&b), Ok(Input::Controls(State { buttons: want, ..State::default() })), "bit {bit}");
    }
}

#[test]
fn every_axis_is_its_own() {
    for (at, pick) in [
        (6, (|s: &State| s.left_x) as fn(&State) -> i16),
        (8, |s| s.left_y),
        (10, |s| s.right_x),
        (12, |s| s.right_y),
    ] {
        for v in [i16::MIN, -1, 0, 1, 0x1234, i16::MAX] {
            let mut b = [0u8; 20];
            b[1] = 20;
            b[at..at + 2].copy_from_slice(&v.to_le_bytes());
            let Ok(Input::Controls(s)) = xusb::input(&b) else { panic!() };
            assert_eq!(pick(&s), v);
            let sum = [s.left_x, s.left_y, s.right_x, s.right_y].iter().filter(|&&a| a != 0).count();
            assert_eq!(sum, usize::from(v != 0));
        }
    }
}

#[test]
fn states_come_back() {
    let mut r = Rng(1);
    for _ in 0..10_000 {
        let s = r.state();
        assert_eq!(xusb::input(&device::controls(&s)), Ok(Input::Controls(s)));
        assert_eq!(wireless::input(&wireless::device::controls(&s)), Ok(wireless::Input::Controls(s)));
    }
}

#[test]
fn status_reports() {
    assert_eq!(xusb::input(&[0x01, 3, 0x0F]), Ok(Input::Led(15)));
    assert_eq!(xusb::input(&[0x01, 3, 0x10]), Err(Error::Value));
    assert_eq!(xusb::input(&[0x02, 3, 1]), Ok(Input::MotorMode(1)));
    assert_eq!(xusb::input(&[0x03, 3, 3]), Ok(Input::RumbleLevel(3)));
    // Alkaline, medium: the type is the high byte.
    assert_eq!(xusb::input(&[0x04, 4, 2, 1]), Ok(Input::Battery { kind: 1, level: 2 }));
    assert_eq!(xusb::input(&[0x08, 0]), Ok(Input::Connection { text: false, voice: false }));
    assert_eq!(xusb::input(&[0x08, 2]), Ok(Input::Connection { text: false, voice: true }));
}

#[test]
fn malformed_reports_are_refused() {
    for n in 0..20 {
        assert_eq!(xusb::input(&REPORT[..n]), Err(Error::Short), "{n} bytes");
    }
    for size in (0..=255u8).filter(|&s| s != 20) {
        let mut b = REPORT;
        b[1] = size;
        assert_eq!(xusb::input(&b), Err(Error::Length));
    }
    for id in (0..=255u8).filter(|i| ![0, 1, 2, 3, 4, 8].contains(i)) {
        let mut b = REPORT;
        b[0] = id;
        assert_eq!(xusb::input(&b), Err(Error::Unknown));
    }
    assert_eq!(xusb::input(&[0x04, 4, 2]), Err(Error::Short));
    assert_eq!(xusb::input(&[0x01, 4, 2, 0]), Err(Error::Length));
}

#[test]
fn rumble() {
    assert_eq!(xusb::rumble(0xFFFF, 0x8000), [0x00, 0x08, 0x00, 0xFF, 0x80, 0, 0, 0]);
    assert_eq!(xusb::rumble(0, 0), [0x00, 0x08, 0, 0, 0, 0, 0, 0]);
    // The least a program can ask still moves the motor.
    assert_eq!(xusb::rumble(1, 0xFF), [0x00, 0x08, 0, 1, 1, 0, 0, 0]);
    assert_eq!(device::output(&xusb::rumble(0x1234, 0xFEDC)), Ok(device::Output::Motors { big: 0x12, small: 0xFE }));
    assert_eq!(device::output(&[0x01, 3, 6]), Ok(device::Output::Led(6)));
    assert_eq!(device::output(&[0x02, 3, 3]), Ok(device::Output::RumbleLevel(3)));
    assert_eq!(device::output(&[0x00, 8, 1, 0, 0, 0, 0, 0]), Err(Error::Value));
    assert_eq!(device::output(&[0x00, 8, 0, 1, 1, 0, 0]), Err(Error::Short));
    assert_eq!(device::output(&[0x00, 7, 0, 1, 1, 0, 0, 0]), Err(Error::Length));
    assert_eq!(device::output(&[0x03, 3, 0]), Err(Error::Unknown));
}

#[test]
fn the_subtype_is_in_the_configuration() {
    // 2.2.4.2, 3.2.1.1.1 to 3.2.1.1.4, with a voice interface before it.
    let c: &[u8] = &[
        9, 2, 66, 0, 2, 1, 0, 0xA0, 250, //
        9, 4, 1, 0, 0, 0xFF, 0x5D, 0x03, 0, //
        9, 0x21, 0x00, 0x01, 0x77, 0x01, 0x83, 0x20, 0, //
        9, 4, 0, 0, 2, 0xFF, 0x5D, 0x01, 1, //
        0x11, 0x21, 0x00, 0x01, 0x03, 0x25, 0x81, 0x14, 0, 0, 0, 0, 0x13, 0x02, 0x08, 0, 0, //
        7, 5, 0x81, 3, 32, 0, 4, //
        7, 5, 0x02, 3, 32, 0, 8,
    ];
    assert_eq!(xusb::subtype(c, 0), Some(3));
    assert_eq!(xusb::subtype(c, 1), Some(0x77));
    assert_eq!(xusb::subtype(c, 2), None);
    for n in 0..45 {
        assert_eq!(xusb::subtype(&c[..n], 0), None);
    }
    // A HID descriptor has the same type: it is no subtype.
    let hid: &[u8] = &[9, 4, 0, 0, 1, 3, 0, 0, 0, 9, 0x21, 0x11, 1, 0, 1, 0x22, 50, 0];
    assert_eq!(xusb::subtype(hid, 0), None);
    // Lengths that lead nowhere end the walk.
    assert_eq!(xusb::subtype(&[0, 4, 0, 0], 0), None);
    assert_eq!(xusb::subtype(&[1, 4, 0, 0], 0), None);
}

#[test]
fn the_receivers_reports() {
    use wireless::Input as In;
    assert_eq!(wireless::input(&[0x08, 0x80]), Ok(In::Connection { pad: true, voice: false }));
    assert_eq!(wireless::input(&[0x08, 0x40]), Ok(In::Connection { pad: false, voice: true }));
    assert_eq!(wireless::input(&[0x08, 0x00]), Ok(In::Connection { pad: false, voice: false }));
    // Tables 104 and 106: the same controls, from byte 6.
    let mut b = [0u8; 29];
    b[1] = 0x01;
    b[5] = 0x13;
    b[6..18].copy_from_slice(&REPORT[2..14]);
    assert_eq!(wireless::input(&b), Ok(In::Controls(STATE)));
    assert_eq!(wireless::device::controls(&STATE), b);
    b[1] = 0x03;
    b[24..].fill(0xEE);
    assert_eq!(wireless::input(&b), Ok(In::Controls(STATE)));
    for n in 0..29 {
        assert_eq!(wireless::input(&b[..n]), Err(Error::Short));
    }
    b[5] = 0x14;
    assert_eq!(wireless::input(&b), Err(Error::Value));
    // Table 108.
    let mut l = [0u8; 29];
    (l[1], l[5]) = (0x0F, 0xCC);
    l[22..26].copy_from_slice(&[0x5E, 0x04, 0x01, 0x00]);
    l[26..].fill(0xFF);
    assert_eq!(wireless::input(&l), Ok(In::Link { vendor: 0x045E, subtype: 1 }));
    assert_eq!(wireless::device::link(0x045E, 1), l);
    l[5] = 0;
    assert_eq!(wireless::input(&l), Err(Error::Value));
    // What has no controls in it changes nothing.
    for kind in [0x00, 0x02, 0x04, 0x05, 0x09, 0x0A, 0xF8, 0xF9] {
        l[1] = kind;
        assert_eq!(wireless::input(&l), Ok(In::Other));
    }
    l[1] = 0x06;
    assert_eq!(wireless::input(&l), Err(Error::Unknown));
    assert_eq!(wireless::input(&[0x02, 0]), Err(Error::Unknown));
}

#[test]
fn the_receivers_requests() {
    use wireless::device::{Output, output};
    let r = wireless::rumble(0xFFFF, 0x0100);
    assert_eq!(r, [0x00, 0x01, 0, 0, 0x00, 0xFF, 0x01, 0, 0, 0, 0, 0]);
    assert_eq!(output(&r), Ok(Output::Motors { big: 255, small: 1 }));
    assert_eq!(output(&wireless::QUERY), Ok(Output::Query));
    assert_eq!(output(&r[..11]), Err(Error::Short));
    assert_eq!(output(&[0x07, 0]), Err(Error::Unknown));
    // One motor by frequency: not a gamepad's.
    let mut one = r;
    one[4] = 1;
    assert_eq!(output(&one), Ok(Output::Other));
}

#[test]
fn garbage_is_an_answer_too() {
    let mut r = Rng(3);
    for i in 0..200_000 {
        let b = r.bytes(i % 70);
        let _ = (xusb::input(&b), wireless::input(&b), device::output(&b), wireless::device::output(&b), xusb::subtype(&b, 0));
    }
}
