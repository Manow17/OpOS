//! Decimal numbers for the Calculator.
//!
//! A number is `(-1)^neg × coef × 10^exp`: an integer coefficient of at
//! most [`PRECISION`] (32) decimal digits and a power of ten. Numbers are
//! decimals all the way through, so 0.1 + 0.2 is 0.3 exactly; there is no
//! binary fraction anywhere.
//!
//! The rules:
//!
//! * **Exact when it fits.** A sum, difference or product is the exact
//!   result whenever that has at most 32 significant digits (every sum and
//!   product of numbers typed into the Calculator, which takes 16 digits,
//!   does).
//! * **Otherwise rounded to 32 significant digits**, halves away from
//!   zero: quotients (1 ÷ 3), square roots and long products. The digits
//!   past the 32nd are computed exactly first (a quotient's and a root's
//!   remainder decide the last digit), so every result is the exact one
//!   rounded once.
//! * **Range.** A number's first digit is at most 10^9999: anything larger
//!   is [`Error::Overflow`]; anything below 10^-9999 becomes 0.
//! * **Errors.** Dividing by zero is [`Error::DivideByZero`], 0 ÷ 0
//!   [`Error::Undefined`], the root of a negative number
//!   [`Error::Invalid`].
//! * **Shown** with 16 significant digits (rounded the same way), without
//!   trailing zeros; see [`Dec::text`] for when it is written with an
//!   exponent. So 1 ÷ 3 × 3 shows 1, although it is
//!   0.99999999999999999999999999999999 inside.
//! * Zero has no sign.
//!
//! The arithmetic is done on integers of 256 bits ([`U256`]), which hold
//! the 77 digits the widest intermediate result needs (a 66-digit
//! dividend, a 69-digit radicand).

use alloc::string::String;
use alloc::vec::Vec;
use core::cmp::Ordering;

/// The significant digits a number keeps.
pub const PRECISION: u32 = 32;
/// The significant digits the display shows.
pub const DISPLAY_DIGITS: u32 = 16;
/// The largest power of ten a number's first digit can stand for.
pub const MAX_EXP: i32 = 9999;
/// The smallest; below it a result is 0.
pub const MIN_EXP: i32 = -9999;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    DivideByZero,
    /// 0 ÷ 0.
    Undefined,
    /// The square root of a negative number.
    Invalid,
    /// Beyond 10^10000.
    Overflow,
}

/// An unsigned integer of 256 bits, four 64-bit limbs, least significant
/// first. Only what the decimals need: nothing here overflows for their
/// sizes (checked in debug builds).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct U256([u64; 4]);

impl U256 {
    const ZERO: U256 = U256([0; 4]);

    fn from(v: u128) -> U256 {
        U256([v as u64, (v >> 64) as u64, 0, 0])
    }

    fn is_zero(self) -> bool {
        self.0 == [0; 4]
    }

    fn to_u128(self) -> Option<u128> {
        (self.0[2] == 0 && self.0[3] == 0).then(|| u128::from(self.0[0]) | u128::from(self.0[1]) << 64)
    }

    /// The number of bits up to the highest one (0 for zero).
    fn bits(self) -> u32 {
        for i in (0..4).rev() {
            if self.0[i] != 0 {
                return 64 * i as u32 + 64 - self.0[i].leading_zeros();
            }
        }
        0
    }

    fn bit(self, i: u32) -> bool {
        (self.0[(i / 64) as usize] >> (i % 64)) & 1 == 1
    }

    fn set_bit(&mut self, i: u32) {
        self.0[(i / 64) as usize] |= 1 << (i % 64);
    }

    fn shl(self, n: u32) -> U256 {
        let (limbs, bits) = ((n / 64) as usize, n % 64);
        let mut out = [0u64; 4];
        for i in (limbs..4).rev() {
            let lo = self.0[i - limbs];
            out[i] = lo << bits;
            if bits > 0 && i > limbs {
                out[i] |= self.0[i - limbs - 1] >> (64 - bits);
            }
        }
        U256(out)
    }

    fn shr(self, n: u32) -> U256 {
        let (limbs, bits) = ((n / 64) as usize, n % 64);
        let mut out = [0u64; 4];
        for i in 0..4 - limbs {
            out[i] = self.0[i + limbs] >> bits;
            if bits > 0 && i + limbs + 1 < 4 {
                out[i] |= self.0[i + limbs + 1] << (64 - bits);
            }
        }
        U256(out)
    }

