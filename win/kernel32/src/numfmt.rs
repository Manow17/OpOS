//! Numbers and amounts of money as text: GetNumberFormat and
//! GetCurrencyFormat.
//!
//! Measured on Windows 11 (k32num.c): a number is an optional `-`, digits and
//! an optional `.` with digits, of any length (nothing at all is 0), rounded
//! half away from zero; what rounds to zero has no sign. In a grouping of 32
//! the last group is of three digits and all before it of two; a 0 at its end
//! (30) leaves the digits before the last named group together.

use crate::culture::Culture;
use crate::error::{ERROR_INVALID_PARAMETER, SetLastError};
use crate::file::{ansi_arg, wide_z};
use crate::nls::to_ansi;
use crate::out::counted;
use alloc::vec::Vec;

const ERROR_INVALID_FLAGS: u32 = 1004;
const LOCALE_NOUSEROVERRIDE: u32 = 0x8000_0000;
const LOCALE_USE_CP_ACP: u32 = 0x4000_0000;

const ZERO: u16 = b'0' as u16;
const MAX_SEPARATOR: usize = 3;
const MAX_SYMBOL: usize = 12;

/// NUMBERFMTW and NUMBERFMTA.
#[repr(C)]
pub struct NumberFormat<T> {
    digits: u32,
    leading_zero: u32,
    grouping: u32,
    decimal: *const T,
    thousand: *const T,
    negative: u32,
}

/// CURRENCYFMTW and CURRENCYFMTA.
#[repr(C)]
pub struct CurrencyFormat<T> {
    digits: u32,
    leading_zero: u32,
    grouping: u32,
    decimal: *const T,
    thousand: *const T,
    negative: u32,
    positive: u32,
    symbol: *const T,
}

/// How the digits are written.
struct Style {
    digits: usize,
    leading_zero: bool,
    grouping: u32,
    decimal: Vec<u16>,
    thousand: Vec<u16>,
}

/// Where the sign, the number (`n`) and the symbol (`$`) stand: by
/// NegativeOrder of a number, and NegativeOrder and PositiveOrder of money.
const NUMBER_NEGATIVE: [&str; 5] = ["(n)", "-n", "- n", "n-", "n -"];
const MONEY_NEGATIVE: [&str; 16] = ["($n)", "-$n", "$-n", "$n-", "(n$)", "-n$", "n-$", "n$-", "-n $", "-$ n", "n $-", "$ n-", "$ -n", "n- $", "($ n)", "(n $)"];
const MONEY_POSITIVE: [&str; 4] = ["$n", "n$", "$ n", "n $"];

/// A string of the caller's, in either form.
trait Text: Copy + Default {
    fn wide(p: *const Self) -> Option<Vec<u16>>;
    fn own(s: &[u16]) -> Vec<Self>;
}

impl Text for u16 {
    fn wide(p: *const u16) -> Option<Vec<u16>> {
        (!p.is_null()).then(|| wide_z(p).to_vec())
    }
    fn own(s: &[u16]) -> Vec<u16> {
        s.to_vec()
    }
}

impl Text for u8 {
    fn wide(p: *const u8) -> Option<Vec<u16>> {
        (!p.is_null()).then(|| wide_z(ansi_arg(p).as_ptr()).to_vec())
    }
    fn own(s: &[u16]) -> Vec<u8> {
        to_ansi(s)
    }
}

impl Style {
    fn default() -> Style {
        Style { digits: 2, leading_zero: true, grouping: 3, decimal: alloc::vec![u16::from(b'.')], thousand: alloc::vec![u16::from(b',')] }
    }

    fn given<T: Text>(digits: u32, leading_zero: u32, grouping: u32, decimal: *const T, thousand: *const T) -> Option<Style> {
        let separator = |p| T::wide(p).filter(|s| s.len() <= MAX_SEPARATOR && !has_digit(s));
        let s = Style { digits: digits as usize, leading_zero: leading_zero != 0, grouping, decimal: separator(decimal)?, thousand: separator(thousand)? };
        let good = digits <= 9 && leading_zero <= 1 && grouping <= 9999 && (digits == 0 || !s.decimal.is_empty());
        good.then_some(s)
    }

