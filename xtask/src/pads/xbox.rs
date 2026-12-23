//! Xbox 360 and later Xbox controllers on the USB bus, each read through
//! XInput, DirectInput and raw input at once. The drivers' own tests
//! (`kernel/src/tests/xbox.rs`) run in the kernel's. Piece 10 owns this file.

use super::{Scenario, done, program};
use crate::sound::Do;

pub fn scenarios() -> Vec<Scenario> {
    vec![program("agree", &["padusb"], &[Do::Run("{padusb} xbox360 xbox360w xboxone xboxseries")], done)]
}
