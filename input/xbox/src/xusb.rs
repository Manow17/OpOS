//! Xbox 360 pads: XUSB ([MS-XUSBI] 1.0).
//!
//! A wired pad is an interface of class 0xFF, subclass 0x5D, protocol 1
//! with an interrupt IN and an interrupt OUT endpoint (3.2.1.1). A report's
//! first byte is its ID, its second its size, except for the connection
//! report. The pad sends nothing while nothing changes (1.3.4).
//!
//! [`wireless`] is the receiver of wireless pads: up to four interfaces of
//! protocol 0x81, each with a pad or none, whose reports wrap the same
//! controls in others.

use crate::{Error, State, button, word};

/// What an XUSB interface is for: its class and subclass, and the
/// protocols that are pads (2.2.4.3, 3.2.1.1.1, 3.5.1.1.1).
pub const CLASS: u8 = 0xFF;
pub const SUBCLASS: u8 = 0x5D;
pub const PROTOCOL_WIRED: u8 = 0x01;
pub const PROTOCOL_WIRELESS: u8 = 0x81;

/// Bytes of the report of the controls, and of the rumble report.
pub const REPORT: usize = 20;
pub const RUMBLE: usize = 8;

/// Report IDs, pad to host (table 51).
const CONTROLS: u8 = 0x00;
const LED_STATE: u8 = 0x01;
const MOTOR_MODE: u8 = 0x02;
const RUMBLE_LEVEL: u8 = 0x03;
const BATTERY: u8 = 0x04;
const CONNECTION: u8 = 0x08;

/// Report IDs, host to pad (3.2.5.2).
const SET_MOTORS: u8 = 0x00;
const SET_LED: u8 = 0x01;
const SET_LEVEL: u8 = 0x02;

/// What a pad says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Controls(State),
    /// The LED pattern shown now, 0 to 15.
    Led(u8),
    /// "Motor operation mode", which the document names and does not describe.
    MotorMode(u8),
    /// 0: rumble is off, 3: full.
    RumbleLevel(u8),
    Battery {
        kind: u8,
        level: u8,
    },
    /// What is plugged into a pad.
    Connection {
        text: bool,
        voice: bool,
    },
}

/// Reads a report of a wired pad. Bytes after the report's own size are
/// not looked at.
pub fn input(b: &[u8]) -> Result<Input, Error> {
    let (&id, &second) = (b.first().ok_or(Error::Short)?, b.get(1).ok_or(Error::Short)?);
    if id == CONNECTION {
        return Ok(Input::Connection { text: second & 1 != 0, voice: second & 2 != 0 });
    }
    let size = match id {
        CONTROLS => REPORT,
        LED_STATE | MOTOR_MODE | RUMBLE_LEVEL => 3,
        BATTERY => 4,
        _ => return Err(Error::Unknown),
    };
    let b = sized(b, size)?;
    Ok(match id {
        CONTROLS => Input::Controls(controls(&b[2..])),
        LED_STATE if b[2] > 0x0F => return Err(Error::Value),
        LED_STATE => Input::Led(b[2]),
        MOTOR_MODE => Input::MotorMode(b[2]),
        RUMBLE_LEVEL => Input::RumbleLevel(b[2]),
        // The type is the word's high byte (table 58).
        _ => Input::Battery { kind: b[3], level: b[2] },
    })
}

/// The report's bytes, if it is `size` long and says so.
fn sized(b: &[u8], size: usize) -> Result<&[u8], Error> {
    if usize::from(b[1]) != size {
        return Err(Error::Length);
    }
    b.get(..size).ok_or(Error::Short)
}

/// The twelve bytes that are the same in every report of the controls
/// (tables 52 and 106). Bit 11 is the pairing button, which is no button
/// of a game's.
fn controls(b: &[u8]) -> State {
    let axis = |at| word(b, at) as i16;
    State {
        buttons: word(b, 0) & button::ALL,
        left_trigger: b[2],
        right_trigger: b[3],
        left_x: axis(4),
        left_y: axis(6),
        right_x: axis(8),
        right_y: axis(10),
    }
}

fn put_controls(b: &mut [u8], s: &State) {
    b[..2].copy_from_slice(&s.buttons.to_le_bytes());
    b[2] = s.left_trigger;
    b[3] = s.right_trigger;
    for (at, v) in [(4, s.left_x), (6, s.left_y), (8, s.right_x), (10, s.right_y)] {
        b[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }
}

/// The report that runs the motors (3.2.5.2.1). They have 256 speeds.
pub fn rumble(low: u16, high: u16) -> [u8; RUMBLE] {
    [SET_MOTORS, RUMBLE as u8, 0, speed(low), speed(high), 0, 0, 0]
}

/// A motor's speed: any that is not 0 moves it.
fn speed(v: u16) -> u8 {
    ((v >> 8) as u8).max(u8::from(v != 0))
}

/// The subtype (XInput's XINPUT_DEVSUBTYPE_*) of XUSB interface
/// `interface` of a configuration descriptor, from the descriptor that
/// follows the interface's (2.2.4.5).
pub fn subtype(configuration: &[u8], interface: u8) -> Option<u8> {
    let mut rest = configuration;
    let mut inside = false;
    while let [len, kind, ..] = *rest {
        let len = usize::from(len);
        if len < 2 || len > rest.len() {
            return None;
        }
        let (d, next) = rest.split_at(len);
        match kind {
            4 if len >= 9 => inside = d[2] == interface && d[5] == CLASS && d[6] == SUBCLASS,
            0x21 if inside && len >= 5 => return Some(d[4]),
            _ => {}
        }
        rest = next;
    }
    None
}

/// The pad's side: what the harness's pads send and read.
pub mod device {
    use super::*;

    pub fn controls(s: &State) -> [u8; REPORT] {
        let mut b = [0; REPORT];
        b[1] = REPORT as u8;
        put_controls(&mut b[2..], s);
        b
    }

    /// What the host asks of a pad.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Output {
        Motors { big: u8, small: u8 },
        Led(u8),
        RumbleLevel(u8),
    }

    pub fn output(b: &[u8]) -> Result<Output, Error> {
        let (&id, _) = (b.first().ok_or(Error::Short)?, b.get(1).ok_or(Error::Short)?);
        match id {
            SET_MOTORS => match sized(b, RUMBLE)? {
                [_, _, 0, big, small, ..] => Ok(Output::Motors { big: *big, small: *small }),
                _ => Err(Error::Value),
            },
            SET_LED => Ok(Output::Led(sized(b, 3)?[2])),
            SET_LEVEL => Ok(Output::RumbleLevel(sized(b, 3)?[2])),
            _ => Err(Error::Unknown),
        }
    }
}

