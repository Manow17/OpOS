//! The keyboard: TranslateMessage, the key states (GetKeyState,
//! GetAsyncKeyState, Get/SetKeyboardState), the US layout's functions
//! (MapVirtualKey, ToUnicode, ToAscii, VkKeyScan, GetKeyNameText) and the
//! ways programs make key presses (keybd_event; SendInput is in
//! [`crate::input`]).
//!
//! The kernel's raw input thread turns scan codes into virtual keys and
//! posts key messages to the focus window (kernel/src/gui/router.rs);
//! taking one updates the thread's key state, which TranslateMessage reads
//! to make the character. The characters are the US layout's, as measured
//! on Windows 11 (win/tests/c/inkeys.c):
//!
//! * Shift or Caps Lock make letters capitals (both: small again); Shift
//!   picks the second symbol of the other keys; Caps Lock leaves them.
//! * Ctrl makes letters control characters (1-26), `[` `\` `]` 0x1B-0x1D,
//!   Enter a line feed, Backspace DEL (0x7F), Space and Esc themselves;
//!   Ctrl+Shift also makes 2 NUL, 6 0x1E and `-` 0x1F; Ctrl+Alt (AltGr)
//!   makes nothing.
//! * The keypad's digits make digits whatever the thread's NumLock says
//!   (the key's virtual key says it), nothing with Shift.
//! * TranslateMessage returns TRUE for every key message, character or
//!   not, and posts WM_CHAR for WM_KEYDOWN and WM_SYSCHAR for
//!   WM_SYSKEYDOWN, with the key message's lParam.

use crate::message::Msg;
use crate::sys::*;
use opos_winabi::kbd::{self, *};
use opos_winabi::user as abi;

const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_CHAR: u32 = 0x0102;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_SYSKEYUP: u32 = 0x0105;
const WM_SYSCHAR: u32 = 0x0106;

const VK_OEM_1: u8 = 0xBA;
const VK_OEM_PLUS: u8 = 0xBB;
const VK_OEM_COMMA: u8 = 0xBC;
const VK_OEM_MINUS: u8 = 0xBD;
const VK_OEM_PERIOD: u8 = 0xBE;
const VK_OEM_2: u8 = 0xBF;
const VK_OEM_3: u8 = 0xC0;
const VK_OEM_4: u8 = 0xDB;
const VK_OEM_5: u8 = 0xDC;
const VK_OEM_6: u8 = 0xDD;
const VK_OEM_7: u8 = 0xDE;

fn input(op: u32, a: usize, b: usize, c: usize) -> Result<u64, ()> {
    let mut out = 0u64;
    // SAFETY: a valid out value; the kernel checks the rest.
    check(unsafe { NtUserInput(op as usize, a, b, c, &mut out as *mut u64 as usize) })?;
    Ok(out)
}

/// The kernel's state of the thread's keys.
pub fn key_states() -> [u8; 256] {
    let mut k = [0u8; 256];
    let _ = input(abi::IN_GET_KEYBOARD, k.as_mut_ptr() as usize, 0, 0);
    k
}

fn down(keys: &[u8; 256], vk: u8) -> bool {
    keys[usize::from(vk)] & 0x80 != 0
}

/// The two symbols of the keys that are not letters (unshifted, shifted).
fn symbols(vk: u8) -> Option<(u8, u8)> {
    Some(match vk {
        0x30..=0x39 => (vk, b")!@#$%^&*("[usize::from(vk - 0x30)]),
        VK_OEM_1 => (b';', b':'),
        VK_OEM_PLUS => (b'=', b'+'),
        VK_OEM_COMMA => (b',', b'<'),
        VK_OEM_MINUS => (b'-', b'_'),
        VK_OEM_PERIOD => (b'.', b'>'),
        VK_OEM_2 => (b'/', b'?'),
        VK_OEM_3 => (b'`', b'~'),
        VK_OEM_4 => (b'[', b'{'),
        VK_OEM_5 | VK_OEM_102 => (b'\\', b'|'),
        VK_OEM_6 => (b']', b'}'),
        VK_OEM_7 => (b'\'', b'"'),
        _ => return None,
    })
}

