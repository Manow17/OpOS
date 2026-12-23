//! The joystick functions, on OpOS's controllers.
//!
//! A joystick's id is its controller's slot. A pad looks as Windows shows
//! an Xbox controller through these functions: X and Y are the left stick,
//! U and R the right one (across and down), Z both triggers together (the
//! left one up from the middle, the right one down), the D-pad is the
//! point of view hat, and the ten buttons are A, B, X, Y, LB, RB, Back,
//! Start, and the two sticks pressed. Axes go from 0 to 65535, down being
//! positive.
//!
//! joySetCapture sends a window messages from a multimedia timer of ours.
//!
//! The errors for ids without a controller are those of a Windows 11 PC
//! that has none; what a connected one does is documented, not measured.

use crate::sys::*;
use crate::time::{TIME_PERIODIC, timeKillEvent, timeSetEvent};

const MMSYSERR_NODRIVER: u32 = 6;
const MMSYSERR_INVALPARAM: u32 = 11;
const JOYERR_PARMS: u32 = 165;
const JOYERR_NOCANDO: u32 = 166;

/// Ids below this can name a joystick.
const JOYSTICKS: u32 = 16;

const AXIS_MAX: u32 = 65535;
/// The middle of an axis.
const CENTRE: u32 = 32767;

// --------------------------------------------------- what a pad shows ----

/// The buttons in the joystick's order, as bits of `PadState`
/// (XINPUT_GAMEPAD_*): A, B, X, Y, LB, RB, Back, Start, LS, RS.
const BUTTONS: [u16; 10] = [0x1000, 0x2000, 0x4000, 0x8000, 0x0100, 0x0200, 0x0020, 0x0010, 0x0040, 0x0080];

/// A joystick's position.
#[derive(Clone, Copy)]
struct Position {
    x: u32,
    y: u32,
    z: u32,
    r: u32,
    u: u32,
    /// Hundredths of degrees clockwise from forward, or JOY_POVCENTERED.
    pov: u32,
    /// Bit i: button i + 1 is down.
    buttons: u32,
}

/// The position of the joystick `id`; `None` without a controller.
fn position(id: u32) -> Option<Position> {
    let pad = opos_pads::state(id).ok()?;
    let across = |v: i16| (i32::from(v) + 32768) as u32;
    let down = |v: i16| (32767 - i32::from(v)) as u32;
    let mut buttons = 0;
    for (i, &bit) in BUTTONS.iter().enumerate() {
        buttons |= u32::from(pad.buttons & bit != 0) << i;
    }
    Some(Position {
        x: across(pad.left_x),
        y: down(pad.left_y),
        z: (32768 + (i32::from(pad.left_trigger) - i32::from(pad.right_trigger)) * 128) as u32,
        r: down(pad.right_y),
        u: across(pad.right_x),
        pov: hat(pad.buttons),
        buttons,
    })
}

/// The D-pad as the angle of a hat; opposite directions cancel out.
fn hat(buttons: u16) -> u32 {
    const JOY_POVCENTERED: u32 = 0xFFFF;
    let pressed = |bit: u16| i32::from(buttons & bit != 0);
    let right = pressed(8) - pressed(4);
    let up = pressed(1) - pressed(2);
    match (right, up) {
        (0, 1) => 0,
        (1, 1) => 4500,
        (1, 0) => 9000,
        (1, -1) => 13500,
        (0, -1) => 18000,
        (-1, -1) => 22500,
        (-1, 0) => 27000,
        (-1, 1) => 31500,
        _ => JOY_POVCENTERED,
    }
}

// ---------------------------------------------------- capabilities ----

/// How many joysticks there could be, not how many there are.
#[unsafe(no_mangle)]
pub extern "system" fn joyGetNumDevs() -> u32 {
    JOYSTICKS
}

/// JOYCAPSW (`C` = u16) and JOYCAPSA (`C` = u8).
#[repr(C)]
pub struct JoyCaps<C> {
    vendor: u16,
    product: u16,
    name: [C; 32],
    x: [u32; 2], // lowest and highest value
    y: [u32; 2],
    z: [u32; 2],
    buttons: u32,
    period: [u32; 2], // of joySetCapture, in ms
    r: [u32; 2],
    u: [u32; 2],
    v: [u32; 2],
    caps: u32,
    max_axes: u32,
    axes: u32,
    max_buttons: u32,
    key: [C; 32],
    vxd: [C; 260],
}

