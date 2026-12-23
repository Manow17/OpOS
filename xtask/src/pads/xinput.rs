//! XInput on real reports. Piece 11 owns this file.

use super::{Scenario, program};
use crate::sound::{Do, Log, Recording};

pub fn scenarios() -> Vec<Scenario> {
    let usb = |name, run| program(name, &["xinusb"], run, every_control);
    vec![
        usb("hid", &[Do::Run("{xinusb} hid")]),
        usb("xbox360", &[Do::Run("{xinusb} xbox360")]),
        usb("xbox360w", &[Do::Run("{xinusb} xbox360w")]),
        usb("xboxone", &[Do::Run("{xinusb} xboxone")]),
        usb("xboxseries", &[Do::Run("{xinusb} xboxseries")]),
    ]
}

/// The program checks it all and ends with 1 if anything is wrong.
fn every_control(_: &Recording, _: &Log) -> Result<Vec<String>, String> {
    Ok(vec!["every control and the motors through XInput's three DLLs".into()])
}
