//! A controller without a report descriptor, seen as a HID device.
//!
//! Xbox pads (XUSB, GIP) and injected ones are not HID devices: the kernel
//! knows their [`PadState`] only. Windows shows such a pad to raw input and
//! DirectInput as a HID gamepad all the same, and so does OpOS, with the
//! descriptor and the reports made here. raw input, `hid.dll` and
//! `dinput8.dll` all read these, so they cannot disagree.
//!
//! The report (no report ID; little-endian; 12 bytes):
//!
//! | Bytes | Usage | Value |
//! | --- | --- | --- |
//! | 0, 1 | X | `left_x + 32768`: 0 left, 32768 at rest, 65535 right |
//! | 2, 3 | Y | `32767 - left_y`: 0 up, 32767 at rest, 65535 down |
//! | 4, 5 | Rx | `right_x + 32768` |
//! | 6, 7 | Ry | `32767 - right_y` |
//! | 8, 9 | Z | `32768 + 128 * (left_trigger - right_trigger)`: 128 right, 32768 at rest or both, 65408 left |
//! | 10, 11 | Buttons 1 to 10 | bits 0 to 9: A B X Y LB RB Back Start LS RS |
//! | 11 | Hat switch | bits 2 to 5: 1 up, 2 up and right, clockwise to 8; 0 (null) at rest |
//!
//! Every value of a stick has one value of its axis, so XInput's numbers
//! can be computed back exactly: `left_x = X - 32768`, `left_y = 32767 - Y`.
//! HID's vertical axes grow downwards, XInput's upwards. Opposite directions
//! of the directional pad cancel out. The guide button is in no report, as
//! XInputGetState does not tell of it either.

use alloc::vec;
use alloc::vec::Vec;
use opos_hid::{Collection, Descriptor, Field, Kind};
use opos_winabi::pads::PadState;

/// Bytes of a report, as the device would send it: there is no report ID,
/// so no byte for one (Windows's programs see a zero byte before it).
pub const REPORT_BYTES: usize = 12;

/// Generic Desktop, and what is used of it.
const DESKTOP: u16 = 0x01;
const GAMEPAD: u16 = 0x05;
const X: u16 = 0x30;
const Y: u16 = 0x31;
const Z: u16 = 0x32;
const RX: u16 = 0x33;
const RY: u16 = 0x34;
const HAT: u16 = 0x39;
/// The Button page.
const BUTTON: u16 = 0x09;

/// Flags of a field: "variable" (each value has a usage of its own), "has
/// a null state".
const VARIABLE: u16 = 0x02;
const NULL: u16 = 0x40;

/// Degrees, as the unit of a rotation in the English system.
const DEGREES: u32 = 0x14;

/// XINPUT_GAMEPAD_* bits in the order of the HID buttons 1 to 10.
const BUTTONS: [u16; 10] = [0x1000, 0x2000, 0x4000, 0x8000, 0x0100, 0x0200, 0x0020, 0x0010, 0x0040, 0x0080];
const UP: u16 = 0x0001;
const DOWN: u16 = 0x0002;
const LEFT: u16 = 0x0004;
const RIGHT: u16 = 0x0008;

/// The report descriptor of [`report`]'s reports, already parsed: a
/// gamepad with five axes, ten buttons and a hat switch.
pub fn descriptor() -> Descriptor {
    let field = |bit, bits, flags, page, usages: Vec<u16>, logical| Field {
        kind: Kind::Input,
        id: 0,
        bit,
        bits,
        count: usages.len() as u16,
        flags,
        page,
        usages,
        collection: 0,
        logical,
        physical: (0, 0),
        unit: 0,
        exponent: 0,
    };
    let hat = Field { physical: (0, 315), unit: DEGREES, ..field(90, 4, VARIABLE | NULL, DESKTOP, vec![HAT], (1, 8)) };
    Descriptor {
        collections: vec![Collection { kind: 1, page: DESKTOP, usage: GAMEPAD, parent: None }],
        fields: vec![
            field(0, 16, VARIABLE, DESKTOP, vec![X, Y, RX, RY, Z], (0, 65535)),
            field(80, 1, VARIABLE, BUTTON, (1..=10).collect(), (0, 1)),
            hat,
        ],
    }
}

/// The input report that says what `state` does (the table above).
pub fn report(state: &PadState) -> [u8; REPORT_BYTES] {
    let across = |v: i16| (i32::from(v) + 32768) as u16;
    let down = |v: i16| (32767 - i32::from(v)) as u16;
    let triggers = 32768 + 128 * (i32::from(state.left_trigger) - i32::from(state.right_trigger));
    let axes = [across(state.left_x), down(state.left_y), across(state.right_x), down(state.right_y), triggers as u16];
    let buttons = (0..10).filter(|&i| state.buttons & BUTTONS[i] != 0).fold(0u16, |bits, i| bits | 1 << i);
    let mut out = [0; REPORT_BYTES];
    for (i, word) in axes.into_iter().chain([buttons | hat(state.buttons) << 10]).enumerate() {
        out[2 * i..2 * i + 2].copy_from_slice(&word.to_le_bytes());
    }
    out
}

/// The hat switch's value for the directional pad's bits.
fn hat(buttons: u16) -> u16 {
    let axis = |less, more| i32::from(buttons & more != 0) - i32::from(buttons & less != 0);
    match (axis(LEFT, RIGHT), axis(DOWN, UP)) {
        (0, 1) => 1,
        (1, 1) => 2,
        (1, 0) => 3,
        (1, -1) => 4,
        (0, -1) => 5,
        (-1, -1) => 6,
        (-1, 0) => 7,
        (-1, 1) => 8,
        _ => 0,
    }
}