/// The receiver's interfaces (3.5): the same controls, in a report that
/// says first whether it has any.
pub mod wireless {
    use super::*;

    /// Bytes of the receiver's reports, and of the requests to it (table 95).
    pub const REPORT: usize = 29;
    pub const REQUEST: usize = 12;

    /// Where the controls' 19 bytes start in a report that has them.
    const CONTROLS_AT: usize = 5;
    const CONTROLS_SIZE: u8 = 0x13;
    /// Report types with controls: alone, and with a plug-in's data.
    const PAD: u8 = 0x01;
    const PAD_AND_PLUG_IN: u8 = 0x03;
    const LINK: u8 = 0x0F;
    const LINK_ID: u8 = 0xCC;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Input {
        /// A pad, and a headset, came or went (3.5.5.1.3).
        Connection { pad: bool, voice: bool },
        Controls(State),
        /// The link's packet, once a pad is there (3.5.5.1.1.4).
        Link { vendor: u16, subtype: u16 },
        /// A report with nothing about the controls: headers, plug-ins, the
        /// battery's texts, signal strengths, voice.
        Other,
    }

    pub fn input(b: &[u8]) -> Result<Input, Error> {
        let (&id, &kind) = (b.first().ok_or(Error::Short)?, b.get(1).ok_or(Error::Short)?);
        match id {
            0x08 => return Ok(Input::Connection { pad: kind & 0x80 != 0, voice: kind & 0x40 != 0 }),
            0x00 => {}
            0x01 => return Ok(Input::Other),
            _ => return Err(Error::Unknown),
        }
        let b = b.get(..REPORT).ok_or(Error::Short)?;
        match kind {
            PAD | PAD_AND_PLUG_IN => match b[CONTROLS_AT] {
                CONTROLS_SIZE => Ok(Input::Controls(controls(&b[CONTROLS_AT + 1..]))),
                // A force feedback report (table 105).
                0x02 => Ok(Input::Other),
                _ => Err(Error::Value),
            },
            LINK if b[5] == LINK_ID => Ok(Input::Link { vendor: word(b, 22), subtype: word(b, 24) }),
            LINK => Err(Error::Value),
            0x00 | 0x02 | 0x04 | 0x05 | 0x09 | 0x0A | 0xF8 | 0xF9 => Ok(Input::Other),
            _ => Err(Error::Unknown),
        }
    }

    /// Both motors (table 122).
    pub fn rumble(low: u16, high: u16) -> [u8; REQUEST] {
        [0x00, 0x01, 0, 0, 0x00, speed(low), speed(high), 0, 0, 0, 0, 0]
    }

    /// Asks whether a pad is there: the answer is a connection report, and
    /// the link's packet if one is (3.5.5.2.3).
    pub const QUERY: [u8; REQUEST] = [0x08, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

    /// The receiver's side.
    pub mod device {
        use super::*;

        pub fn connection(pad: bool) -> [u8; 2] {
            [0x08, if pad { 0x80 } else { 0 }]
        }

        pub fn controls(s: &State) -> [u8; REPORT] {
            let mut b = [0; REPORT];
            b[1] = PAD;
            b[CONTROLS_AT] = CONTROLS_SIZE;
            put_controls(&mut b[CONTROLS_AT + 1..], s);
            b
        }

        pub fn link(vendor: u16, subtype: u16) -> [u8; REPORT] {
            let mut b = [0; REPORT];
            b[1] = LINK;
            b[5] = LINK_ID;
            b[22..24].copy_from_slice(&vendor.to_le_bytes());
            b[24..26].copy_from_slice(&subtype.to_le_bytes());
            b[26..].fill(0xFF);
            b
        }

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Output {
            Motors { big: u8, small: u8 },
            Query,
            Other,
        }

        pub fn output(b: &[u8]) -> Result<Output, Error> {
            match *b {
                [0x00, 0x01, _, _, 0x00, big, small, ..] if b.len() >= REQUEST => Ok(Output::Motors { big, small }),
                [0x00, 0x00 | 0x01, ..] if b.len() >= REQUEST => Ok(Output::Other),
                [0x08, 0x00, ..] => Ok(Output::Query),
                [0x08, 0x01, ..] | [0x01, ..] => Ok(Output::Other),
                [0x00, 0x00 | 0x01, ..] | [] | [_] => Err(Error::Short),
                _ => Err(Error::Unknown),
            }
        }
    }
}
