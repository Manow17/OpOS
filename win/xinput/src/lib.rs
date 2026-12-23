//! XInput, shared by `xinput1_4.dll`, `xinput1_3.dll` and `xinput9_1_0.dll`
//! (`dll/`), each of which exports what Windows's DLL of the name does.
//!
//! * [`state`]: from the kernel's controller to what a program sees (packet
//!   numbers, XInputEnable, capabilities);
//! * [`keys`]: XInputGetKeystroke's presses, releases and repeats;
//! * [`api`]: the calls themselves, their arguments and errors.
//!
//! The first two are plain computations, tested on the host
//! (`cargo test -p opos-xinput`).

#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]

pub mod api;
pub mod keys;
pub mod state;

/// `XINPUT_GAMEPAD`: right and up are positive.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Gamepad {
    /// `XINPUT_GAMEPAD_*`; [`button::GUIDE`] only through ordinal 100.
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub left_x: i16,
    pub left_y: i16,
    pub right_x: i16,
    pub right_y: i16,
}

/// `XINPUT_STATE`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct State {
    pub packet: u32,
    pub gamepad: Gamepad,
}

/// `XINPUT_VIBRATION`: the left motor is the slow, heavy one.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Vibration {
    pub left: u16,
    pub right: u16,
}

/// `XINPUT_CAPABILITIES`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Capabilities {
    pub kind: u8,
    pub subtype: u8,
    pub flags: u16,
    pub gamepad: Gamepad,
    pub vibration: Vibration,
}

/// `XINPUT_BATTERY_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Battery {
    pub kind: u8,
    pub level: u8,
}

/// `XINPUT_KEYSTROKE`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Keystroke {
    pub virtual_key: u16,
    pub unicode: u16,
    pub flags: u16,
    pub user: u8,
    pub hid_code: u8,
}

const _: () = {
    assert!(size_of::<State>() == 16);
    assert!(size_of::<Capabilities>() == 20);
    assert!(size_of::<Keystroke>() == 8);
};

/// `XINPUT_GAMEPAD_*`.
pub mod button {
    pub const UP: u16 = 0x0001;
    pub const DOWN: u16 = 0x0002;
    pub const LEFT: u16 = 0x0004;
    pub const RIGHT: u16 = 0x0008;
    pub const START: u16 = 0x0010;
    pub const BACK: u16 = 0x0020;
    pub const LEFT_THUMB: u16 = 0x0040;
    pub const RIGHT_THUMB: u16 = 0x0080;
    pub const LEFT_SHOULDER: u16 = 0x0100;
    pub const RIGHT_SHOULDER: u16 = 0x0200;
    /// The guide button, which only ordinal 100 shows.
    pub const GUIDE: u16 = 0x0400;
    pub const A: u16 = 0x1000;
    pub const B: u16 = 0x2000;
    pub const X: u16 = 0x4000;
    pub const Y: u16 = 0x8000;
}