    /// Writes `value`; whether it is below zero, and the digits. None if it is
    /// no number.
    fn write(&self, value: &[u16]) -> Option<(bool, Vec<u16>)> {
        let (minus, value) = match value {
            [0x2D, rest @ ..] => (true, rest),
            _ => (false, value),
        };
        let mut halves = value.splitn(2, |&c| c == u16::from(b'.'));
        let (whole, part) = (halves.next().unwrap_or_default(), halves.next().unwrap_or_default());
        if !whole.iter().chain(part).all(|c| (0x30..=0x39).contains(c)) {
            return None;
        }
        // All the digits that stay, with one 0 before them to carry into.
        let kept = part.iter().copied().chain(core::iter::repeat(ZERO)).take(self.digits);
        let mut all: Vec<u16> = [ZERO].into_iter().chain(whole.iter().copied()).chain(kept).collect();
        if part.get(self.digits).is_some_and(|&c| c >= u16::from(b'5')) {
            for d in all.iter_mut().rev() {
                if *d != ZERO + 9 {
                    *d += 1;
                    break;
                }
                *d = ZERO;
            }
        }
        let below = minus && all.iter().any(|&d| d != ZERO);
        let (whole, part) = all.split_at(all.len() - self.digits);
        let first = whole.iter().position(|&d| d != ZERO).unwrap_or(whole.len());
        let mut out = self.grouped(&whole[first..]);
        if first == whole.len() && (self.leading_zero || part.is_empty()) {
            out.push(ZERO);
        }
        if !part.is_empty() {
            out.extend_from_slice(&self.decimal);
            out.extend_from_slice(part);
        }
        Some((below, out))
    }

    fn grouped(&self, digits: &[u16]) -> Vec<u16> {
        // The sizes of the groups from the right, 0 for all that is left.
        let mut sizes = Vec::new();
        let mut g = self.grouping;
        while g > 0 {
            sizes.insert(0, (g % 10) as usize);
            g /= 10;
        }
        let mut groups = Vec::new();
        let mut rest = digits;
        let mut i = 0;
        while !rest.is_empty() {
            let size = sizes.get(i).or(sizes.last()).copied().unwrap_or(0);
            let at = if size == 0 { 0 } else { rest.len().saturating_sub(size) };
            groups.push(&rest[at..]);
            rest = &rest[..at];
            i += 1;
        }
        groups.reverse();
        groups.join(&self.thousand[..])
    }
}

fn has_digit(s: &[u16]) -> bool {
    s.iter().any(|c| (0x30..=0x39).contains(c))
}

/// Puts the number and the symbol where `order` says.
fn laid_out(order: &str, number: &[u16], symbol: &[u16]) -> Vec<u16> {
    let mut out = Vec::new();
    for b in order.bytes() {
        match b {
            b'n' => out.extend_from_slice(number),
            b'$' => out.extend_from_slice(symbol),
            _ => out.push(u16::from(b)),
        }
    }
    out
}

/// The locale, if the arguments go together.
fn check(culture: Option<Culture>, flags: u32, own_format: bool) -> Result<Culture, u32> {
    let known = if own_format { LOCALE_USE_CP_ACP } else { LOCALE_USE_CP_ACP | LOCALE_NOUSEROVERRIDE };
    match culture {
        None => Err(ERROR_INVALID_PARAMETER),
        Some(_) if flags & !known != 0 => Err(ERROR_INVALID_FLAGS),
        Some(c) => Ok(c),
    }
}

/// # Safety
/// `format` is null or a NUMBERFMT with NUL-terminated strings, as `value`.
unsafe fn number<T: Text>(culture: Option<Culture>, flags: u32, value: *const T, format: *const NumberFormat<T>) -> Result<Vec<u16>, u32> {
    check(culture, flags, !format.is_null())?;
    // SAFETY: the caller's contract.
    let (style, negative) = match unsafe { format.as_ref() } {
        None => (Some(Style::default()), 1),
        Some(f) => (Style::given(f.digits, f.leading_zero, f.grouping, f.decimal, f.thousand), f.negative),
    };
    let text = style.zip(NUMBER_NEGATIVE.get(negative as usize)).zip(T::wide(value)).and_then(|((style, order), value)| {
        let (below, digits) = style.write(&value)?;
        Some(if below { laid_out(order, &digits, &[]) } else { digits })
    });
    text.ok_or(ERROR_INVALID_PARAMETER)
}

