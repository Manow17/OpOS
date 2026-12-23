//! Keyboard usages as the scan codes of a PS/2 keyboard:
//! HidP_TranslateUsagesToI8042ScanCodes, as measured for every usage, both
//! directions and every modifier. Print Screen, Pause and the keys between
//! the letters and the number pad send different codes under modifiers, as
//! the first 101-key keyboards did.

use crate::Status;

/// HIDP_KEYBOARD_MODIFIER_STATE's bits.
const CONTROL: u32 = 0x11;
const SHIFT: u32 = 0x22;
const ALT: u32 = 0x44;
const CAPS_LOCK: u32 = 0x100;
const SCROLL_LOCK: u32 = 0x200;
const NUM_LOCK: u32 = 0x400;
/// A lock's bit moved up by this: its key is down, so that a repeated key
/// changes the lock only once.
const HELD: u32 = 16;

/// In [`CODES`]: the code follows an E0 byte.
const E0: u16 = 0x100;

/// Set 1 make codes of the usages 0x04 to 0x73. Print Screen (0x46) and
/// Pause (0x48) are not in it.
const CODES: [u16; 0x70] = [
    0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, // A to L
    0x32, 0x31, 0x18, 0x19, 0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, // M to X
    0x15, 0x2C, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, // Y, Z, 1 to 0
    0x1C, 0x01, 0x0E, 0x0F, 0x39, 0x0C, 0x0D, 0x1A, 0x1B, 0x2B, 0x2B, 0x27, // Enter to semicolon
    0x28, 0x29, 0x33, 0x34, 0x35, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, // apostrophe to F6
    0x41, 0x42, 0x43, 0x44, 0x57, 0x58, 0, 0x46, 0, 0x152, 0x147, 0x149, // F7 to Page Up
    0x153, 0x14F, 0x151, 0x14D, 0x14B, 0x150, 0x148, 0x45, 0x135, 0x37, 0x4A, 0x4E, // Delete to pad +
    0x11C, 0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49, 0x52, 0x53, // pad Enter to pad .
    0x56, 0x15D, 0x15E, 0x59, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x6B, // 102nd key to F20
    0x6C, 0x6D, 0x6E, 0x76, // F21 to F24
];

fn code(usage: u16) -> Option<u16> {
    let code = match usage {
        0x04..=0x73 => CODES[usize::from(usage - 0x04)],
        0x85 => 0x7E,
        0x87 => 0x73,
        0x88 => 0x70,
        0x89 => 0x7D,
        0x8A => 0x79,
        0x8B => 0x7B,
        0x8C => 0x5C,
        0x92 => 0x78,
        0x93 => 0x77,
        0x94 => 0x76,
        0xE0 => 0x1D,
        0xE1 => 0x2A,
        0xE2 => 0x38,
        0xE3 => E0 | 0x5B,
        0xE4 => E0 | 0x1D,
        0xE5 => 0x36,
        0xE6 => E0 | 0x38,
        0xE7 => E0 | 0x5C,
        0xE9 => E0 | 0x5E,
        0xEA => E0 | 0x5F,
        0xEB => E0 | 0x63,
        _ => 0,
    };
    (code != 0).then_some(code)
}

/// Gives `send` the codes of the keys in `usages`, all pressed (`make`) or
/// all released, one call for each code, and keeps `state`, the modifiers and
/// locks, up to date. A usage 0 ends the list; one without a code ends it
/// with an error.
pub fn translate(usages: &[u16], make: bool, state: &mut u32, mut send: impl FnMut(&[u8])) -> Result<(), Status> {
    for &usage in usages.iter().take_while(|&&u| u != 0) {
        key(usage, make, state, &mut send)?;
    }
    Ok(())
}

fn key(usage: u16, make: bool, state: &mut u32, send: &mut impl FnMut(&[u8])) -> Result<(), Status> {
    let up = if make { 0 } else { 0x80 };
    let mut plain = |code: u16| {
        let byte = code as u8 | up;
        if code & E0 != 0 { send(&[0xE0, byte]) } else { send(&[byte]) }
    };
    // The shift key these keys pretend to press around themselves.
    const FAKE_SHIFT: u16 = E0 | 0x2A;
    let mut shifted = |code: u16| {
        let order = if make { [FAKE_SHIFT, code] } else { [code, FAKE_SHIFT] };
        order.into_iter().for_each(&mut plain);
    };
    match usage {
        // Print Screen: with Alt it is another key (SysRq).
        0x46 if *state & ALT != 0 => plain(0x54),
        0x46 if *state & (SHIFT | CONTROL) != 0 => plain(E0 | 0x37),
        0x46 => shifted(E0 | 0x37),
        // Pause: with Ctrl it is Break.
        0x48 if *state & CONTROL != 0 => plain(E0 | 0x46),
        0x48 => send(&[0xE1, 0x1D | up, 0x45 | up]),
        // Insert to Up, while Num Lock is on.
        0x49..=0x52 if *state & NUM_LOCK != 0 => shifted(E0 | CODES[usize::from(usage - 0x04)]),
        // The Korean keys Hanja and Hangul, whose codes have the top bit.
        0x90 | 0x91 => {
            let byte = if usage == 0x90 { 0xF2 } else { 0xF1 };
            if make { send(&[byte]) } else { send(&[0xE1, byte]) }
        }
        _ => plain(code(usage).ok_or(Status::I8042_TRANS_UNKNOWN)?),
    }
    match usage {
        0x39 => lock(state, CAPS_LOCK, make),
        0x47 => lock(state, SCROLL_LOCK, make),
        0x53 => lock(state, NUM_LOCK, make),
        0xE0..=0xE7 => {
            let bit = 1 << (usage - 0xE0);
            *state = if make { *state | bit } else { *state & !bit };
        }
        _ => {}
    }
    Ok(())
}

/// A lock key went down or up.
fn lock(state: &mut u32, bit: u32, make: bool) {
    let held = bit << HELD;
    if !make {
        *state &= !held;
    } else if *state & held == 0 {
        *state ^= bit | held;
    }
}
