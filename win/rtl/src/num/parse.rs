//! Text to numbers: `strtod` and the `strtol` family.
//!
//! Decimal input is converted with correct rounding (round to nearest,
//! ties to even), as UCRT does: short inputs take the exact floating-point
//! fast path, the rest a big-integer division. Up to [`KEEP`] significant
//! digits are kept; any later non-zero digit only marks the value as
//! "slightly more", which is enough to round correctly.
//!
//! UCRT also reads hexadecimal floats (`0x1.8p3`), `inf`, `infinity`,
//! `nan` and `nan(...)`; msvcrt reads only decimal numbers.
//!
//! Strings are read through a closure `at(i)` that returns unit `i` (byte
//! or UTF-16 unit) and 0 at the end, so the same code serves narrow and wide
//! functions without copying.

/// Significant decimal digits kept from the input.
pub const KEEP: usize = 800;

/// The result of [`parse_float`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParsedFloat {
    pub value: f64,
    /// Units consumed (0 when no number was found).
    pub used: usize,
    /// The result overflowed to infinity or underflowed to zero (ERANGE).
    pub range: bool,
}

/// The C locale's `isspace`.
pub fn is_space(c: u32) -> bool {
    c == 0x20 || (0x09..=0x0D).contains(&c)
}

fn lower(c: u32) -> u32 {
    if (0x41..=0x5A).contains(&c) { c + 0x20 } else { c }
}

fn digit_value(c: u32) -> Option<u32> {
    match c {
        0x30..=0x39 => Some(c - 0x30),
        0x41..=0x5A => Some(c - 0x41 + 10),
        0x61..=0x7A => Some(c - 0x61 + 10),
        _ => None,
    }
}

/// Matches `word` (lower case ASCII) at `i`, ignoring case.
fn matches(at: &impl Fn(usize) -> u32, i: usize, word: &[u8]) -> bool {
    word.iter().enumerate().all(|(k, &b)| lower(at(i + k)) == u32::from(b))
}

/// Parses a floating-point number like `strtod` (`ucrt` selects UCRT's
/// extra syntax). `dp` is the locale's decimal point.
pub fn parse_float(at: impl Fn(usize) -> u32, ucrt: bool, dp: u8) -> ParsedFloat {
    parse(at, ucrt, dp, false)
}

/// Parses like [`parse_float`] for `strtof`: correctly rounded to a float
/// (one rounding, not decimal to double to float). Returns (value, units
/// consumed, ERANGE: overflow to infinity or a non-zero value that became
/// zero).
pub fn parse_float32(at: impl Fn(usize) -> u32, ucrt: bool, dp: u8) -> (f32, usize, bool) {
    // Rounded to odd at double precision, the value rounds correctly to
    // float in one more step (a double has more than two extra bits).
    let p = parse(at, ucrt, dp, true);
    let v = p.value as f32;
    let range = p.range || (v.is_infinite() && p.value.is_finite()) || (v == 0.0 && p.value != 0.0);
    (v, p.used, range)
}