/// # Safety
/// `format` is null or a CURRENCYFMT with NUL-terminated strings, as `value`.
unsafe fn currency<T: Text>(culture: Option<Culture>, flags: u32, value: *const T, format: *const CurrencyFormat<T>) -> Result<Vec<u16>, u32> {
    let culture = check(culture, flags, !format.is_null())?;
    // SAFETY: the caller's contract.
    let (style, negative, positive, symbol) = match unsafe { format.as_ref() } {
        None => (Some(Style::default()), 0, 0, Some(culture.currency().encode_utf16().collect())),
        Some(f) => (
            Style::given(f.digits, f.leading_zero, f.grouping, f.decimal, f.thousand),
            f.negative,
            f.positive,
            T::wide(f.symbol).filter(|s| s.len() <= MAX_SYMBOL && !has_digit(s)),
        ),
    };
    let orders = MONEY_NEGATIVE.get(negative as usize).zip(MONEY_POSITIVE.get(positive as usize));
    let text = style.zip(orders).zip(symbol.zip(T::wide(value))).and_then(|((style, (negative, positive)), (symbol, value))| {
        let (below, digits) = style.write(&value)?;
        Some(laid_out(if below { negative } else { positive }, &digits, &symbol))
    });
    text.ok_or(ERROR_INVALID_PARAMETER)
}

/// Gives the text, or sets the error.
///
/// # Safety
/// `buf` has `size` units.
unsafe fn give<T: Text>(text: Result<Vec<u16>, u32>, buf: *mut T, size: i32) -> i32 {
    match text {
        // SAFETY: the caller's contract.
        Ok(s) => unsafe { counted(&T::own(&s), buf, size) },
        Err(e) => {
            SetLastError(e);
            0
        }
    }
}

/// # Safety
/// The strings are NUL-terminated, `format` is null or a NUMBERFMTW, and
/// `buf` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumberFormatEx(name: *const u16, flags: u32, value: *const u16, format: *const NumberFormat<u16>, buf: *mut u16, size: i32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { give(number(Culture::by_name(name), flags, value, format), buf, size) }
}

/// # Safety
/// As [`GetNumberFormatEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumberFormatW(lcid: u32, flags: u32, value: *const u16, format: *const NumberFormat<u16>, buf: *mut u16, size: i32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { give(number(Culture::by_lcid(lcid), flags, value, format), buf, size) }
}

/// # Safety
/// As [`GetNumberFormatEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumberFormatA(lcid: u32, flags: u32, value: *const u8, format: *const NumberFormat<u8>, buf: *mut u8, size: i32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { give(number(Culture::by_lcid(lcid), flags, value, format), buf, size) }
}

/// # Safety
/// The strings are NUL-terminated, `format` is null or a CURRENCYFMTW, and
/// `buf` has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrencyFormatEx(name: *const u16, flags: u32, value: *const u16, format: *const CurrencyFormat<u16>, buf: *mut u16, size: i32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { give(currency(Culture::by_name(name), flags, value, format), buf, size) }
}

/// # Safety
/// As [`GetCurrencyFormatEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrencyFormatW(lcid: u32, flags: u32, value: *const u16, format: *const CurrencyFormat<u16>, buf: *mut u16, size: i32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { give(currency(Culture::by_lcid(lcid), flags, value, format), buf, size) }
}

/// # Safety
/// As [`GetCurrencyFormatEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrencyFormatA(lcid: u32, flags: u32, value: *const u8, format: *const CurrencyFormat<u8>, buf: *mut u8, size: i32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { give(currency(Culture::by_lcid(lcid), flags, value, format), buf, size) }
}
