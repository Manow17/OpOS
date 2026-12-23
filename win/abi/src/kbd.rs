//! The US keyboard layout's scan codes and virtual keys, shared by the
//! kernel's raw input thread (scan codes to the keys of key messages)
//! and user32 (MapVirtualKey, GetKeyNameText). Values measured on
//! Windows 11 with the US layout (win/tests/c/inkeys.c).

pub const VK_LBUTTON: u8 = 0x01;
pub const VK_RBUTTON: u8 = 0x02;
pub const VK_CANCEL: u8 = 0x03;
pub const VK_MBUTTON: u8 = 0x04;
pub const VK_XBUTTON1: u8 = 0x05;
pub const VK_XBUTTON2: u8 = 0x06;
pub const VK_BACK: u8 = 0x08;
pub const VK_TAB: u8 = 0x09;
pub const VK_CLEAR: u8 = 0x0C;
pub const VK_RETURN: u8 = 0x0D;
pub const VK_SHIFT: u8 = 0x10;
pub const VK_CONTROL: u8 = 0x11;
pub const VK_MENU: u8 = 0x12;
pub const VK_PAUSE: u8 = 0x13;
pub const VK_CAPITAL: u8 = 0x14;
pub const VK_ESCAPE: u8 = 0x1B;
pub const VK_SPACE: u8 = 0x20;
pub const VK_PRIOR: u8 = 0x21;
pub const VK_NEXT: u8 = 0x22;
pub const VK_END: u8 = 0x23;
pub const VK_HOME: u8 = 0x24;
pub const VK_LEFT: u8 = 0x25;
pub const VK_UP: u8 = 0x26;
pub const VK_RIGHT: u8 = 0x27;
pub const VK_DOWN: u8 = 0x28;
pub const VK_SNAPSHOT: u8 = 0x2C;
pub const VK_INSERT: u8 = 0x2D;
pub const VK_DELETE: u8 = 0x2E;
pub const VK_LWIN: u8 = 0x5B;
pub const VK_RWIN: u8 = 0x5C;
pub const VK_APPS: u8 = 0x5D;
pub const VK_NUMPAD0: u8 = 0x60;
pub const VK_NUMPAD9: u8 = 0x69;
pub const VK_MULTIPLY: u8 = 0x6A;
pub const VK_ADD: u8 = 0x6B;
pub const VK_SUBTRACT: u8 = 0x6D;
pub const VK_DECIMAL: u8 = 0x6E;
pub const VK_DIVIDE: u8 = 0x6F;
pub const VK_F1: u8 = 0x70;
pub const VK_F4: u8 = 0x73;
pub const VK_F10: u8 = 0x79;
pub const VK_F12: u8 = 0x7B;
pub const VK_NUMLOCK: u8 = 0x90;
pub const VK_SCROLL: u8 = 0x91;
pub const VK_LSHIFT: u8 = 0xA0;
pub const VK_RSHIFT: u8 = 0xA1;
pub const VK_LCONTROL: u8 = 0xA2;
pub const VK_RCONTROL: u8 = 0xA3;
pub const VK_LMENU: u8 = 0xA4;
pub const VK_RMENU: u8 = 0xA5;
pub const VK_OEM_102: u8 = 0xE2;
pub const VK_PACKET: u8 = 0xE7;

/// Virtual keys of the set 1 scan codes without a prefix. The keypad's
/// keys are their navigation keys here; NumLock turns them into digits
/// ([`numpad`]).
#[rustfmt::skip]
const PLAIN: [u8; 0x80] = [
    0x00, 0x1B, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x30, 0xBD, 0xBB, 0x08, 0x09, // 00-0F
    0x51, 0x57, 0x45, 0x52, 0x54, 0x59, 0x55, 0x49, 0x4F, 0x50, 0xDB, 0xDD, 0x0D, 0x11, 0x41, 0x53, // 10-1F
    0x44, 0x46, 0x47, 0x48, 0x4A, 0x4B, 0x4C, 0xBA, 0xDE, 0xC0, 0x10, 0xDC, 0x5A, 0x58, 0x43, 0x56, // 20-2F
    0x42, 0x4E, 0x4D, 0xBC, 0xBE, 0xBF, 0x10, 0x6A, 0x12, 0x20, 0x14, 0x70, 0x71, 0x72, 0x73, 0x74, // 30-3F
    0x75, 0x76, 0x77, 0x78, 0x79, 0x90, 0x91, 0x24, 0x26, 0x21, 0x6D, 0x25, 0x0C, 0x27, 0x6B, 0x23, // 40-4F
    0x28, 0x22, 0x2D, 0x2E, 0x2C, 0x00, 0xE2, 0x7A, 0x7B, 0x0C, 0xEE, 0xF1, 0xEA, 0xF9, 0xF5, 0xF3, // 50-5F
    0x00, 0x00, 0xFB, 0x2F, 0x7C, 0x7D, 0x7E, 0x7F, 0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0xED, // 60-6F
    0x00, 0xE9, 0x00, 0xC1, 0x00, 0x00, 0x87, 0x00, 0x00, 0x00, 0x00, 0xEB, 0x09, 0x00, 0xC2, 0x00, // 70-7F
];