    fn add(self, o: U256) -> U256 {
        let mut out = [0u64; 4];
        let mut carry = 0u64;
        for (i, limb) in out.iter_mut().enumerate() {
            let (s, c1) = self.0[i].overflowing_add(o.0[i]);
            let (s, c2) = s.overflowing_add(carry);
            *limb = s;
            carry = u64::from(c1 || c2);
        }
        debug_assert_eq!(carry, 0);
        U256(out)
    }

    /// `self - o`, `o` not larger.
    fn sub(self, o: U256) -> U256 {
        let mut out = [0u64; 4];
        let mut borrow = 0u64;
        for (i, limb) in out.iter_mut().enumerate() {
            let (d, b1) = self.0[i].overflowing_sub(o.0[i]);
            let (d, b2) = d.overflowing_sub(borrow);
            *limb = d;
            borrow = u64::from(b1 || b2);
        }
        debug_assert_eq!(borrow, 0);
        U256(out)
    }

    fn mul_small(self, m: u64) -> U256 {
        let mut out = [0u64; 4];
        let mut carry = 0u128;
        for (i, limb) in out.iter_mut().enumerate() {
            let p = u128::from(self.0[i]) * u128::from(m) + carry;
            *limb = p as u64;
            carry = p >> 64;
        }
        debug_assert_eq!(carry, 0);
        U256(out)
    }

    /// `a × b`, exactly.
    fn mul(a: u128, b: u128) -> U256 {
        let (a0, a1) = (a as u64, (a >> 64) as u64);
        let (b0, b1) = (b as u64, (b >> 64) as u64);
        let p = |x: u64, y: u64| U256::from(u128::from(x) * u128::from(y));
        p(a0, b0).add(p(a0, b1).shl(64)).add(p(a1, b0).shl(64)).add(p(a1, b1).shl(128))
    }

    /// `self × 10^n`.
    fn mul_pow10(self, n: u32) -> U256 {
        let mut r = self;
        let mut n = n;
        while n >= 19 {
            r = r.mul_small(10_000_000_000_000_000_000);
            n -= 19;
        }
        r.mul_small(10u64.pow(n))
    }

    fn pow10(n: u32) -> U256 {
        U256::from(1).mul_pow10(n)
    }

    /// Quotient and remainder (shift and subtract, a bit at a time).
    fn divrem(self, d: U256) -> (U256, U256) {
        debug_assert!(!d.is_zero());
        let (mut q, mut r) = (U256::ZERO, U256::ZERO);
        for i in (0..self.bits()).rev() {
            r = r.shl(1);
            if self.bit(i) {
                r.0[0] |= 1;
            }
            if r >= d {
                r = r.sub(d);
                q.set_bit(i);
            }
        }
        (q, r)
    }

    /// The integer square root (the largest `r` with `r × r <= self`),
    /// two bits at a time.
    fn isqrt(self) -> U256 {
        let mut x = self;
        let mut r = U256::ZERO;
        let mut bit = U256::from(1).shl(self.bits().saturating_sub(1) & !1);
        while !bit.is_zero() {
            let t = r.add(bit);
            if x >= t {
                x = x.sub(t);
                r = r.shr(1).add(bit);
            } else {
                r = r.shr(1);
            }
            bit = bit.shr(2);
        }
        r
    }

    /// The number of decimal digits (0 for zero).
    fn digits(self) -> u32 {
        if self.is_zero() {
            return 0;
        }
        let mut n = 1;
        let mut p = U256::from(10);
        while n < 77 && p <= self {
            n += 1;
            p = p.mul_small(10);
        }
        n
    }
}

impl Ord for U256 {
    fn cmp(&self, o: &Self) -> Ordering {
        for i in (0..4).rev() {
            match self.0[i].cmp(&o.0[i]) {
                Ordering::Equal => {}
                x => return x,
            }
        }
        Ordering::Equal
    }
}

impl PartialOrd for U256 {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// The number of decimal digits of `v` (0 for zero).
fn digits128(v: u128) -> u32 {
    if v == 0 { 0 } else { v.ilog10() + 1 }
}

/// A decimal number (see the module's rules). Always kept in one form:
/// no trailing zeros in the coefficient, zero as `0 × 10^0` and not
/// negative; so two equal numbers are equal values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dec {
    neg: bool,
    coef: u128,
    exp: i32,
}

impl Dec {
    pub const ZERO: Dec = Dec { neg: false, coef: 0, exp: 0 };
    pub const ONE: Dec = Dec { neg: false, coef: 1, exp: 0 };
    pub const HUNDRED: Dec = Dec { neg: false, coef: 1, exp: 2 };

