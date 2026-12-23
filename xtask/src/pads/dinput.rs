//! DirectInput's force feedback on real motors. (What DirectInput reads of
//! a controller is in `usb.rs` and `xbox.rs`, with the other ways to read
//! it.) Piece 12 owns this file.

use super::{Scenario, done, program};
use crate::sound::Do;

pub fn scenarios() -> Vec<Scenario> {
    vec![program("rumble", &["padrumble"], &[Do::Run("{padrumble} hid ds4 dualsense xbox360 xbox360w xboxone xboxseries")], done)]
}
