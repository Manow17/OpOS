//! Game controllers (Phase 7, interface C): the control codes of
//! `\Device\Pads` between the kernel's table (`kernel/src/pads.rs`) and
//! XInput, DirectInput, raw input and the joystick functions (through
//! `opos-pads`). ARCHITECTURE.md, "Interface C", has the rules; the calls
//! are synchronous and their lengths exactly the structures'.

pub const DEVICE: &str = "\\Device\\Pads";
pub const DEVICE_TYPE: u32 = 0x8002;
const fn code(f: u32) -> u32 { (DEVICE_TYPE << 16) | (f << 2) | 3 }
pub const SLOTS: usize = 8; // 0 to 3 are XInput's users

pub const LIST: u32 = code(1); // out: Pads
pub const STATE: u32 = code(2); // in: u32 slot, out: PadState
pub const REPORT: u32 = code(3); // in: ReportRequest, out: its bytes
pub const RUMBLE: u32 = code(4); // in: Rumble
pub const WAIT: u32 = code(5); // in: WaitPads, out: PadsNow
pub const INJECT: u32 = code(6); // in: Inject; only when booted with opos.fakes
pub const CANCEL: u32 = code(7); // ends every wait on this handle, now and later

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pads {
    /// Moves when a controller comes or goes.
    pub serial: u32,
    /// Bit i: slot i.
    pub present: u32,
    pub pads: [Pad; SLOTS],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pad {
    /// HID, XUSB, GIP or INJECTED.
    pub kind: u32,
    /// Never used again.
    pub instance: u32,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
    /// XINPUT_DEVSUBTYPE_* (1: gamepad).
    pub subtype: u16,
    /// CAN_RUMBLE.
    pub flags: u32,
    /// Bytes of its longest input report, with the ID.
    pub report: u32,
    /// Bytes of its report descriptor (HID; else 0).
    pub descriptor: u32,
    pub reserved: u32,
    pub name: [u16; 64],
}

pub const HID: u32 = 1;
pub const XUSB: u32 = 2;
pub const GIP: u32 = 3;
pub const INJECTED: u32 = 4;
pub const CAN_RUMBLE: u32 = 1;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PadState {
    /// When the report came.
    pub time: u64,
    /// Moves with every report.
    pub reports: u32,
    /// The [`Pad`]'s: a slot may have a new controller.
    pub instance: u32,
    /// Moves when anything below does (XInput's).
    pub packet: u32,
    /// XINPUT_GAMEPAD_* bits, 0x0400 the guide button.
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    /// Right and up are positive.
    pub left_x: i16,
    pub left_y: i16,
    pub right_x: i16,
    pub right_y: i16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ReportRequest {
    pub slot: u32,
    /// 0: the last input report, 1: the report descriptor,
    /// [`WITH_ID`]` | id`: the last input report with that ID.
    pub what: u32,
}

/// In [`ReportRequest::what`], with a report ID (1 to 255) in the low byte.
pub const WITH_ID: u32 = 0x100;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rumble {
    pub slot: u32,
    /// The left, slow motor.
    pub low: u16,
    /// The right, fast one.
    pub high: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WaitPads {
    /// Return once the serial is not this one,
    pub serial: u32,
    /// or this slot's `reports` (ANY: none)
    pub slot: u32,
    /// is not this one,
    pub reports: u32,
    /// or after this many ms (u32::MAX: no limit).
    pub timeout: u32,
}

pub const ANY: u32 = u32::MAX;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PadsNow {
    pub serial: u32,
    pub reports: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Inject {
    /// ANY: attach to the first free slot.
    pub slot: u32,
    /// 0: the state below, 1: attach, 2: detach.
    pub what: u32,
    pub state: PadState,
}

// No structure has hidden padding: each is as long as its fields.
const _: () = {
    assert!(size_of::<Pads>() == 1288);
    assert!(size_of::<Pad>() == 160);
    assert!(size_of::<PadState>() == 32);
    assert!(size_of::<ReportRequest>() == 8);
    assert!(size_of::<Rumble>() == 8);
    assert!(size_of::<WaitPads>() == 16);
    assert!(size_of::<PadsNow>() == 8);
    assert!(size_of::<Inject>() == 40);
};