fn parse(at: impl Fn(usize) -> u32, ucrt: bool, dp: u8, odd: bool) -> ParsedFloat {
    let none = ParsedFloat { value: 0.0, used: 0, range: false };
    let mut i = 0;
    while is_space(at(i)) {
        i += 1;
    }
    let neg = at(i) == 0x2D;
    if neg || at(i) == 0x2B {
        i += 1;
    }
    let sign = |v: f64| if neg { -v } else { v };
    if ucrt {
        if matches(&at, i, b"inf") {
            let n = if matches(&at, i, b"infinity") { 8 } else { 3 };
            return ParsedFloat { value: sign(f64::INFINITY), used: i + n, range: false };
        }
        if matches(&at, i, b"nan") {
            let mut used = i + 3;
            let mut bits = 0x7FFF_FFFF_FFFF_FFFFu64;
            if at(used) == 0x28 {
                let mut k = used + 1;
                while digit_value(at(k)).is_some() || at(k) == 0x5F {
                    k += 1;
                }
                if at(k) == 0x29 {
                    if matches(&at, used + 1, b"ind)") {
                        bits = 0x7FF8_0000_0000_0000;
                    } else if matches(&at, used + 1, b"snan)") {
                        bits = 0x7FF0_0000_0000_0001;
                    }
                    used = k + 1;
                }
            }
            let v = f64::from_bits(bits);
            return ParsedFloat { value: sign(v), used, range: false };
        }
        if at(i) == 0x30 && lower(at(i + 1)) == 0x78 {
            if let Some(p) = parse_hex(&at, i + 2, dp, odd) {
                return ParsedFloat { value: sign(p.value), used: p.used, range: p.range };
            }
        }
    }
    let mut digits = [0u8; KEEP];
    let mut n = 0usize;
    let mut sticky = false;
    // Decimal exponent adjustment: digits before the point beyond KEEP
    // raise it, zeros after the point before any significant digit lower it.
    let mut exp: i64 = 0;
    let mut seen = false;
    let mut point = false;
    loop {
        let c = at(i);
        if (0x30..=0x39).contains(&c) {
            seen = true;
            let d = (c - 0x30) as u8;
            if n == 0 && d == 0 {
                if point {
                    exp -= 1;
                }
            } else if n < KEEP {
                digits[n] = d;
                n += 1;
                if point {
                    exp -= 1;
                }
            } else {
                sticky |= d != 0;
                if !point {
                    exp += 1;
                }
            }
            i += 1;
        } else if c == u32::from(dp) && !point {
            point = true;
            i += 1;
        } else {
            break;
        }
    }
    if !seen {
        return none;
    }
    if lower(at(i)) == 0x65 {
        let mut k = i + 1;
        let eneg = at(k) == 0x2D;
        if eneg || at(k) == 0x2B {
            k += 1;
        }
        if (0x30..=0x39).contains(&at(k)) {
            let mut e: i64 = 0;
            while let c @ 0x30..=0x39 = at(k) {
                e = (e * 10 + i64::from(c - 0x30)).min(1_000_000_000);
                k += 1;
            }
            exp += if eneg { -e } else { e };
            i = k;
        }
    }
    let (value, range) = decimal_to(&digits[..n], exp, sticky, odd);
    ParsedFloat { value: sign(value), used: i, range }
}

/// Hexadecimal float after the `0x` at `i`: None if no hex digit follows
/// (then only the `0` is a number). `odd`: round to odd (see
/// [`round_binary`]).
fn parse_hex(at: &impl Fn(usize) -> u32, mut i: usize, dp: u8, odd: bool) -> Option<ParsedFloat> {
    let mut m: u64 = 0;
    let mut sticky = false;
    let mut exp: i64 = 0;
    let mut seen = false;
    let mut point = false;
    loop {
        let c = at(i);
        if let Some(d) = digit_value(c).filter(|&d| d < 16) {
            seen = true;
            if m >> 60 == 0 {
                m = m << 4 | u64::from(d);
                if point {
                    exp -= 4;
                }
            } else {
                sticky |= d != 0;
                if !point {
                    exp += 4;
                }
            }
            i += 1;
        } else if c == u32::from(dp) && !point {
            point = true;
            i += 1;
        } else {
            break;
        }
    }
    if !seen {
        return None;
    }
    if lower(at(i)) == 0x70 {
        let mut k = i + 1;
        let eneg = at(k) == 0x2D;
        if eneg || at(k) == 0x2B {
            k += 1;
        }
        if (0x30..=0x39).contains(&at(k)) {
            let mut e: i64 = 0;
            while let c @ 0x30..=0x39 = at(k) {
                e = (e * 10 + i64::from(c - 0x30)).min(1_000_000_000);
                k += 1;
            }
            exp += if eneg { -e } else { e };
            i = k;
        }
    }
    if m == 0 {
        return Some(ParsedFloat { value: 0.0, used: i, range: false });
    }
    let (value, range) = round_binary(u128::from(m), exp, sticky, odd);
    Some(ParsedFloat { value, used: i, range })
}

