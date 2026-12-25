//! Decimal numbers: read from text, rounded, written as text.
//!
//! What reads a text was fitted to VarR8FromStr on Windows until 400,000
//! random texts gave no difference, and what writes one to VarBstrFromR8 and
//! VarBstrFromR4 the same way. Numbers are rounded from their exact decimal
//! digits, never by way of a product: halves go to the even neighbour, but
//! away from zero in texts.

use crate::kind::{DISP_E_OVERFLOW, DISP_E_TYPEMISMATCH};
use crate::sys;
use alloc::vec::Vec;
use opos_rtl::num::{Decimal, decimal_to_f32, decimal_to_f64};

/// The significant digits of a double and a float in texts.
pub const DOUBLE_DIGITS: usize = 15;
pub const FLOAT_DIGITS: usize = 7;
/// Powers of ten past this are too large, even of zero.
const LARGEST_POWER: i64 = 308;
/// Past this an exponent changes nothing any more.
const POWER_LIMIT: i64 = 1_000_000;
/// More digits than this only tell whether something follows them.
const DOUBLE_LIMIT: usize = 800;
/// The digits an i128 holds for certain.
const WHOLE_DIGITS: i64 = 38;

/// What a locale writes in numbers.
pub struct Marks {
    decimal: u16,
    thousand: u16,
    currency: Vec<u16>,
}

const LOCALE_SDECIMAL: u32 = 0xE;
const LOCALE_STHOUSAND: u32 = 0xF;
const LOCALE_SCURRENCY: u32 = 0x14;

fn locale_text(lcid: u32, what: u32) -> Vec<u16> {
    let mut text = [0_u16; 16];
    // SAFETY: the buffer with its size.
    let n = unsafe { sys::GetLocaleInfoW(lcid, what, text.as_mut_ptr(), text.len() as i32) };
    // The count includes the NUL.
    text[..(n.max(1) - 1) as usize].to_vec()
}

/// The mark between a number's whole and its fraction.
pub fn decimal_mark(lcid: u32) -> u16 {
    locale_text(lcid, LOCALE_SDECIMAL).first().copied().unwrap_or(u16::from(b'.'))
}

pub fn marks(lcid: u32) -> Marks {
    Marks {
        decimal: decimal_mark(lcid),
        thousand: locale_text(lcid, LOCALE_STHOUSAND).first().copied().unwrap_or(u16::from(b',')),
        currency: locale_text(lcid, LOCALE_SCURRENCY),
    }
}

/// `± D × 10^exp`, where D is the number with these digits (0 to 9).
pub struct Digits {
    negative: bool,
    digits: Vec<u8>,
    exp: i64,
}

/// What a text held.
pub enum Number {
    Plain(Digits),
    /// Written with &H or &O: a pattern of bits.
    Bits(u64),
}

impl Digits {
    /// The exact value; none of infinities and what is no number.
    pub fn of(v: f64) -> Option<Self> {
        if !v.is_finite() {
            return None;
        }
        let d = Decimal::from_f64(v);
        let digits = d.digits[..d.len].iter().map(|c| c - b'0').collect();
        Some(Self { negative: v.is_sign_negative(), digits, exp: i64::from(d.exp) - d.len as i64 })
    }

    /// The nearest whole number of units of `10^-places`, halves to the even
    /// one; none if it is far beyond every type.
    pub fn whole(&self, places: i64) -> Option<i128> {
        let digits = self.significant();
        let (power, len) = (self.exp + places, digits.len() as i64);
        if len == 0 || len + power < 0 {
            return Some(0);
        }
        if len + power > WHOLE_DIGITS {
            return None;
        }
        let (kept, rest) = digits.split_at((len + power.min(0)) as usize);
        let mut n = kept.iter().fold(0_i128, |n, &d| n * 10 + i128::from(d));
        n *= 10_i128.pow(power.max(0) as u32);
        let half = rest.first().is_some_and(|&d| d >= 5);
        let exact = rest.first() == Some(&5) && rest[1..].iter().all(|&d| d == 0);
        if half && (!exact || n % 2 == 1) {
            n += 1;
        }
        Some(if self.negative { -n } else { n })
    }

    /// The digits without zeros in front.
    fn significant(&self) -> &[u8] {
        let first = self.digits.iter().position(|&d| d != 0).unwrap_or(self.digits.len());
        &self.digits[first..]
    }

