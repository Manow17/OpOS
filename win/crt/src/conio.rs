//! `<conio.h>`: keys as they are pressed (`_getch`, `_kbhit`) and text to
//! the console itself, whatever standard input and output are.
//!
//! Measured on Windows: a key without a character gives two values, 0 or
//! 224 and then a code made from its scan code. The second one waits where
//! `_ungetch` puts its character, and what waits there is not echoed by
//! `_getche`. That place holds one character in msvcrt.dll and any number
//! in the UCRT, the first one coming out first. Ctrl+C is a key like the
//! others here (3). Characters are in the console's input code page.
//!
//! Without a console the functions fail (-1). msvcrt.dll reports success
//! for `_putch` and `_cputs` then, which would be untrue.

use crate::misc::invalid;
use crate::state::{self, EINVAL};
use crate::string::len;
use crate::sys::{self, INVALID_HANDLE_VALUE, KeyRecord, Lock, SecurityAttributes};
use alloc::vec::Vec;
use core::cell::UnsafeCell;

const EOF: i32 = -1;
const WEOF: u16 = u16::MAX;

// ------------------------------------------------------------ the console ----

/// The console's input or output, open for one call: the program may have
/// got another console since the last one.
struct Console(usize);

impl Console {
    fn open(name: &str) -> Option<Console> {
        const GENERIC_READ_WRITE: u32 = 0xC000_0000;
        const SHARE_READ_WRITE: u32 = 3;
        const OPEN_EXISTING: u32 = 3;
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: a NUL-terminated name and our structure.
        let h = unsafe { sys::CreateFileW(name.as_ptr(), GENERIC_READ_WRITE, SHARE_READ_WRITE, &SecurityAttributes::new(false), OPEN_EXISTING, 0, 0) };
        (h != INVALID_HANDLE_VALUE).then_some(Console(h))
    }

    fn input() -> Option<Console> {
        Console::open("CONIN$")
    }

    fn output() -> Option<Console> {
        Console::open("CONOUT$")
    }

    /// Waits for a key.
    fn key(&self) -> Option<Key> {
        let mut mode = 0;
        // SAFETY: our handle and variables.
        unsafe {
            // In mode 0 Ctrl+C is a key too.
            sys::GetConsoleMode(self.0, &mut mode);
            sys::SetConsoleMode(self.0, 0);
            let key = loop {
                let (mut record, mut read) = (KeyRecord::default(), 0);
                if sys::ReadConsoleInputW(self.0, &mut record, 1, &mut read) == 0 || read == 0 {
                    break None;
                }
                if let Some(key) = Key::of(&record) {
                    break Some(key);
                }
            };
            sys::SetConsoleMode(self.0, mode);
            key
        }
    }

    /// Whether a key waits to be read.
    fn has_key(&self) -> bool {
        let (mut waiting, mut read) = (0, 0);
        // SAFETY: our handle, variables and buffer.
        unsafe {
            if sys::GetNumberOfConsoleInputEvents(self.0, &mut waiting) == 0 || waiting == 0 {
                return false;
            }
            let mut records = alloc::vec![KeyRecord::default(); waiting as usize];
            sys::PeekConsoleInputW(self.0, records.as_mut_ptr(), waiting, &mut read) != 0 && records.iter().take(read as usize).any(|r| Key::of(r).is_some())
        }
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: our handle.
        unsafe { sys::CloseHandle(self.0) };
    }
}

// --------------------------------------------------------------- the keys ----

/// What pressing a key gives.
enum Key {
    Character(u16),
    /// 0 or 224, then the key's code.
    Extended(u8, u8),
}

impl Key {
    /// The key of an input record; None for other events, a key that is let
    /// go, and keys that give nothing (Shift alone).
    fn of(record: &KeyRecord) -> Option<Key> {
        const KEY_EVENT: u16 = 1;
        if record.kind != KEY_EVENT || record.down == 0 {
            None
        } else if record.character != 0 {
            Some(Key::Character(record.character))
        } else {
            extended(record.scan, record.state).map(|(lead, code)| Key::Extended(lead, code))
        }
    }
}

