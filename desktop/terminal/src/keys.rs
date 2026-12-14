//! Keys typed in the Terminal's window as the console's INPUT_RECORDs:
//! one key event for each WM_KEYDOWN (with the character TranslateMessage
//! made of it, if any) and each WM_KEYUP, the virtual key, scan code and
//! the state of the shift keys and locks, as Windows's console makes them.
//! Pasted text becomes key events too: a press and a release for each
//! character, with the key and shift state that type it on a US
//! keyboard, and one Enter for each line break.

use crate::sys::{self, Msg};
use alloc::vec::Vec;

pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_KEYUP: u32 = 0x0101;
pub const WM_CHAR: u32 = 0x0102;
pub const WM_SYSKEYDOWN: u32 = 0x0104;
pub const WM_SYSKEYUP: u32 = 0x0105;
pub const WM_SYSCHAR: u32 = 0x0106;
const PM_REMOVE: u32 = 1;

const KEY_EVENT: u16 = 1;
const RIGHT_ALT_PRESSED: u32 = 0x01;
const LEFT_ALT_PRESSED: u32 = 0x02;
const RIGHT_CTRL_PRESSED: u32 = 0x04;
const LEFT_CTRL_PRESSED: u32 = 0x08;
const SHIFT_PRESSED: u32 = 0x10;
const NUMLOCK_ON: u32 = 0x20;
const SCROLLLOCK_ON: u32 = 0x40;
const CAPSLOCK_ON: u32 = 0x80;
const ENHANCED_KEY: u32 = 0x100;

pub const VK_SHIFT: i32 = 0x10;
pub const VK_CONTROL: i32 = 0x11;
pub const VK_MENU: i32 = 0x12;
const VK_CAPITAL: i32 = 0x14;
const VK_NUMLOCK: i32 = 0x90;
const VK_SCROLL: i32 = 0x91;
const VK_RCONTROL: i32 = 0xA3;
const VK_RMENU: i32 = 0xA5;
pub const VK_F4: usize = 0x73;

pub type Record = [u8; 20];

fn record(down: bool, vk: u16, scan: u16, ch: u16, state: u32) -> Record {
    let mut r = [0u8; 20];
    r[0..2].copy_from_slice(&KEY_EVENT.to_le_bytes());
    r[4..8].copy_from_slice(&i32::from(down).to_le_bytes());
    r[8..10].copy_from_slice(&1u16.to_le_bytes());
    r[10..12].copy_from_slice(&vk.to_le_bytes());
    r[12..14].copy_from_slice(&scan.to_le_bytes());
    r[14..16].copy_from_slice(&ch.to_le_bytes());
    r[16..20].copy_from_slice(&state.to_le_bytes());
    r
}

pub fn pressed(vk: i32) -> bool {
    // SAFETY: a plain call.
    unsafe { sys::GetKeyState(vk) < 0 }
}

fn toggled(vk: i32) -> bool {
    // SAFETY: a plain call.
    unsafe { sys::GetKeyState(vk) & 1 != 0 }
}

/// dwControlKeyState now.
fn control_state(enhanced: bool) -> u32 {
    let mut s = 0;
    if pressed(VK_SHIFT) {
        s |= SHIFT_PRESSED;
    }
    if pressed(VK_CONTROL) {
        s |= if pressed(VK_RCONTROL) { RIGHT_CTRL_PRESSED } else { LEFT_CTRL_PRESSED };
    }
    if pressed(VK_MENU) {
        s |= if pressed(VK_RMENU) { RIGHT_ALT_PRESSED } else { LEFT_ALT_PRESSED };
    }
    if toggled(VK_CAPITAL) {
        s |= CAPSLOCK_ON;
    }
    if toggled(VK_NUMLOCK) {
        s |= NUMLOCK_ON;
    }
    if toggled(VK_SCROLL) {
        s |= SCROLLLOCK_ON;
    }
    if enhanced {
        s |= ENHANCED_KEY;
    }
    s
}