/// The double nearest to `q × 2^exp2` (`sticky`: the true value is a bit
/// more than that), and whether it overflowed or underflowed to zero. With
/// `odd` the result is rounded to odd instead (cut, then the last bit set
/// if anything was cut), for a second rounding to a narrower format.
fn round_binary(q: u128, exp2: i64, sticky: bool, odd: bool) -> (f64, bool) {
    let bl = 128 - i64::from(q.leading_zeros());
    let e = exp2 + bl - 1;
    if e > 1023 {
        return (f64::INFINITY, true);
    }
    let keep = if e >= -1022 { 53 } else { 53 - (-1022 - e) };
    let drop = bl - keep;
    let (mut m, up) = if drop <= 0 {
        ((q << (-drop) as u32) as u64, false)
    } else if drop > 127 {
        (0, false)
    } else {
        let d = drop as u32;
        let rem = q & ((1u128 << d) - 1);
        let half = 1u128 << (d - 1);
        let m = (q >> d) as u64;
        let up = rem > half || (rem == half && (sticky || m & 1 == 1));
        (m, up)
    };
    if odd {
        // Anything cut (q is not 0) makes the last bit 1.
        let cut = sticky || (drop > 0 && (drop > 127 || q & ((1u128 << drop as u32) - 1) != 0));
        m |= u64::from(cut);
    } else {
        m += u64::from(up);
    }
    let mut e = e;
    if e >= -1022 && m == 1 << 53 {
        m >>= 1;
        e += 1;
        if e > 1023 {
            return (f64::INFINITY, true);
        }
    }
    let bits = if e >= -1022 && m >= 1 << 52 { ((e + 1023) as u64) << 52 | (m & ((1 << 52) - 1)) } else { m };
    (f64::from_bits(bits), bits == 0)
}

/// Exact powers of ten representable as doubles.
const POW10: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

/// The double nearest to `D × 10^exp`, where `D` is the integer whose
/// decimal digits (values 0-9) are `digits` (`sticky`: more non-zero digits
/// followed). Returns (value, range error).
pub fn decimal_to_f64(digits: &[u8], exp: i64, sticky: bool) -> (f64, bool) {
    decimal_to(digits, exp, sticky, false)
}

/// [`decimal_to_f64`] for a float: one correct rounding.
pub fn decimal_to_f32(digits: &[u8], exp: i64, sticky: bool) -> (f32, bool) {
    let (d, range) = decimal_to(digits, exp, sticky, true);
    to_f32(d, range)
}

/// The double nearest to `m × 2^exp2` (`sticky`: a bit more), and whether
/// it overflowed or underflowed to zero.
pub fn binary_to_f64(m: u64, exp2: i64, sticky: bool) -> (f64, bool) {
    if m == 0 { (0.0, false) } else { round_binary(u128::from(m), exp2, sticky, false) }
}

/// [`binary_to_f64`] for a float: one correct rounding.
pub fn binary_to_f32(m: u64, exp2: i64, sticky: bool) -> (f32, bool) {
    if m == 0 {
        return (0.0, false);
    }
    let (d, range) = round_binary(u128::from(m), exp2, sticky, true);
    to_f32(d, range)
}

/// A double rounded to odd, rounded once more to a float.
fn to_f32(d: f64, range: bool) -> (f32, bool) {
    let v = d as f32;
    (v, range || (v.is_infinite() && d.is_finite()) || (v == 0.0 && d != 0.0))
}