/// The character key `vk` makes with key state `keys` (US layout), if
/// any.
pub fn char_of(vk: u8, keys: &[u8; 256]) -> Option<u16> {
    let shift = down(keys, VK_SHIFT);
    let ctrl = down(keys, VK_CONTROL);
    let alt = down(keys, VK_MENU);
    let caps = keys[usize::from(VK_CAPITAL)] & 1 != 0;
    if ctrl && alt {
        return None;
    }
    let c: u8 = match vk {
        0x41..=0x5A if ctrl => vk - 0x40,
        0x41..=0x5A => {
            if shift != caps {
                vk
            } else {
                vk + 0x20
            }
        }
        VK_SPACE => b' ',
        VK_RETURN if ctrl => 0x0A,
        VK_RETURN => 0x0D,
        VK_TAB if ctrl => return None,
        VK_TAB => 0x09,
        VK_BACK if ctrl => 0x7F,
        VK_BACK => 0x08,
        VK_ESCAPE => 0x1B,
        VK_NUMPAD0..=VK_NUMPAD9 | VK_DECIMAL if shift || ctrl => return None,
        VK_NUMPAD0..=VK_NUMPAD9 => b'0' + (vk - VK_NUMPAD0),
        VK_DECIMAL => b'.',
        VK_MULTIPLY | VK_ADD | VK_SUBTRACT | VK_DIVIDE if ctrl => return None,
        VK_MULTIPLY => b'*',
        VK_ADD => b'+',
        VK_SUBTRACT => b'-',
        VK_DIVIDE => b'/',
        _ => {
            let (plain, shifted) = symbols(vk)?;
            if ctrl {
                match (vk, shift) {
                    (VK_OEM_4, _) => 0x1B,
                    (VK_OEM_5 | VK_OEM_102, _) => 0x1C,
                    (VK_OEM_6, _) => 0x1D,
                    (0x32, true) => 0x00,
                    (0x36, true) => 0x1E,
                    (VK_OEM_MINUS, true) => 0x1F,
                    _ => return None,
                }
            } else if shift {
                shifted
            } else {
                plain
            }
        }
    };
    Some(u16::from(c))
}

// ------------------------------------------------------ translation ----

/// The character of the last VK_PACKET key message the thread took (the
/// kernel carries it in wParam's high word, which programs do not see).
static PACKET_CHAR: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// The last key message taken from the keyboard: message, wParam, lParam.
static LAST_KEY: [core::sync::atomic::AtomicUsize; 3] =
    [core::sync::atomic::AtomicUsize::new(0), core::sync::atomic::AtomicUsize::new(0), core::sync::atomic::AtomicUsize::new(0)];

/// Whether a key message is the last one taken from the keyboard (not one
/// sent or posted).
pub fn from_input(msg: u32, wp: usize, lp: isize) -> bool {
    use core::sync::atomic::Ordering::Relaxed;
    LAST_KEY[0].load(Relaxed) == msg as usize && LAST_KEY[1].load(Relaxed) == wp & 0xFFFF && LAST_KEY[2].load(Relaxed) == lp as usize
}

/// A key message as the program gets it: a VK_PACKET's character is
/// kept for TranslateMessage.
pub fn taken(m: &mut Msg) {
    use core::sync::atomic::Ordering::Relaxed;
    LAST_KEY[0].store(m.message as usize, Relaxed);
    LAST_KEY[1].store(m.wparam & 0xFFFF, Relaxed);
    LAST_KEY[2].store(m.lparam as usize, Relaxed);
    if m.wparam & 0xFFFF == usize::from(VK_PACKET) {
        PACKET_CHAR.store((m.wparam >> 16) as u32 & 0xFFFF, core::sync::atomic::Ordering::Relaxed);
        m.wparam &= 0xFFFF;
    }
}

