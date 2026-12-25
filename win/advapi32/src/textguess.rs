//! `IsTextUnicode`: whether bytes look like UTF-16 text.
//!
//! The statistics are those that give Windows's answers for the texts of
//! `win/tests/c/advmisc.c`, its well-known mistake included ("bush hid the
//! facts" is taken for Chinese): in text of one script the low bytes change
//! from character to character much more than the high ones.

const STATISTICS: u32 = 0x2;
const SIGNATURE: u32 = 0x8;
const REVERSE_SIGNATURE: u32 = 0x80;
const ILLEGAL_CHARS: u32 = 0x100;
const ODD_LENGTH: u32 = 0x200;
const NULL_BYTES: u32 = 0x1000;
/// IS_TEXT_UNICODE_ASCII16 and its reverse, _CONTROLS and its reverse.
const ASCII: u32 = 0x1;
const CONTROLS: u32 = 0x4;
/// By how much the reverse tests' bits are shifted.
const REVERSE: u32 = 4;

/// IS_TEXT_UNICODE_UNICODE_MASK and what speaks against it.
const FOR: u32 = 0x100F;
const AGAINST: u32 = 0x0FF0;

/// The sum of the changes from one byte to the next, from 0 on.
fn changes(bytes: impl Iterator<Item = u8>) -> usize {
    let mut last = 0;
    bytes.map(|b| usize::from(core::mem::replace(&mut last, b).abs_diff(b))).sum()
}

/// The tests that say yes.
fn tests(text: &[u8]) -> u32 {
    let units = || text.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]));
    let all = |f: fn(u16) -> bool| units().all(f);
    let any = |f: fn(u16) -> bool| units().any(f);
    let ascii = |c: u16| (1..0x80).contains(&c);
    let control = |c: u16| matches!(c, 0x0A | 0x0D | 0x20 | 0x3000);
    match units().next() {
        Some(0xFEFF) => return SIGNATURE,
        Some(0xFFFE) => return REVERSE_SIGNATURE | ILLEGAL_CHARS,
        _ => {}
    }
    let low = changes(text.iter().step_by(2).copied());
    let high = changes(text.iter().skip(1).step_by(2).copied());
    let last = units().count() - 1;
    let illegal = units().enumerate().any(|(i, c)| matches!(c, 0xFFFE | 0xFFFF | 0x0A0D) || (c == 0 && i != last));
    let found = [
        (ASCII, all(ascii)),
        (ASCII << REVERSE, all(|c| (1..0x80).contains(&c.swap_bytes()))),
        (STATISTICS, 3 * high < low),
        (STATISTICS << REVERSE, 3 * low < high),
        (CONTROLS, any(control)),
        (CONTROLS << REVERSE, any(|c| matches!(c.swap_bytes(), 0x0A | 0x0D | 0x20))),
        (ILLEGAL_CHARS, illegal),
        (ODD_LENGTH, text.len() % 2 != 0),
        (NULL_BYTES, any(|c| c != 0 && (c < 0x100 || c & 0xFF == 0))),
    ];
    found.into_iter().filter(|f| f.1).map(|f| f.0).sum()
}

/// `tests_wanted` names the tests and gets those that said yes; without it
/// the statistics count.
///
/// # Safety
/// `text` has `length` readable bytes, `tests_wanted` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsTextUnicode(text: *const u8, length: i32, tests_wanted: *mut u32) -> i32 {
    // SAFETY: the caller's variable.
    let wanted = unsafe { tests_wanted.as_mut() };
    if text.is_null() || length < 2 {
        if let Some(wanted) = wanted {
            *wanted = ASCII | CONTROLS;
        }
        return 0;
    }
    // SAFETY: the caller's buffer.
    let tests = tests(unsafe { core::slice::from_raw_parts(text, length as usize) });
    let shown = match wanted {
        Some(wanted) => {
            *wanted &= tests;
            *wanted
        }
        None => tests,
    };
    i32::from(shown & FOR != 0 && shown & AGAINST == 0)
}