/// [`decimal_to_f64`], rounded to odd with `odd` (see [`round_binary`]).
fn decimal_to(digits: &[u8], exp: i64, sticky: bool, odd: bool) -> (f64, bool) {
    let mut digits = digits;
    let mut exp = exp;
    while let [rest @ .., 0] = digits {
        digits = rest;
        exp += 1;
    }
    let n = digits.len() as i64;
    if n == 0 {
        return (0.0, false);
    }
    // Magnitude: 10^(n-1+exp) <= value < 10^(n+exp).
    if n + exp > 310 {
        return (f64::INFINITY, true);
    }
    if n + exp < -326 {
        return (0.0, true);
    }
    if n <= 15 && !sticky && !odd && (-22..=22).contains(&exp) {
        let mut m: u64 = 0;
        for &d in digits {
            m = m * 10 + u64::from(d);
        }
        // Both operands are exact, so one rounding: the correct result.
        let v = m as f64;
        let v = if exp >= 0 { v * POW10[exp as usize] } else { v / POW10[(-exp) as usize] };
        return (v, false);
    }
    let mut a = Big::from_digits(digits);
    let mut b = Big::one();
    if exp >= 0 {
        a.mul_pow10(exp as u32);
    } else {
        b.mul_pow10((-exp) as u32);
    }
    // Scale so that the quotient has 65 bits: q in [2^64, 2^65).
    let shift = 65 - (a.bits() as i64 - b.bits() as i64);
    if shift > 0 {
        a.shl(shift as u32);
    } else {
        b.shl((-shift) as u32);
    }
    let (q, rest) = a.div_small_quotient(&b);
    round_binary(q, -shift, sticky || rest, odd)
}

/// Unsigned big integers for the conversion: base 2^32, little endian.
/// 136 limbs hold the largest operands (10^1130 shifted by 65 bits).
#[derive(Clone)]
struct Big {
    limb: [u32; 136],
    n: usize,
}

impl Big {
    fn one() -> Self {
        let mut b = Big { limb: [0; 136], n: 1 };
        b.limb[0] = 1;
        b
    }

    fn from_digits(d: &[u8]) -> Self {
        let mut b = Big { limb: [0; 136], n: 0 };
        for chunk in d.chunks(9) {
            let mut v = 0u32;
            for &x in chunk {
                v = v * 10 + u32::from(x);
            }
            b.mul_add(10u32.pow(chunk.len() as u32), v);
        }
        b
    }

    fn mul_add(&mut self, m: u32, add: u32) {
        let mut carry = u64::from(add);
        for i in 0..self.n {
            let x = u64::from(self.limb[i]) * u64::from(m) + carry;
            self.limb[i] = x as u32;
            carry = x >> 32;
        }
        if carry != 0 {
            self.limb[self.n] = carry as u32;
            self.n += 1;
        }
    }

    fn mul_pow10(&mut self, mut e: u32) {
        while e > 0 {
            let k = e.min(9);
            self.mul_add(10u32.pow(k), 0);
            e -= k;
        }
    }

    fn bits(&self) -> u32 {
        if self.n == 0 { 0 } else { 32 * self.n as u32 - self.limb[self.n - 1].leading_zeros() }
    }

    fn shl(&mut self, s: u32) {
        let (w, b) = ((s / 32) as usize, s % 32);
        if self.n == 0 {
            return;
        }
        let old = self.n;
        self.n += w + 1;
        for i in (0..self.n).rev() {
            let hi = if i >= w && i - w < old { self.limb[i - w] } else { 0 };
            let lo = if b != 0 && i > w && i - w - 1 < old { self.limb[i - w - 1] >> (32 - b) } else { 0 };
            self.limb[i] = if b == 0 { hi } else { hi << b | lo };
        }
        while self.n > 0 && self.limb[self.n - 1] == 0 {
            self.n -= 1;
        }
    }

    fn cmp_shifted(&self, other: &Big, s: u32) -> core::cmp::Ordering {
        let mut o = other.clone();
        o.shl(s);
        self.cmp(&o)
    }

    fn cmp(&self, o: &Big) -> core::cmp::Ordering {
        if self.n != o.n {
            return self.n.cmp(&o.n);
        }
        for i in (0..self.n).rev() {
            if self.limb[i] != o.limb[i] {
                return self.limb[i].cmp(&o.limb[i]);
            }
        }
        core::cmp::Ordering::Equal
    }

    fn sub(&mut self, o: &Big) {
        let mut borrow = 0i64;
        for i in 0..self.n {
            let x = i64::from(self.limb[i]) - i64::from(if i < o.n { o.limb[i] } else { 0 }) - borrow;
            borrow = i64::from(x < 0);
            self.limb[i] = x.rem_euclid(1 << 32) as u32;
        }
        while self.n > 0 && self.limb[self.n - 1] == 0 {
            self.n -= 1;
        }
    }