/// The two values of a key without a character. Alt goes before Ctrl, and
/// Ctrl before Shift. The cursor keys beside the number pad have 224 in
/// front, those on it 0.
fn extended(scan: u16, state: u32) -> Option<(u8, u8)> {
    const ALT: u32 = 0x0003;
    const CTRL: u32 = 0x000C;
    const SHIFT: u32 = 0x0010;
    const ENHANCED: u32 = 0x0100;
    let scan = u8::try_from(scan).ok()?;
    let (alt, ctrl, shift, enhanced) = (state & ALT != 0, state & CTRL != 0, state & SHIFT != 0, state & ENHANCED != 0);
    /// `alt`, `ctrl`, `shift` or `plain`, by what is held.
    macro_rules! held {
        ($alt:expr, $ctrl:expr, $shift:expr, $plain:expr) => {
            if alt { $alt } else if ctrl { $ctrl } else if shift { $shift } else { $plain }
        };
    }
    let cursor = matches!(scan, 0x47..=0x49 | 0x4B | 0x4D | 0x4F..=0x53);
    match scan {
        _ if enhanced => match scan {
            // Enter and / of the number pad.
            0x1C if alt => Some((0, 0xA6)),
            0x35 if alt => Some((0, 0xA4)),
            0x35 if ctrl => Some((0, 0x95)),
            _ if !cursor => None,
            _ if alt => Some((0, scan + 0x50)),
            0x49 if ctrl => Some((224, 0x86)),
            _ if ctrl => Some((224, with_ctrl(scan))),
            _ => Some((224, scan)),
        },
        // F1 to F10, F11 and F12.
        0x3B..=0x44 => Some((0, scan + held!(0x2D, 0x23, 0x19, 0))),
        0x57 | 0x58 => Some((224, scan - 0x57 + held!(0x8B, 0x89, 0x87, 0x85))),
        _ if cursor => held!(None, Some((0, with_ctrl(scan))), None, Some((0, scan))),
        // Tab, and Ctrl+2.
        0x0F => held!(Some((0, 0x0F)), Some((0, 0x94)), Some((0, 0x0F)), None),
        0x03 if ctrl && !alt => Some((0, 0x03)),
        // With Alt the digits, and all other keys as they are.
        0x02..=0x0D if alt => Some((0, scan + 0x76)),
        0x01 | 0x0E..=0x1C | 0x1E..=0x29 | 0x2C..=0x35 if alt => Some((0, scan)),
        _ => None,
    }
}

/// The code of a cursor key with Ctrl.
fn with_ctrl(scan: u8) -> u8 {
    match scan {
        0x47 => 0x77, // Home
        0x48 => 0x8D, // up
        0x49 => 0x84, // Page Up
        0x4B => 0x73, // left
        0x4D => 0x74, // right
        0x4F => 0x75, // End
        0x50 => 0x91, // down
        0x51 => 0x76, // Page Down
        0x52 => 0x92, // Insert
        _ => 0x93,    // Delete
    }
}

// ------------------------------------------------------ what waits to be read ----

struct Waiting(UnsafeCell<Vec<u16>>);
// SAFETY: guarded by LOCK.
unsafe impl Sync for Waiting {}

/// What the next calls get: of the narrow and of the wide functions.
static NARROW: Waiting = Waiting(UnsafeCell::new(Vec::new()));
static WIDE: Waiting = Waiting(UnsafeCell::new(Vec::new()));
/// One reading call at a time.
static LOCK: Lock = Lock::new();

impl Waiting {
    fn with<R>(&self, op: impl FnOnce(&mut Vec<u16>) -> R) -> R {
        // SAFETY: serialised by LOCK.
        LOCK.with(|| op(unsafe { &mut *self.0.get() }))
    }

    fn take(&self) -> Option<u16> {
        self.with(|waiting| (!waiting.is_empty()).then(|| waiting.remove(0)))
    }

    /// Puts a character back; false if there is no room for it.
    fn put(&self, c: u16) -> bool {
        self.with(|waiting| {
            let room = state::ucrt() || waiting.is_empty();
            if room {
                waiting.push(c);
            }
            room
        })
    }

    /// The next value: one that waits, or what `units` makes of a key.
    fn next(&self, units: impl FnOnce(Key) -> Vec<u16>) -> Option<u16> {
        LOCK.with(|| {
            self.take().or_else(|| {
                let units = units(Console::input()?.key()?);
                self.with(|waiting| waiting.extend(&units[1..]));
                Some(units[0])
            })
        })
    }
}