/// Takes away the character TranslateMessage posted for key message `m`
/// (the Terminal keeps the key for itself).
pub fn drop_char(hwnd: usize, m: u32) {
    let want = if m == WM_KEYDOWN { WM_CHAR } else { WM_SYSCHAR };
    let mut next = Msg::default();
    // SAFETY: a MSG to fill.
    unsafe { sys::PeekMessageW(&mut next, hwnd, want, want, PM_REMOVE) };
}

/// `text` as typed keys: a press and a release for each character; CR LF,
/// CR and LF each one Enter.
pub fn text_records(text: &[u16]) -> Vec<Record> {
    const VK_RETURN: u16 = 0x0D;
    const MAPVK_VK_TO_VSC: u32 = 0;
    let locks = control_state(false) & (NUMLOCK_ON | SCROLLLOCK_ON | CAPSLOCK_ON);
    let mut out = Vec::with_capacity(text.len() * 2);
    let mut i = 0;
    while i < text.len() {
        let mut ch = text[i];
        i += 1;
        if ch == u16::from(b'\n') || ch == u16::from(b'\r') {
            if ch == u16::from(b'\r') && text.get(i) == Some(&u16::from(b'\n')) {
                i += 1;
            }
            ch = u16::from(b'\r');
        }
        let (vk, state) = if ch == u16::from(b'\r') {
            (VK_RETURN, 0)
        } else {
            // SAFETY: a plain call.
            let k = unsafe { sys::VkKeyScanW(ch) };
            if k == -1 {
                (0, 0)
            } else {
                let shifts = (k >> 8) as u32;
                let mut st = 0;
                if shifts & 1 != 0 {
                    st |= SHIFT_PRESSED;
                }
                if shifts & 2 != 0 {
                    st |= LEFT_CTRL_PRESSED;
                }
                if shifts & 4 != 0 {
                    st |= LEFT_ALT_PRESSED;
                }
                ((k & 0xFF) as u16, st)
            }
        };
        // SAFETY: a plain call.
        let scan = if vk == 0 { 0 } else { (unsafe { sys::MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) }) as u16 };
        out.push(record(true, vk, scan, ch, state | locks));
        out.push(record(false, vk, scan, ch, state | locks));
    }
    out
}

/// What the key events of a window have typed.
pub struct Keys {
    /// The character each virtual key typed when it went down (its
    /// key-up event carries it too).
    chars: [u16; 256],
}

impl Keys {
    pub fn new() -> Keys {
        Keys { chars: [0; 256] }
    }

    /// The records for keyboard message `m` (`wp`, `lp`) to window `hwnd`.
    pub fn records(&mut self, hwnd: usize, m: u32, wp: usize, lp: isize) -> Vec<Record> {
        let vk = (wp & 0xFF) as u16;
        let scan = ((lp >> 16) & 0xFF) as u16;
        let enhanced = lp & (1 << 24) != 0;
        match m {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                // The character TranslateMessage posted for this key.
                let mut ch = 0u16;
                let mut next = Msg::default();
                let want = if m == WM_KEYDOWN { WM_CHAR } else { WM_SYSCHAR };
                // SAFETY: a MSG to fill.
                if unsafe { sys::PeekMessageW(&mut next, hwnd, want, want, PM_REMOVE) } != 0 {
                    ch = next.wparam as u16;
                }
                self.chars[usize::from(vk)] = ch;
                alloc::vec![record(true, vk, scan, ch, control_state(enhanced))]
            }
            WM_KEYUP | WM_SYSKEYUP => {
                let ch = core::mem::take(&mut self.chars[usize::from(vk)]);
                alloc::vec![record(false, vk, scan, ch, control_state(enhanced))]
            }
            // A character without a key (posted by a program): a press
            // and release of no key.
            _ => {
                let ch = wp as u16;
                let s = control_state(false);
                alloc::vec![record(true, 0, 0, ch, s), record(false, 0, 0, ch, s)]
            }
        }
    }
}