/// Scan codes after E0 that have keys of their own.
const E0_CODES: [u8; 38] = [
    0x10, 0x19, 0x1C, 0x1D, 0x20, 0x21, 0x22, 0x24, 0x2E, 0x30, 0x32, 0x35, 0x37, 0x38, 0x46, 0x47, 0x48, 0x49, 0x4B, 0x4D, 0x4F, 0x50,
    0x51, 0x52, 0x53, 0x5B, 0x5C, 0x5D, 0x5F, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x6B, 0x6C, 0x6D,
];

/// The virtual key of set 1 scan code `scan` (E0 prefixed if `e0`),
/// without NumLock's digits; 0 for codes with none (E0 2A and E0 36, the
/// fake shifts, among them).
pub fn vk_of(scan: u8, e0: bool) -> u8 {
    if !e0 {
        return PLAIN.get(usize::from(scan)).copied().unwrap_or(0);
    }
    match scan {
        0x1C => VK_RETURN, // keypad Enter
        0x1D => VK_CONTROL,
        0x35 => VK_DIVIDE,
        0x37 => VK_SNAPSHOT,
        0x38 => VK_MENU,
        0x46 => VK_CANCEL, // Ctrl+Break
        0x47 => VK_HOME,
        0x48 => VK_UP,
        0x49 => VK_PRIOR,
        0x4B => VK_LEFT,
        0x4D => VK_RIGHT,
        0x4F => VK_END,
        0x50 => VK_DOWN,
        0x51 => VK_NEXT,
        0x52 => VK_INSERT,
        0x53 => VK_DELETE,
        0x5B => VK_LWIN,
        0x5C => VK_RWIN,
        0x5D => VK_APPS,
        0x5F => 0x5F, // Sleep
        // Player and volume keys: previous and next track, mute,
        // play/pause, stop, volume down and up.
        0x10 => 0xB1,
        0x19 => 0xB0,
        0x20 => 0xAD,
        0x22 => 0xB3,
        0x24 => 0xB2,
        0x2E => 0xAE,
        0x30 => 0xAF,
        // Browser and launch keys (0x21: calculator, 0x32: browser home).
        0x21 => 0xB7,
        0x32 => 0xAC,
        0x65 => 0xAA,
        0x66 => 0xAB,
        0x67 => 0xA8,
        0x68 => 0xA9,
        0x69 => 0xA7,
        0x6A => 0xA6,
        0x6B => 0xB6,
        0x6C => 0xB4,
        0x6D => 0xB5,
        _ => 0,
    }
}

/// The scan code of virtual key `vk` (MapVirtualKey's MAPVK_VK_TO_VSC_EX:
/// E0 keys with 0xE000 added, Pause 0xE11D), 0 if it has none. The
/// keypad's digits and navigation keys are the keypad's codes, without
/// E0 (as the US layout has them); the generic shift keys are the left
/// ones.
pub fn scan_of(vk: u8) -> u16 {
    match vk {
        VK_RCONTROL => return 0xE01D,
        VK_RMENU => return 0xE038,
        VK_RSHIFT => return 0x36,
        VK_LSHIFT | VK_SHIFT => return 0x2A,
        VK_LCONTROL | VK_CONTROL => return 0x1D,
        VK_LMENU | VK_MENU => return 0x38,
        VK_PAUSE => return 0xE11D,
        VK_NUMPAD0..=VK_NUMPAD9 | VK_DECIMAL => {
            const PAD: [u8; 11] = [0x52, 0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49, 0x53];
            return u16::from(PAD[if vk == VK_DECIMAL { 10 } else { usize::from(vk - VK_NUMPAD0) }]);
        }
        0 => return 0,
        _ => {}
    }
    if let Some(i) = PLAIN.iter().position(|&v| v == vk) {
        return i as u16;
    }
    E0_CODES.iter().find(|&&s| vk_of(s, true) == vk).map_or(0, |&s| 0xE000 | u16::from(s))
}

/// The keypad's navigation key `vk` as the digit NumLock makes it, or
/// `vk`.
pub fn numpad(vk: u8) -> u8 {
    match vk {
        VK_INSERT => VK_NUMPAD0,
        VK_END => VK_NUMPAD0 + 1,
        VK_DOWN => VK_NUMPAD0 + 2,
        VK_NEXT => VK_NUMPAD0 + 3,
        VK_LEFT => VK_NUMPAD0 + 4,
        VK_CLEAR => VK_NUMPAD0 + 5,
        VK_RIGHT => VK_NUMPAD0 + 6,
        VK_HOME => VK_NUMPAD0 + 7,
        VK_UP => VK_NUMPAD0 + 8,
        VK_PRIOR => VK_NUMPAD0 + 9,
        VK_DELETE => VK_DECIMAL,
        v => v,
    }
}

/// The left or right key a shift, Ctrl or Alt key's scan code names
/// (other keys are themselves).
pub fn sided(vk: u8, scan: u8, e0: bool) -> u8 {
    match vk {
        VK_SHIFT if scan == 0x36 => VK_RSHIFT,
        VK_SHIFT => VK_LSHIFT,
        VK_CONTROL if e0 => VK_RCONTROL,
        VK_CONTROL => VK_LCONTROL,
        VK_MENU if e0 => VK_RMENU,
        VK_MENU => VK_LMENU,
        v => v,
    }
}

/// The generic key of a left or right one.
pub fn generic(vk: u8) -> u8 {
    match vk {
        VK_LSHIFT | VK_RSHIFT => VK_SHIFT,
        VK_LCONTROL | VK_RCONTROL => VK_CONTROL,
        VK_LMENU | VK_RMENU => VK_MENU,
        v => v,
    }
}
