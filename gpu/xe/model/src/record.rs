//! What the probe stick wrote of a real chip's registers.

use alloc::vec::Vec;
use opos_gputypes::Error;

pub struct Record {
    pub device: u32,
    pub registers: Vec<(u32, u32)>,
}

fn hex(text: &str) -> Option<u32> {
    let digits = text.strip_prefix("0x").unwrap_or(text);
    // `from_str_radix` would take a sign.
    digits.bytes().all(|b| b.is_ascii_hexdigit()).then(|| u32::from_str_radix(digits, 16).ok())?
}

/// Empty lines and those that begin with `#` say nothing.
pub fn read(text: &str) -> Result<Record, Error> {
    let bad = |what| Error::Invalid(what);
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    let mut head = lines.next().unwrap_or("").split_whitespace();
    let (Some("xe"), Some(device), Some(revision), None) = (head.next(), head.next(), head.next(), head.next()) else {
        return Err(bad("a recording begins with `xe <device> <revision>`"));
    };
    let device = hex(device).ok_or(bad("the device is not a hex number"))?;
    hex(revision).ok_or(bad("the revision is not a hex number"))?;
    let mut registers = Vec::new();
    for line in lines {
        let mut pair = line.split_whitespace().map(hex);
        let (Some(Some(reg)), Some(Some(value)), None) = (pair.next(), pair.next(), pair.next()) else {
            return Err(bad("a line is `<offset> <value>` in hex"));
        };
        if reg & 3 != 0 || reg >= crate::REGISTERS {
            return Err(bad("there is no such register"));
        }
        registers.push((reg, value));
    }
    Ok(Record { device, registers })
}
