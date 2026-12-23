//! Winmm's joystick functions on real reports. Piece 15 owns this file.

use super::{Scenario, done, program};
use crate::sound::Do;

pub fn scenarios() -> Vec<Scenario> {
    vec![program("usb", &["joyusb"], &[Do::Run("{joyusb} hid xbox360 xbox360w xboxone xboxseries")], done)]
}