    /// `coef × 10^exp` (negative if `neg`), rounded to the precision and
    /// checked against the range.
    fn make(neg: bool, coef: U256, exp: i64) -> Result<Dec, Error> {
        if coef.is_zero() {
            return Ok(Dec::ZERO);
        }
        let n = coef.digits();
        let (mut c, mut e) = (coef, exp);
        if n > PRECISION {
            let drop = n - PRECISION;
            let (q, r) = c.divrem(U256::pow10(drop));
            // Halves away from zero: the dropped digits decide, whatever
            // was below them (they are at least one digit).
            let half = U256::pow10(drop - 1).mul_small(5);
            c = if r >= half { q.add(U256::from(1)) } else { q };
            e += i64::from(drop);
        }
        let Some(mut c) = c.to_u128() else { unreachable!("at most 33 digits") };
        while c % 10 == 0 {
            c /= 10;
            e += 1;
        }
        let lead = e + i64::from(digits128(c)) - 1;
        if lead > i64::from(MAX_EXP) {
            return Err(Error::Overflow);
        }
        if lead < i64::from(MIN_EXP) {
            return Ok(Dec::ZERO);
        }
        Ok(Dec { neg, coef: c, exp: e as i32 })
    }

    /// The integer `v`.
    pub fn from_int(v: i64) -> Dec {
        match Dec::make(v < 0, U256::from(u128::from(v.unsigned_abs())), 0) {
            Ok(d) => d,
            Err(_) => unreachable!("19 digits"),
        }
    }

    pub fn is_zero(&self) -> bool {
        self.coef == 0
    }

    pub fn is_negative(&self) -> bool {
        self.neg
    }

    /// The power of ten the first digit stands for.
    fn lead(&self) -> i32 {
        self.exp + digits128(self.coef) as i32 - 1
    }

    pub fn neg(self) -> Dec {
        if self.is_zero() { self } else { Dec { neg: !self.neg, ..self } }
    }

    pub fn add(self, o: Dec) -> Result<Dec, Error> {
        if self.is_zero() {
            return Ok(o);
        }
        if o.is_zero() {
            return Ok(self);
        }
        let (big, small) = if self.lead() >= o.lead() { (self, o) } else { (o, self) };
        // Less than 10^-35 of the larger cannot move its 32 digits.
        if small.lead() < big.lead() - (PRECISION as i32 + 3) {
            return Ok(big);
        }
        let e = self.exp.min(o.exp);
        let a = U256::from(self.coef).mul_pow10((self.exp - e) as u32);
        let b = U256::from(o.coef).mul_pow10((o.exp - e) as u32);
        let e = i64::from(e);
        if self.neg == o.neg {
            Dec::make(self.neg, a.add(b), e)
        } else if a >= b {
            Dec::make(self.neg, a.sub(b), e)
        } else {
            Dec::make(o.neg, b.sub(a), e)
        }
    }

    pub fn sub(self, o: Dec) -> Result<Dec, Error> {
        self.add(o.neg())
    }

    pub fn mul(self, o: Dec) -> Result<Dec, Error> {
        if self.is_zero() || o.is_zero() {
            return Ok(Dec::ZERO);
        }
        Dec::make(self.neg != o.neg, U256::mul(self.coef, o.coef), i64::from(self.exp) + i64::from(o.exp))
    }

    pub fn div(self, o: Dec) -> Result<Dec, Error> {
        if o.is_zero() {
            return Err(if self.is_zero() { Error::Undefined } else { Error::DivideByZero });
        }
        if self.is_zero() {
            return Ok(Dec::ZERO);
        }
        // A dividend of at least PRECISION + 2 digits more than the
        // divisor: the quotient has two digits past the precision.
        let k = (PRECISION + 2 + digits128(o.coef)).saturating_sub(digits128(self.coef));
        let (q, _) = U256::from(self.coef).mul_pow10(k).divrem(U256::from(o.coef));
        Dec::make(self.neg != o.neg, q, i64::from(self.exp) - i64::from(k) - i64::from(o.exp))
    }

    pub fn sqrt(self) -> Result<Dec, Error> {
        if self.is_zero() {
            return Ok(self);
        }
        if self.neg {
            return Err(Error::Invalid);
        }
        // A radicand of at least 2 × (PRECISION + 2) digits and an even
        // power of ten: the root has two digits past the precision.
        let mut k = (2 * (PRECISION + 2)).saturating_sub(digits128(self.coef));
        if (i64::from(self.exp) - i64::from(k)).rem_euclid(2) != 0 {
            k += 1;
        }
        let r = U256::from(self.coef).mul_pow10(k).isqrt();
        Dec::make(false, r, (i64::from(self.exp) - i64::from(k)) / 2)
    }

