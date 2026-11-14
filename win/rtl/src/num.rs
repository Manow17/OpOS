//! Numbers to and from decimal text.
//!
//! [`Decimal`] holds the exact decimal expansion of a double (every finite
//! double is a dyadic fraction, so its decimal expansion is finite: at most
//! 767 significant digits). The C runtimes' `printf` rounds this exact
//! value; `msvcrt.dll` first cuts it to 17 significant digits, which is why
//! its output past the 17th digit is zeros.
//!
//! No allocation: the expansion is computed in fixed buffers on the stack.

/// Most significant digits of a double's exact expansion (767), rounded up.
pub const MAX_DIGITS: usize = 800;

/// Base-10^9 limbs for the big integer used during conversion.
const LIMBS: usize = 96;
const LIMB: u64 = 1_000_000_000;

/// A non-negative decimal number `0.D × 10^exp`, where `D` is
/// `digits[..len]` (ASCII). After [`Decimal::from_f64`] the digits are
/// '0'..='9' with no leading or trailing zeros; `len == 0` means zero.
/// The digit string may also be one of msvcrt's special texts ("1#INF"...),
/// which rounds the same way, byte by byte.
#[derive(Clone)]
pub struct Decimal {
    pub digits: [u8; MAX_DIGITS],
    pub len: usize,
    pub exp: i32,
}

impl core::fmt::Debug for Decimal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let d = core::str::from_utf8(&self.digits[..self.len]).unwrap_or("?");
        write!(f, "0.{d}e{}", self.exp)
    }
}

/// A little-endian big integer in base 10^9.
struct Big {
    limb: [u32; LIMBS],
    n: usize,
}

impl Big {
    fn new(v: u64) -> Self {
        let mut b = Big { limb: [0; LIMBS], n: 0 };
        let mut v = v;
        while v != 0 {
            b.limb[b.n] = (v % LIMB) as u32;
            b.n += 1;
            v /= LIMB;
        }
        b
    }

    /// Multiplies by `m` (< 2^32 and small enough that limb × m fits u64).
    fn mul(&mut self, m: u64) {
        let mut carry = 0u64;
        for i in 0..self.n {
            let x = u64::from(self.limb[i]) * m + carry;
            self.limb[i] = (x % LIMB) as u32;
            carry = x / LIMB;
        }
        while carry != 0 {
            self.limb[self.n] = (carry % LIMB) as u32;
            self.n += 1;
            carry /= LIMB;
        }
    }

    /// Writes the decimal digits into `out`; returns how many.
    fn write_digits(&self, out: &mut [u8]) -> usize {
        if self.n == 0 {
            return 0;
        }
        let mut len = 0;
        let top = self.limb[self.n - 1];
        let mut tmp = [0u8; 10];
        let mut t = 0;
        let mut v = top;
        while v != 0 {
            tmp[t] = b'0' + (v % 10) as u8;
            t += 1;
            v /= 10;
        }
        while t > 0 {
            t -= 1;
            out[len] = tmp[t];
            len += 1;
        }
        for i in (0..self.n - 1).rev() {
            let mut v = self.limb[i];
            for k in (0..9).rev() {
                out[len + k] = b'0' + (v % 10) as u8;
                v /= 10;
            }
            len += 9;
        }
        len
    }
}

/// Splits a finite double into (mantissa, binary exponent) with
/// `|v| = m × 2^e`.
pub fn decompose(v: f64) -> (u64, i32) {
    let bits = v.to_bits();
    let e = ((bits >> 52) & 0x7FF) as i32;
    let f = bits & ((1 << 52) - 1);
    if e == 0 { (f, -1074) } else { (f | (1 << 52), e - 1075) }
}

impl Decimal {
    pub const fn zero() -> Self {
        Decimal { digits: [0; MAX_DIGITS], len: 0, exp: 0 }
    }

    /// The exact decimal expansion of `|v|` (`v` must be finite).
    pub fn from_f64(v: f64) -> Self {
        let mut d = Decimal::zero();
        let (m, e) = decompose(v);
        if m == 0 {
            return d;
        }
        let mut big = Big::new(m);
        let shift;
        if e >= 0 {
            let mut k = e;
            while k > 0 {
                let s = k.min(28);
                big.mul(1 << s);
                k -= s;
            }
            shift = 0;
        } else {
            // m × 2^e = m × 5^-e / 10^-e.
            let mut k = -e;
            while k > 0 {
                let s = k.min(12);
                big.mul(5u64.pow(s as u32));
                k -= s;
            }
            shift = -e;
        }
        let n = big.write_digits(&mut d.digits);
        d.len = n;
        d.exp = n as i32 - shift;
        d.trim();
        d
    }

    /// A special text (msvcrt's "1#INF", "1#QNAN"...) as a digit string
    /// with the decimal point after the first character.
    pub fn special(text: &[u8]) -> Self {
        let mut d = Decimal::zero();
        d.digits[..text.len()].copy_from_slice(text);
        d.len = text.len();
        d.exp = 1;
        d
    }

