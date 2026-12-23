//! HID gamepads on the USB bus, each read through XInput, DirectInput and
//! raw input at once. The driver's own tests (`kernel/src/tests/pads.rs`)
//! run in the kernel's. Piece 9 owns this file.

use super::{Scenario, done, program};
use crate::sound::Do;

pub fn scenarios() -> Vec<Scenario> {
    vec![program("agree", &["padusb"], &[Do::Run("{padusb} hid modern stick old ds4 dualsense")], done)]
}