    /// Reads a number: an optional sign, digits with at most one point,
    /// an optional exponent (`e` or `E`, a sign, at most six digits).
    /// Commas and spaces between the digits are dropped (thousands
    /// separators). More than 32 significant digits are rounded. None if
    /// it is not a number or is out of range.
    pub fn parse(text: &str) -> Option<Dec> {
        let s: String = text.chars().filter(|&c| c != ',' && c != ' ' && c != '\u{a0}').collect();
        let (neg, rest) = match s.as_bytes().first() {
            Some(b'-') => (true, &s[1..]),
            Some(b'+') => (false, &s[1..]),
            _ => (false, s.as_str()),
        };
        let (mantissa, exponent) = match rest.find(['e', 'E']) {
            Some(i) => (&rest[..i], Some(&rest[i + 1..])),
            None => (rest, None),
        };
        let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        if int.is_empty() && frac.is_empty() {
            return None;
        }
        if !int.bytes().all(|b| b.is_ascii_digit()) || !frac.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mut e: i64 = -(frac.len() as i64);
        if let Some(x) = exponent {
            let (eneg, digits) = match x.as_bytes().first() {
                Some(b'-') => (true, &x[1..]),
                Some(b'+') => (false, &x[1..]),
                _ => (false, x),
            };
            if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let v: i64 = digits.bytes().fold(0, |a, b| a * 10 + i64::from(b - b'0'));
            e += if eneg { -v } else { v };
        }
        // The significant digits: up to 70 of them are kept (the rest
        // cannot change how the first 32 round); the dropped ones move
        // the exponent.
        let mut coef = U256::ZERO;
        let mut kept = 0;
        for b in int.bytes().chain(frac.bytes()).skip_while(|&b| b == b'0') {
            if kept < 70 {
                coef = coef.mul_small(10).add(U256::from(u128::from(b - b'0')));
                kept += 1;
            } else {
                e += 1;
            }
        }
        Dec::make(neg, coef, e).ok()
    }

    /// The number rounded to `digits` significant digits (halves away
    /// from zero): whether negative, its digits (no trailing zeros; "0"
    /// for zero) and the power of ten of the first.
    pub fn rounded(&self, digits: u32) -> (bool, Vec<u8>, i32) {
        if self.is_zero() {
            return (false, alloc::vec![b'0'], 0);
        }
        let mut c = self.coef;
        let mut lead = self.lead();
        let n = digits128(c);
        if n > digits {
            let p = 10u128.pow(n - digits);
            let (q, r) = (c / p, c % p);
            c = if r >= p / 2 { q + 1 } else { q };
            if digits128(c) > digits {
                c /= 10;
                lead += 1;
            }
        }
        while c % 10 == 0 {
            c /= 10;
        }
        let mut ds = Vec::new();
        let mut x = c;
        while x > 0 {
            ds.push(b'0' + (x % 10) as u8);
            x /= 10;
        }
        ds.reverse();
        (self.neg, ds, lead)
    }

    /// The number as the display writes it, with `digits` (16)
    /// significant digits at most: plainly ("1234.5", "0.000012") when
    /// that needs fewer than `digits` + 1 digits before the point and at
    /// most `digits` after it, else with an exponent ("1.5e+20",
    /// "3.333333333333333e-7"). No thousands separators.
    pub fn text(&self, digits: u32) -> String {
        let (neg, ds, lead) = self.rounded(digits);
        let n = ds.len() as i32;
        let after = n - 1 - lead;
        let mut s = String::new();
        if neg {
            s.push('-');
        }
        let digit = |i: i32| ds.get(i as usize).map_or('0', |&b| b as char);
        if lead < digits as i32 && after <= digits as i32 {
            if lead >= 0 {
                for i in 0..=lead {
                    s.push(digit(i));
                }
                if after > 0 {
                    s.push('.');
                    for i in lead + 1..n {
                        s.push(digit(i));
                    }
                }
            } else {
                s.push_str("0.");
                for _ in 0..-lead - 1 {
                    s.push('0');
                }
                for i in 0..n {
                    s.push(digit(i));
                }
            }
        } else {
            s.push(digit(0));
            if n > 1 {
                s.push('.');
                for i in 1..n {
                    s.push(digit(i));
                }
            }
            s.push('e');
            s.push(if lead < 0 { '-' } else { '+' });
            s.push_str(&alloc::format!("{}", lead.unsigned_abs()));
        }
        s
    }

    /// Every digit, plainly ("0.99999999999999999999999999999999"), for
    /// tests and logs (no exponent unless the number is very large or
    /// small).
    pub fn full(&self) -> String {
        self.text(PRECISION)
    }
}
