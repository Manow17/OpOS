//! DirectInput, `hid.dll` and raw input on real reports. Piece 12 owns this file.

use super::{Scenario, program};
use crate::sound::Do;

pub fn scenarios() -> Vec<Scenario> {
    vec![program("usb", &["padusb"], &[Do::Run("{padusb}")], |_, log| {
        log.after("padusb: done, ").map(|said| vec![said.to_string()]).ok_or("padusb did not finish".into())
    })]
}