    /// Digit `i` (0-based), '0' past the end.
    pub fn digit(&self, i: usize) -> u8 {
        if i < self.len { self.digits[i] } else { b'0' }
    }

    pub fn is_zero(&self) -> bool {
        self.len == 0
    }

    fn trim(&mut self) {
        while self.len > 0 && self.digits[self.len - 1] == b'0' {
            self.len -= 1;
        }
    }

    /// Keeps `n` significant digits, rounding half away from zero (the
    /// rule of both Microsoft C runtimes). `n` may be zero or negative: the
    /// value then rounds to zero or to one unit at that position.
    pub fn round_to(&mut self, n: isize) {
        if n >= self.len as isize {
            return;
        }
        if n < 0 {
            self.len = 0;
            return;
        }
        let n = n as usize;
        let up = self.digits[n] >= b'5';
        self.len = n;
        if up {
            let mut i = n;
            loop {
                if i == 0 {
                    // All nines (or nothing kept): becomes 1 × 10^(exp+1).
                    self.digits[0] = b'1';
                    self.len = 1;
                    self.exp += 1;
                    break;
                }
                i -= 1;
                if self.digits[i] == b'9' {
                    self.digits[i] = b'0';
                } else {
                    self.digits[i] += 1;
                    break;
                }
            }
        }
        if self.digits[..self.len].iter().all(u8::is_ascii_digit) {
            self.trim();
        }
    }

    /// Keeps `n` significant digits, rounding exact halves down (msvcrt
    /// cuts doubles to 17 digits this way). `n` must be at least 1.
    pub fn round_half_down(&mut self, n: usize) {
        if n >= self.len {
            return;
        }
        let tie = self.digits[n] == b'5' && self.len == n + 1;
        if tie {
            self.len = n;
            self.trim();
        } else {
            self.round_to(n as isize);
        }
    }

    /// Like [`round_to`](Self::round_to), but an exact half rounds to the
    /// even digit (IEEE rounding; UCRT's standard-rounding option). The
    /// digits are the value's exact expansion, so a half is a final 5.
    pub fn round_to_even(&mut self, n: isize) {
        if let Ok(k) = usize::try_from(n) {
            if k + 1 == self.len && self.digits[k] == b'5' && (k == 0 || (self.digits[k - 1] - b'0') % 2 == 0) {
                self.len = k;
                self.trim();
                return;
            }
        }
        self.round_to(n);
    }

    /// Keeps `n` significant digits, dropping the rest.
    pub fn truncate_to(&mut self, n: usize) {
        if n < self.len {
            self.len = n;
            self.trim();
        }
    }
}

mod parse;
pub use parse::*;

#[cfg(test)]
mod parse_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn text(d: &Decimal) -> String {
        format!("{d:?}")
    }

    /// The exact expansion from Rust's formatter (exact when asked for
    /// more digits than the value has).
    fn reference(v: f64) -> String {
        let s = format!("{:.799e}", v.abs());
        let (mant, exp) = s.split_once('e').unwrap();
        let digits: String = mant.chars().filter(char::is_ascii_digit).collect();
        let digits = digits.trim_end_matches('0');
        if digits.is_empty() {
            return "0.e0".into();
        }
        format!("0.{digits}e{}", exp.parse::<i32>().unwrap() + 1)
    }

    #[test]
    fn exact_expansions_match_rust() {
        let mut values = vec![0.1, 1.0 / 3.0, 5e-324, f64::MAX, f64::MIN_POSITIVE, 1.0, 123456.789, 2.5, 1e22, 1e23, 9007199254740993.0];
        let mut x = 0x1234_5678_9ABC_DEF0u64;
        for _ in 0..5000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let v = f64::from_bits(x & 0x7FFF_FFFF_FFFF_FFFF);
            if v.is_finite() {
                values.push(v);
            }
        }
        for v in values {
            let d = Decimal::from_f64(v);
            let t = if d.is_zero() { "0.e0".to_string() } else { text(&d) };
            assert_eq!(t, reference(v), "{v:e}");
        }
    }

    #[test]
    fn rounding_is_half_away_from_zero() {
        let mut d = Decimal::from_f64(2.5);
        d.round_to(1);
        assert_eq!(text(&d), "0.3e1");
        let mut d = Decimal::from_f64(0.999);
        d.round_to(2);
        assert_eq!(text(&d), "0.1e1");
        let mut d = Decimal::from_f64(0.0005);
        d.round_to(0);
        assert_eq!(text(&d), "0.1e-2");
        let mut d = Decimal::from_f64(0.0004);
        d.round_to(0);
        assert!(d.is_zero());
        let mut d = Decimal::special(b"1#INF");
        d.round_to(3);
        assert_eq!(text(&d), "0.1#Je1");
    }
}