/// A key's values for the narrow functions: bytes.
fn narrow(key: Key) -> Vec<u16> {
    match key {
        Key::Character(c) => {
            let mut bytes = [b'?'; 8];
            // SAFETY: our buffers of the lengths given.
            let n = unsafe { sys::WideCharToMultiByte(sys::GetConsoleCP(), 0, &c, 1, bytes.as_mut_ptr(), bytes.len() as i32, core::ptr::null(), core::ptr::null_mut()) };
            bytes[..n.max(1) as usize].iter().map(|&b| u16::from(b)).collect()
        }
        Key::Extended(lead, code) => alloc::vec![u16::from(lead), u16::from(code)],
    }
}

/// A key's values for the wide functions.
fn wide(key: Key) -> Vec<u16> {
    match key {
        Key::Character(c) => alloc::vec![c],
        Key::Extended(lead, code) => alloc::vec![u16::from(lead), u16::from(code)],
    }
}

// ------------------------------------------------------- the C functions ----

/// `_kbhit`: whether `_getch` would not have to wait.
#[unsafe(no_mangle)]
pub extern "C" fn _kbhit() -> i32 {
    LOCK.with(|| i32::from(NARROW.with(|waiting| !waiting.is_empty()) || Console::input().is_some_and(|c| c.has_key())))
}

#[unsafe(no_mangle)]
pub extern "C" fn _getch() -> i32 {
    NARROW.next(narrow).map_or(EOF, i32::from)
}

/// `_getche`: `_getch`, and the character is shown.
#[unsafe(no_mangle)]
pub extern "C" fn _getche() -> i32 {
    LOCK.with(|| match NARROW.take() {
        Some(c) => i32::from(c),
        None => match _getch() {
            EOF => EOF,
            c => _putch(c),
        },
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn _ungetch(c: i32) -> i32 {
    if c != EOF && NARROW.put(u16::from(c as u8)) { c } else { EOF }
}

#[unsafe(no_mangle)]
pub extern "C" fn _getwch() -> u16 {
    WIDE.next(wide).unwrap_or(WEOF)
}

#[unsafe(no_mangle)]
pub extern "C" fn _getwche() -> u16 {
    LOCK.with(|| match WIDE.take() {
        Some(c) => c,
        None => match _getwch() {
            WEOF => WEOF,
            c => _putwch(c),
        },
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn _ungetwch(c: u16) -> u16 {
    if c != WEOF && WIDE.put(c) { c } else { WEOF }
}

/// Shows bytes of the console's output code page.
fn show(text: &[u8]) -> bool {
    let mut written = 0;
    // SAFETY: the open console, a buffer of that length and our variable.
    Console::output().is_some_and(|c| unsafe { sys::WriteConsoleA(c.0, text.as_ptr(), text.len() as u32, &mut written, 0) != 0 })
}

fn show_wide(text: &[u16]) -> bool {
    let mut written = 0;
    // SAFETY: as above.
    Console::output().is_some_and(|c| unsafe { sys::WriteConsoleW(c.0, text.as_ptr(), text.len() as u32, &mut written, 0) != 0 })
}

#[unsafe(no_mangle)]
pub extern "C" fn _putch(c: i32) -> i32 {
    if !show(&[c as u8]) {
        EOF
    } else if state::ucrt() {
        c
    } else {
        i32::from(c as u8)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _putwch(c: u16) -> u16 {
    if show_wide(&[c]) { c } else { WEOF }
}

/// `_cputs`: 0, or -1 after an error.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _cputs(text: *const u8) -> i32 {
    if text.is_null() {
        invalid(EINVAL);
        return -1;
    }
    // SAFETY: the caller's string.
    if show(unsafe { sys::cstr(text) }) { 0 } else { -1 }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _cputws(text: *const u16) -> i32 {
    if text.is_null() {
        invalid(EINVAL);
        return -1;
    }
    // SAFETY: the caller's string.
    if show_wide(unsafe { core::slice::from_raw_parts(text, len(text)) }) { 0 } else { -1 }
}