    /// The digits that decide the nearest double, their power of ten, and
    /// whether more follow.
    fn leading(&self) -> (&[u8], i64, bool) {
        let digits = self.significant();
        let (kept, rest) = digits.split_at(digits.len().min(DOUBLE_LIMIT));
        (kept, self.exp + rest.len() as i64, rest.iter().any(|&d| d != 0))
    }

    /// The nearest double, or an overflow.
    pub fn double(&self) -> Result<f64, i32> {
        let (digits, exp, more) = self.leading();
        self.signed(decimal_to_f64(digits, exp, more).0)
    }

    /// The nearest float, or an overflow.
    pub fn float(&self) -> Result<f64, i32> {
        let (digits, exp, more) = self.leading();
        self.signed(f64::from(decimal_to_f32(digits, exp, more).0))
    }

    fn signed(&self, v: f64) -> Result<f64, i32> {
        if v.is_infinite() {
            return Err(DISP_E_OVERFLOW);
        }
        Ok(if self.negative { -v } else { v })
    }
}

/// Reads a text piece by piece.
struct Reader<'a> {
    rest: &'a [u16],
    marks: &'a Marks,
}

/// What may stand once in front of a number or behind it.
#[derive(Default)]
struct Around {
    signed: bool,
    negative: bool,
    open: bool,
    closed: bool,
    currency: bool,
}

impl Reader<'_> {
    fn peek(&self) -> u8 {
        self.rest.first().and_then(|&c| u8::try_from(c).ok()).unwrap_or(0)
    }

    /// Takes the next character if it is one of these.
    fn take(&mut self, any: &[u8]) -> Option<u8> {
        let c = self.peek();
        any.contains(&c).then(|| {
            self.rest = &self.rest[1..];
            c
        })
    }

    fn take_currency(&mut self) -> bool {
        let currency = &self.marks.currency;
        let there = !currency.is_empty() && self.rest.starts_with(currency);
        if there {
            self.rest = &self.rest[currency.len()..];
        }
        there
    }

    /// One digit below `base`.
    fn digit(&mut self, base: u32) -> Option<u8> {
        let d = char::from(self.peek()).to_digit(base)?;
        self.rest = &self.rest[1..];
        Some(d as u8)
    }

    /// Blanks, a sign or a bracket, the currency: whatever comes first.
    fn around(&mut self, seen: &mut Around, behind: bool) {
        loop {
            if self.take(b" \t\n\r\x0B\x0C\xA0").is_some() {
                continue;
            }
            // Behind the number the currency may stand as often as it likes.
            if (behind || !seen.currency) && self.take_currency() {
                seen.currency = true;
                continue;
            }
            let bracket: &[u8] = match (behind, seen.open, seen.closed) {
                (false, false, _) if !seen.signed => b"(",
                (true, true, false) => b")",
                _ => b"",
            };
            if self.take(bracket).is_some() {
                *(if behind { &mut seen.closed } else { &mut seen.open }) = true;
                continue;
            }
            if !seen.signed && !seen.open {
                if let Some(sign) = self.take(b"+-") {
                    (seen.signed, seen.negative) = (true, sign == b'-');
                    continue;
                }
            }
            return;
        }
    }

    /// The bits behind an ampersand.
    fn bits(&mut self) -> Result<u64, i32> {
        let base = match self.take(b"HhOo") {
            Some(b'H' | b'h') => 16,
            _ => 8,
        };
        let mut bits = u64::from(self.digit(base).ok_or(DISP_E_TYPEMISMATCH)?);
        let mut fits = true;
        while let Some(d) = self.digit(base) {
            fits &= bits.leading_zeros() >= base.trailing_zeros();
            bits = bits << base.trailing_zeros() | u64::from(d);
        }
        if fits { Ok(bits) } else { Err(DISP_E_OVERFLOW) }
    }

    /// The digits of a number and its power of ten. Marks between thousands
    /// may stand anywhere behind the first digit.
    fn digits(&mut self) -> Result<(Vec<u8>, i64), i32> {
        let (mut digits, mut fraction) = (Vec::new(), None);
        loop {
            if let Some(d) = self.digit(10) {
                digits.push(d);
                fraction = fraction.map(|n: i64| n + 1);
            } else if fraction.is_none() && self.rest.first() == Some(&self.marks.decimal) {
                fraction = Some(0);
                self.rest = &self.rest[1..];
            } else if !digits.is_empty() && self.rest.first() == Some(&self.marks.thousand) {
                self.rest = &self.rest[1..];
            } else {
                break;
            }
        }
        if digits.is_empty() {
            return Err(DISP_E_TYPEMISMATCH);
        }
        let mut power = 0_i64;
        if self.take(b"EeDd").is_some() {
            let down = self.take(b"+-") == Some(b'-');
            power = i64::from(self.digit(10).ok_or(DISP_E_TYPEMISMATCH)?);
            while let Some(d) = self.digit(10) {
                power = (power * 10 + i64::from(d)).min(POWER_LIMIT);
            }
            if down {
                power = -power;
            }
        }
        Ok((digits, power - fraction.unwrap_or(0)))
    }
}