/// JOYCAPS2 has three GUIDs more, which stay zero.
const GUIDS: usize = 48;

/// The key under which the joysticks' settings are in the registry.
const REGISTRY_KEY: &[u8] = b"DINPUT.DLL";
const PRODUCT_NAME: &[u8] = b"Microsoft PC-joystick driver";

const PERIOD_MIN: u32 = 10;
const PERIOD_MAX: u32 = 1000;

/// ASCII text as an array of characters, filled up with zeros.
fn text<C: Copy + From<u8>, const N: usize>(from: &[u8]) -> [C; N] {
    core::array::from_fn(|i| C::from(from.get(i).copied().unwrap_or(0)))
}

/// joyGetDevCaps. The two forms differ in what they clear when they fail.
///
/// # Safety
/// `out` is null or has `size` bytes.
unsafe fn caps<C: Copy + From<u8>>(id: usize, out: *mut JoyCaps<C>, size: u32, wide: bool) -> u32 {
    const HASZ_R_U_POV: u32 = 0x1 | 0x2 | 0x4 | 0x10; // JOYCAPS_
    const POV4DIR: u32 = 0x20;
    if out.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    let size = size as usize;
    if size != size_of::<JoyCaps<C>>() && size != size_of::<JoyCaps<C>>() + GUIDS {
        return JOYERR_PARMS;
    }
    if wide || id < JOYSTICKS as usize {
        // SAFETY: the caller's structure of `size` bytes.
        unsafe { out.cast::<u8>().write_bytes(0, size) };
    }
    if id == usize::MAX {
        // Asks for the registry key alone.
        let key: [C; REGISTRY_KEY.len() + 1] = text(REGISTRY_KEY);
        // SAFETY: the field has room for the text and its zero.
        unsafe { (&raw mut (*out).key).cast::<[C; REGISTRY_KEY.len() + 1]>().write_unaligned(key) };
        return 0;
    }
    if id >= JOYSTICKS as usize {
        return MMSYSERR_NODRIVER;
    }
    // (A joystick beyond the controllers' slots is one without a controller.)
    let Some(pad) = opos_pads::list().ok().filter(|l| l.present >> id & 1 != 0).and_then(|l| l.pads.get(id).copied()) else { return JOYERR_PARMS };
    let axis = [0, AXIS_MAX];
    let caps = JoyCaps {
        vendor: pad.vendor,
        product: pad.product,
        name: text(PRODUCT_NAME),
        x: axis,
        y: axis,
        z: axis,
        buttons: BUTTONS.len() as u32,
        period: [PERIOD_MIN, PERIOD_MAX],
        r: axis,
        u: axis,
        v: [0, 0],
        caps: HASZ_R_U_POV | POV4DIR,
        max_axes: 6,
        axes: 5,
        max_buttons: 32,
        key: text(REGISTRY_KEY),
        vxd: text(b""),
    };
    // SAFETY: the caller's structure.
    unsafe { out.write_unaligned(caps) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn joyGetDevCapsW(id: usize, out: *mut JoyCaps<u16>, size: u32) -> u32 {
    // SAFETY: forwarded.
    unsafe { caps(id, out, size, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn joyGetDevCapsA(id: usize, out: *mut JoyCaps<u8>, size: u32) -> u32 {
    // SAFETY: forwarded.
    unsafe { caps(id, out, size, false) }
}

/// Reads the joysticks' settings again. There are none here; the flags
/// must be 0.
#[unsafe(no_mangle)]
pub extern "system" fn joyConfigChanged(flags: u32) -> u32 {
    if flags == 0 { 0 } else { JOYERR_PARMS }
}

// -------------------------------------------------------- position ----

/// JOYINFO.
#[repr(C)]
pub struct JoyInfo {
    x: u32,
    y: u32,
    z: u32,
    buttons: u32,
}

/// The buttons JOYINFO and the messages know.
const FIRST_FOUR: u32 = 0xF;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn joyGetPos(id: u32, out: *mut JoyInfo) -> u32 {
    if out.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    let Some(p) = position(id) else { return JOYERR_PARMS };
    // SAFETY: the caller's structure.
    unsafe { out.write_unaligned(JoyInfo { x: p.x, y: p.y, z: p.z, buttons: p.buttons & FIRST_FOUR }) };
    0
}

/// JOYINFOEX.
#[repr(C)]
pub struct JoyInfoEx {
    size: u32,
    flags: u32,
    x: u32,
    y: u32,
    z: u32,
    r: u32,
    u: u32,
    v: u32,
    buttons: u32,
    button: u32,
    pov: u32,
    reserved: [u32; 2],
}

/// Writes the fields that the structure's flags ask for. The other flags
/// change nothing: raw data (JOY_RETURNRAWDATA, JOY_CAL_*) is the same as
/// calibrated data, the centre (JOY_RETURNCENTERED) is the middle of each
/// axis, and the hat (JOY_RETURNPOVCTS) has eight directions either way.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn joyGetPosEx(id: u32, info: *mut JoyInfoEx) -> u32 {
    const JOY_USEDEADZONE: u32 = 0x800;
    const DEAD_ZONE: u32 = AXIS_MAX / 20; // to each side
    if info.is_null() {
        return JOYERR_PARMS;
    }
    let Some(p) = position(id) else { return JOYERR_PARMS };
    // SAFETY: the caller's structure begins with its size and flags.
    let (size, flags) = unsafe { ((&raw const (*info).size).read_unaligned(), (&raw const (*info).flags).read_unaligned()) };
    if (size as usize) < size_of::<JoyInfoEx>() {
        return JOYERR_PARMS;
    }
    let axis = |v: u32| if flags & JOY_USEDEADZONE != 0 && v.abs_diff(CENTRE) <= DEAD_ZONE { CENTRE } else { v };
    let first_down = if p.buttons == 0 { 0 } else { p.buttons.trailing_zeros() + 1 };
    // SAFETY: fields of the caller's structure, whose size was checked.
    unsafe {
        let fields = [
            (0x01, &raw mut (*info).x, axis(p.x)), // JOY_RETURNX, and so on
            (0x02, &raw mut (*info).y, axis(p.y)),
            (0x04, &raw mut (*info).z, axis(p.z)),
            (0x08, &raw mut (*info).r, axis(p.r)),
            (0x10, &raw mut (*info).u, axis(p.u)),
            (0x20, &raw mut (*info).v, 0),
            (0x40, &raw mut (*info).pov, p.pov),
            (0x80, &raw mut (*info).buttons, p.buttons),
            (0x80, &raw mut (*info).button, first_down),
        ];
        for (flag, field, value) in fields {
            if flags & flag != 0 {
                field.write_unaligned(value);
            }
        }
    }
    0
}

// --------------------------------------------------------- capture ----

/// Joysticks 1 and 2 have messages, so only they can be captured.
const CAPTURABLE: usize = 2;

const MM_JOY1MOVE: u32 = 0x3A0;
const MM_JOY1ZMOVE: u32 = 0x3A2;
const MM_JOY1BUTTONDOWN: u32 = 0x3B5;
const MM_JOY1BUTTONUP: u32 = 0x3B7;

/// How far each joystick must move before its window hears of it.
static THRESHOLDS: Lock<[u32; JOYSTICKS as usize]> = Lock::new([0; JOYSTICKS as usize]);

/// A joystick whose messages go to a window.
#[derive(Clone, Copy)]
struct Capture {
    window: usize,
    /// Only movements of more than the threshold are sent.
    changes_only: bool,
    /// The multimedia timer that looks at the joystick.
    timer: u32,
    /// The position last sent.
    sent: Position,
}

/// Taken before the timers' lock (inside timeSetEvent), never after it.
static CAPTURES: Lock<[Option<Capture>; CAPTURABLE]> = Lock::new([None; CAPTURABLE]);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn joyGetThreshold(id: u32, out: *mut u32) -> u32 {
    if out.is_null() || position(id).is_none() {
        return MMSYSERR_INVALPARAM;
    }
    // SAFETY: the caller's out pointer; `position` checked the id.
    unsafe { out.write_unaligned(THRESHOLDS.lock()[id as usize]) };
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn joySetThreshold(id: u32, threshold: u32) -> u32 {
    if position(id).is_none() {
        return MMSYSERR_INVALPARAM;
    }
    if threshold > AXIS_MAX {
        return JOYERR_PARMS;
    }
    THRESHOLDS.lock()[id as usize] = threshold;
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn joySetCapture(window: usize, id: u32, period: u32, changes_only: i32) -> u32 {
    if !is_window(window) || id >= JOYSTICKS {
        return JOYERR_PARMS;
    }
    let Some(sent) = position(id) else { return MMSYSERR_NODRIVER };
    // The timer's first call waits for this lock, and so for its entry.
    let mut captures = CAPTURES.lock();
    let Some(entry) = captures.get_mut(id as usize) else { return JOYERR_PARMS };
    if entry.is_some() {
        return JOYERR_NOCANDO;
    }
    let timer = timeSetEvent(period.clamp(PERIOD_MIN, PERIOD_MAX), 0, look as LookProc as usize, id as usize, TIME_PERIODIC);
    if timer == 0 {
        return JOYERR_NOCANDO;
    }
    *entry = Some(Capture { window, changes_only: changes_only != 0, timer, sent });
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn joyReleaseCapture(id: u32) -> u32 {
    if id >= JOYSTICKS {
        return JOYERR_PARMS;
    }
    let captured = CAPTURES.lock().get_mut(id as usize).and_then(Option::take);
    match captured {
        Some(capture) => {
            timeKillEvent(capture.timer);
            0
        }
        // A joystick nobody captured is released already.
        None if position(id).is_some() => 0,
        None => MMSYSERR_INVALPARAM,
    }
}

type LookProc = unsafe extern "system" fn(u32, u32, usize, usize, usize);

/// The timer's callback: tells the window what changed. A capture ends
/// with its window.
unsafe extern "system" fn look(timer: u32, _message: u32, id: usize, _: usize, _: usize) {
    let Some(now) = position(id as u32) else { return };
    let threshold = THRESHOLDS.lock()[id];
    let (capture, down, up, moved, z_moved) = {
        let mut captures = CAPTURES.lock();
        // Released, and perhaps captured again, since this call began?
        let Some(capture) = captures.get_mut(id).and_then(Option::as_mut).filter(|c| c.timer == timer) else { return };
        let before = capture.sent;
        let far = |a: u32, b: u32| !capture.changes_only || a.abs_diff(b) > threshold;
        let moved = far(now.x, before.x) || far(now.y, before.y);
        let z_moved = far(now.z, before.z);
        capture.sent.buttons = now.buttons;
        if moved {
            (capture.sent.x, capture.sent.y) = (now.x, now.y);
        }
        if z_moved {
            capture.sent.z = now.z;
        }
        (*capture, now.buttons & !before.buttons & FIRST_FOUR, before.buttons & !now.buttons & FIRST_FOUR, moved, z_moved)
    };
    let buttons = now.buttons & FIRST_FOUR;
    let xy = ((now.y << 16) | now.x) as i32 as isize;
    // The buttons that changed are 8 bits above those that are down.
    let messages = [
        (down != 0, MM_JOY1BUTTONDOWN, down << 8, xy),
        (up != 0, MM_JOY1BUTTONUP, up << 8, xy),
        (moved, MM_JOY1MOVE, 0, xy),
        (z_moved, MM_JOY1ZMOVE, 0, now.z as isize),
    ];
    for (wanted, message, changed, position) in messages {
        if wanted {
            post_message(capture.window, message + id as u32, (buttons | changed) as usize, position);
        }
    }
    if !is_window(capture.window) {
        // Another window may have captured it meanwhile: that stays.
        let ours = CAPTURES.lock().get_mut(id).and_then(|entry| entry.take_if(|c| c.timer == timer)).is_some();
        if ours {
            timeKillEvent(timer);
        }
    }
}