    /// `self / d` for a quotient below 2^66 (bit-by-bit long division),
    /// and whether a remainder is left.
    fn div_small_quotient(mut self, d: &Big) -> (u128, bool) {
        let mut q = 0u128;
        for bit in (0..66).rev() {
            if self.cmp_shifted(d, bit) != core::cmp::Ordering::Less {
                let mut t = d.clone();
                t.shl(bit);
                self.sub(&t);
                q |= 1 << bit;
            }
        }
        (q, self.n != 0)
    }
}

/// The result of [`parse_int`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParsedInt {
    /// The magnitude (saturated at u64::MAX on overflow).
    pub magnitude: u64,
    pub negative: bool,
    /// Units consumed (0 when no number was found).
    pub used: usize,
    /// The magnitude did not fit in 64 bits.
    pub overflow: bool,
    /// The base was not 0 or 2-36 (EINVAL).
    pub bad_base: bool,
}

/// Parses an integer like `strtol` (sign, `0x`/`0` prefixes for base 0 or
/// 16). Both Microsoft runtimes reject a `0x` with no hex digit after it
/// entirely (nothing is consumed).
pub fn parse_int(at: impl Fn(usize) -> u32, base: i32) -> ParsedInt {
    let mut r = ParsedInt { magnitude: 0, negative: false, used: 0, overflow: false, bad_base: false };
    if base == 1 || !(0..=36).contains(&base) {
        r.bad_base = true;
        return r;
    }
    let mut base = base as u32;
    let mut i = 0;
    while is_space(at(i)) {
        i += 1;
    }
    r.negative = at(i) == 0x2D;
    if r.negative || at(i) == 0x2B {
        i += 1;
    }
    if (base == 0 || base == 16) && at(i) == 0x30 && lower(at(i + 1)) == 0x78 {
        if digit_value(at(i + 2)).is_none_or(|d| d >= 16) {
            r.negative = false;
            return r;
        }
        base = 16;
        i += 2;
    } else if base == 0 {
        base = if at(i) == 0x30 { 8 } else { 10 };
    }
    let start = i;
    while let Some(d) = digit_value(at(i)).filter(|&d| d < base) {
        match r.magnitude.checked_mul(u64::from(base)).and_then(|v| v.checked_add(u64::from(d))) {
            Some(v) => r.magnitude = v,
            None => {
                r.overflow = true;
                r.magnitude = u64::MAX;
            }
        }
        i += 1;
    }
    if i == start {
        r.negative = false;
        return r;
    }
    r.used = i;
    r
}

impl ParsedInt {
    /// The value as a signed integer of `bits` bits (`strtol`, `strtoll`):
    /// clamped to the type's range, with the range error flag.
    pub fn signed(&self, bits: u32) -> (i64, bool) {
        let max = (1u64 << (bits - 1)) - 1;
        if self.negative {
            if self.overflow || self.magnitude > max + 1 { (-(max as i64) - 1, true) } else { ((self.magnitude as i64).wrapping_neg(), false) }
        } else if self.overflow || self.magnitude > max {
            (max as i64, true)
        } else {
            (self.magnitude as i64, false)
        }
    }

    /// The value as an unsigned integer of `bits` bits (`strtoul`,
    /// `strtoull`): a minus sign negates it modulo 2^bits. On overflow the
    /// result is the maximum; msvcrt then still negates it for a minus sign
    /// (`strtoul("-4294967296")` is 1), UCRT does not.
    pub fn unsigned(&self, bits: u32, ucrt: bool) -> (u64, bool) {
        let max = if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 };
        if self.overflow || self.magnitude > max {
            return (if self.negative && !ucrt { max.wrapping_neg() & max } else { max }, true);
        }
        (if self.negative { self.magnitude.wrapping_neg() & max } else { self.magnitude }, false)
    }
}