/// The number a text holds, with nothing else in it.
pub fn parse(text: &[u16], marks: &Marks) -> Result<Number, i32> {
    let mut reader = Reader { rest: text, marks };
    let mut seen = Around::default();
    reader.around(&mut seen, false);
    if reader.take(b"&").is_some() {
        let bits = reader.bits();
        let plain = !(seen.signed || seen.open || seen.currency);
        reader.around(&mut Around { signed: true, currency: true, ..Around::default() }, false);
        return if plain && reader.rest.is_empty() { bits.map(Number::Bits) } else { Err(DISP_E_TYPEMISMATCH) };
    }
    let (digits, exp) = reader.digits()?;
    reader.around(&mut seen, true);
    if !reader.rest.is_empty() || seen.open != seen.closed {
        return Err(DISP_E_TYPEMISMATCH);
    }
    if exp > LARGEST_POWER && digits.iter().all(|&d| d == 0) {
        return Err(DISP_E_OVERFLOW);
    }
    Ok(Number::Plain(Digits { negative: seen.negative || seen.open, digits, exp }))
}

/// A double with this many significant digits: written out if that shows
/// all of them, else with an exponent.
pub fn write(v: f64, places: usize, decimal: u16) -> Vec<u16> {
    let mut out = Vec::new();
    if v.is_sign_negative() {
        out.push(u16::from(b'-'));
    }
    if !v.is_finite() {
        // The way the C library names them.
        const MADE_BY_THE_PROCESSOR: u64 = 0xFFF8_0000_0000_0000;
        let name = match v.to_bits() {
            MADE_BY_THE_PROCESSOR => "nan(ind)",
            _ if v.is_nan() => "nan",
            _ => "inf",
        };
        out.extend(name.encode_utf16());
        return out;
    }
    let mut d = Decimal::from_f64(v);
    // Judged before rounding: 999999999999999.5 is still written out.
    let small = d.exp <= places as i32;
    d.round_to(places as isize);
    if d.is_zero() {
        out.push(u16::from(b'0'));
        return out;
    }
    let digits = d.digits[..d.len].iter().map(|&c| u16::from(c));
    let zero = u16::from(b'0');
    if small && d.exp > 0 {
        let whole = d.exp as usize;
        out.extend((0..whole).map(|i| u16::from(d.digit(i))));
        if d.len > whole {
            out.push(decimal);
            out.extend(digits.skip(whole));
        }
    } else if small && d.len + d.exp.unsigned_abs() as usize <= places {
        out.extend([zero, decimal]);
        out.extend((0..d.exp.unsigned_abs()).map(|_| zero));
        out.extend(digits);
    } else {
        out.push(u16::from(d.digits[0]));
        if d.len > 1 {
            out.push(decimal);
            out.extend(digits.skip(1));
        }
        let power = d.exp - 1;
        out.extend([u16::from(b'E'), u16::from(if power < 0 { b'-' } else { b'+' })]);
        if power.abs() < 10 {
            out.push(zero);
        }
        out.extend(whole(i128::from(power.unsigned_abs())));
    }
    out
}

/// A whole number.
pub fn whole(n: i128) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::new();
    let mut rest = n.unsigned_abs();
    while rest > 0 || out.is_empty() {
        out.push(u16::from(b'0') + (rest % 10) as u16);
        rest /= 10;
    }
    if n < 0 {
        out.push(u16::from(b'-'));
    }
    out.reverse();
    out
}

/// A CURRENCY: at most four places, no zeros at the end.
pub fn currency(units: i64, decimal: u16) -> Vec<u16> {
    let all = units.unsigned_abs();
    let mut out = if units < 0 { alloc::vec![u16::from(b'-')] } else { Vec::new() };
    out.extend(whole(i128::from(all / 10_000)));
    let mut fraction = whole(i128::from(10_000 + all % 10_000));
    while fraction.last() == Some(&u16::from(b'0')) {
        fraction.pop();
    }
    if fraction.len() > 1 {
        // In place of the 1 that kept the zeros in front.
        fraction[0] = decimal;
        out.extend(fraction);
    }
    out
}