fn translate(m: &Msg) -> i32 {
    let char_msg = match m.message {
        WM_KEYDOWN => WM_CHAR,
        WM_SYSKEYDOWN => WM_SYSCHAR,
        WM_KEYUP | WM_SYSKEYUP => return 1,
        _ => return 0,
    };
    let vk = m.wparam as u8;
    let c = if vk == VK_PACKET {
        Some(PACKET_CHAR.load(core::sync::atomic::Ordering::Relaxed) as u16).filter(|&c| c != 0)
    } else {
        char_of(vk, &key_states())
    };
    if let Some(c) = c {
        crate::message::PostMessageW(m.hwnd, char_msg, usize::from(c), m.lparam);
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TranslateMessage(m: *const Msg) -> i32 {
    if m.is_null() {
        return 0;
    }
    // SAFETY: the caller's MSG.
    let m = unsafe { m.read() };
    translate(&m)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TranslateMessageEx(m: *const Msg, _flags: u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { TranslateMessage(m) }
}

// ------------------------------------------------------- key states ----

#[unsafe(no_mangle)]
pub extern "system" fn GetKeyState(vk: i32) -> i16 {
    let s = input(abi::IN_KEY_STATE, vk as u8 as usize, 0, 0).unwrap_or(0) as u8;
    ((if s & 0x80 != 0 { 0xFF80u16 } else { 0 }) | u16::from(s & 1)) as i16
}

#[unsafe(no_mangle)]
pub extern "system" fn GetAsyncKeyState(vk: i32) -> i16 {
    input(abi::IN_ASYNC_KEY_STATE, vk as u8 as usize, 0, 0).unwrap_or(0) as u16 as i16
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKeyboardState(out: *mut u8) -> i32 {
    if out.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    i32::from(input(abi::IN_GET_KEYBOARD, out as usize, 0, 0).is_ok())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetKeyboardState(keys: *const u8) -> i32 {
    if keys.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    i32::from(input(abi::IN_SET_KEYBOARD, keys as usize, 0, 0).is_ok())
}

// -------------------------------------------------------- the layout ----

const MAPVK_VK_TO_VSC: u32 = 0;
const MAPVK_VSC_TO_VK: u32 = 1;
const MAPVK_VK_TO_CHAR: u32 = 2;
const MAPVK_VSC_TO_VK_EX: u32 = 3;
const MAPVK_VK_TO_VSC_EX: u32 = 4;
/// The US layout's handle (HKL): language and layout 0409.
pub const US_LAYOUT: usize = 0x0409_0409;

fn map_key(code: u32, kind: u32) -> u32 {
    let vk_of_scan = |code: u32| {
        let e0 = code >> 8 == 0xE0;
        if code >> 8 != 0 && !e0 {
            return 0;
        }
        kbd::vk_of(code as u8, e0)
    };
    match kind {
        MAPVK_VK_TO_VSC => {
            let s = kbd::scan_of(code as u8);
            if s >> 8 == 0xE1 { 0 } else { u32::from(s & 0xFF) }
        }
        MAPVK_VK_TO_VSC_EX => u32::from(kbd::scan_of(code as u8)),
        MAPVK_VSC_TO_VK => u32::from(kbd::generic(vk_of_scan(code))),
        MAPVK_VSC_TO_VK_EX => {
            let v = vk_of_scan(code);
            u32::from(kbd::sided(v, code as u8, code >> 8 == 0xE0))
        }
        MAPVK_VK_TO_CHAR => match char_of(code as u8, &[0; 256]) {
            Some(c) if (0x61..=0x7A).contains(&c) => u32::from(c - 0x20),
            Some(c) => u32::from(c),
            None => 0,
        },
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn MapVirtualKeyW(code: u32, kind: u32) -> u32 {
    map_key(code, kind)
}

#[unsafe(no_mangle)]
pub extern "system" fn MapVirtualKeyA(code: u32, kind: u32) -> u32 {
    map_key(code, kind)
}

#[unsafe(no_mangle)]
pub extern "system" fn MapVirtualKeyExW(code: u32, kind: u32, _layout: usize) -> u32 {
    map_key(code, kind)
}

#[unsafe(no_mangle)]
pub extern "system" fn MapVirtualKeyExA(code: u32, kind: u32, _layout: usize) -> u32 {
    map_key(code, kind)
}

/// ToUnicode's answer: the character (or none) key `vk` makes with
/// `keys`; a key going up (bit 15 of `scan`) makes none.
unsafe fn to_char(vk: u32, scan: u32, keys: *const u8) -> Option<u16> {
    if scan & 0x8000 != 0 || keys.is_null() {
        return None;
    }
    let mut k = [0u8; 256];
    // SAFETY: the caller's 256 key states.
    unsafe { core::ptr::copy_nonoverlapping(keys, k.as_mut_ptr(), 256) };
    char_of(vk as u8, &k)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ToUnicodeEx(vk: u32, scan: u32, keys: *const u8, buf: *mut u16, cap: i32, _flags: u32, _layout: usize) -> i32 {
    // SAFETY: the caller's key states.
    match unsafe { to_char(vk, scan, keys) } {
        Some(c) if cap > 0 && !buf.is_null() => {
            // SAFETY: the caller's buffer of `cap` units.
            unsafe {
                buf.write(c);
                if cap > 1 {
                    buf.add(1).write(0);
                }
            }
            1
        }
        _ => {
            // No character: the buffer is left empty.
            if cap > 0 && !buf.is_null() {
                // SAFETY: the caller's buffer of `cap` units.
                unsafe { buf.write(0) };
            }
            0
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ToUnicode(vk: u32, scan: u32, keys: *const u8, buf: *mut u16, cap: i32, flags: u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { ToUnicodeEx(vk, scan, keys, buf, cap, flags, US_LAYOUT) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ToAsciiEx(vk: u32, scan: u32, keys: *const u8, out: *mut u16, _flags: u32, _layout: usize) -> i32 {
    // SAFETY: the caller's key states.
    match unsafe { to_char(vk, scan, keys) } {
        Some(c) if !out.is_null() => {
            // SAFETY: the caller's WORD.
            unsafe { out.write(c) };
            1
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ToAscii(vk: u32, scan: u32, keys: *const u8, out: *mut u16, flags: u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { ToAsciiEx(vk, scan, keys, out, flags, US_LAYOUT) }
}

/// VkKeyScan: the key and shift state (1 Shift, 2 Ctrl) that make `c`,
/// the main keys before the keypad; -1 if none does.
fn key_scan(c: u16) -> i16 {
    let keys = (0x08u8..=0x5A).chain(0xBA..=0xE2).chain(0x60..=0x6F);
    for vk in keys {
        for mods in 0..4u8 {
            let mut k = [0u8; 256];
            if mods & 1 != 0 {
                k[usize::from(VK_SHIFT)] = 0x80;
            }
            if mods & 2 != 0 {
                k[usize::from(VK_CONTROL)] = 0x80;
            }
            if char_of(vk, &k) == Some(c) {
                return ((u16::from(mods) << 8) | u16::from(vk)) as i16;
            }
        }
    }
    -1
}

#[unsafe(no_mangle)]
pub extern "system" fn VkKeyScanW(c: u16) -> i16 {
    key_scan(c)
}

#[unsafe(no_mangle)]
pub extern "system" fn VkKeyScanA(c: u8) -> i16 {
    key_scan(u16::from(c))
}

#[unsafe(no_mangle)]
pub extern "system" fn VkKeyScanExW(c: u16, _layout: usize) -> i16 {
    key_scan(c)
}

#[unsafe(no_mangle)]
pub extern "system" fn VkKeyScanExA(c: u8, _layout: usize) -> i16 {
    key_scan(u16::from(c))
}

/// The names GetKeyNameText gives keys that make no character (Windows's
/// US names).
fn key_name(scan: u8, e0: bool) -> Option<&'static str> {
    Some(match (scan, e0) {
        (0x01, false) => "Esc",
        (0x0E, false) => "Backspace",
        (0x0F, false) => "Tab",
        (0x1C, false) => "Enter",
        (0x1C, true) => "Num Enter",
        (0x1D, false) => "Ctrl",
        (0x1D, true) => "Right Ctrl",
        (0x2A, false) => "Shift",
        (0x36, false) => "Right Shift",
        (0x35, true) => "Num /",
        (0x37, false) => "Num *",
        (0x37, true) => "Prnt Scrn",
        (0x38, false) => "Alt",
        (0x38, true) => "Right Alt",
        (0x39, false) => "Space",
        (0x3A, false) => "Caps Lock",
        (0x45, _) => "Num Lock",
        (0x46, false) => "Scroll Lock",
        (0x46, true) => "Break",
        (0x47, false) => "Num 7",
        (0x48, false) => "Num 8",
        (0x49, false) => "Num 9",
        (0x4A, false) => "Num -",
        (0x4B, false) => "Num 4",
        (0x4C, false) => "Num 5",
        (0x4D, false) => "Num 6",
        (0x4E, false) => "Num +",
        (0x4F, false) => "Num 1",
        (0x50, false) => "Num 2",
        (0x51, false) => "Num 3",
        (0x52, false) => "Num 0",
        (0x53, false) => "Num Del",
        (0x54, false) => "Sys Req",
        (0x47, true) => "Home",
        (0x48, true) => "Up",
        (0x49, true) => "Page Up",
        (0x4B, true) => "Left",
        (0x4D, true) => "Right",
        (0x4F, true) => "End",
        (0x50, true) => "Down",
        (0x51, true) => "Page Down",
        (0x52, true) => "Insert",
        (0x53, true) => "Delete",
        (0x5B, true) => "Left Windows",
        (0x5C, true) => "Right Windows",
        (0x5D, true) => "Application",
        _ => return None,
    })
}

/// GetKeyNameText's name of the key in a key message's lParam.
fn name_of(lparam: i32) -> Option<alloc::vec::Vec<u16>> {
    let scan = (lparam >> 16) as u8;
    let e0 = lparam & (1 << 24) != 0;
    if let Some(n) = key_name(scan, e0) {
        return Some(n.encode_utf16().collect());
    }
    if (0x3B..=0x44).contains(&scan) || scan == 0x57 || scan == 0x58 {
        let n = if scan >= 0x57 { scan - 0x57 + 11 } else { scan - 0x3A };
        let mut v = alloc::vec![u16::from(b'F')];
        if n >= 10 {
            v.push(u16::from(b'0' + n / 10));
        }
        v.push(u16::from(b'0' + n % 10));
        return Some(v);
    }
    let vk = kbd::vk_of(scan, e0);
    let c = char_of(vk, &[0; 256])?;
    let c = if (0x61..=0x7A).contains(&c) { c - 0x20 } else { c };
    Some(alloc::vec![c])
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKeyNameTextW(lparam: i32, buf: *mut u16, cap: i32) -> i32 {
    let Some(n) = name_of(lparam) else { return 0 };
    if buf.is_null() || cap <= 0 {
        return 0;
    }
    let k = n.len().min(cap as usize - 1);
    // SAFETY: the caller's buffer of `cap` units.
    unsafe {
        core::ptr::copy_nonoverlapping(n.as_ptr(), buf, k);
        buf.add(k).write(0);
    }
    k as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKeyNameTextA(lparam: i32, buf: *mut u8, cap: i32) -> i32 {
    let Some(n) = name_of(lparam) else { return 0 };
    if buf.is_null() || cap <= 0 {
        return 0;
    }
    let k = n.len().min(cap as usize - 1);
    for (i, &c) in n[..k].iter().enumerate() {
        // SAFETY: the caller's buffer of `cap` bytes (the names are ASCII).
        unsafe { buf.add(i).write(c as u8) };
    }
    // SAFETY: as above.
    unsafe { buf.add(k).write(0) };
    k as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetKeyboardLayout(_thread: u32) -> usize {
    US_LAYOUT
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKeyboardLayoutList(cap: i32, out: *mut usize) -> i32 {
    if cap > 0 && !out.is_null() {
        // SAFETY: the caller's array.
        unsafe { out.write(US_LAYOUT) };
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKeyboardLayoutNameW(out: *mut u16) -> i32 {
    if out.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    for (i, c) in "00000409\0".encode_utf16().enumerate() {
        // SAFETY: KL_NAMELENGTH (9) units.
        unsafe { out.add(i).write(c) };
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKeyboardLayoutNameA(out: *mut u8) -> i32 {
    if out.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    for (i, c) in b"00000409\0".iter().enumerate() {
        // SAFETY: KL_NAMELENGTH (9) bytes.
        unsafe { out.add(i).write(*c) };
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn ActivateKeyboardLayout(_layout: usize, _flags: u32) -> usize {
    US_LAYOUT
}

#[unsafe(no_mangle)]
pub extern "system" fn GetKeyboardType(which: i32) -> i32 {
    match which {
        0 => 4,  // an enhanced 101/102-key keyboard
        2 => 12, // its function keys
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn keybd_event(vk: u8, scan: u8, flags: u32, extra: usize) {
    let mut r = [0u8; abi::INPUT_RECORD_SIZE];
    r[0] = 1; // INPUT_KEYBOARD
    r[8..10].copy_from_slice(&u16::from(vk).to_le_bytes());
    r[10..12].copy_from_slice(&u16::from(scan).to_le_bytes());
    r[12..16].copy_from_slice(&(flags & 0xF).to_le_bytes());
    r[24..32].copy_from_slice(&(extra as u64).to_le_bytes());
    crate::input::send_records(&r, 1);
}
