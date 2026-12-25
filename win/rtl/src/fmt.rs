//! The `printf` family engine, for narrow (`u8`) and wide (`u16`) output.
//!
//! It reproduces both Microsoft C runtimes, chosen by [`Options`]:
//!
//! * UCRT (`ucrtbase.dll`): exact decimal expansions, two-digit exponents
//!   (three with the legacy option), `inf`/`nan`/`-nan(ind)`/`nan(snan)`,
//!   `%a` with 13 hex digits by default, `hh` means `char`.
//! * msvcrt (`msvcrt.dll`): doubles are cut to 17 significant digits before
//!   rounding, three-digit exponents, specials print as `1.#INF`, `1.#QNAN`,
//!   `1.#SNAN`, `-1.#IND` and round character by character (`%.2f` of an
//!   infinity is `1.#J`), `%a` defaults to 6 hex digits and rounds only
//!   above half, `%#p` adds `0X`, `hh` means `h`, `F` and `N` are ignored
//!   size prefixes and `I` is a prefix only before `32`, `64` or an integer
//!   conversion.
//!
//! Both round exact halves away from zero (`%.0f` of 2.5 is `3`), except
//! that UCRT's standard-rounding option rounds them to even (`%.0f` of 2.5
//! is `2`, of -0.5 is `-0`; `%.1a` of 1.03125 is `0x1.0p+0`). Both print
//! unknown conversion characters as themselves, print `(null)` for null
//! strings and pad strings and characters with zeros under the `0` flag.
//!
//! Arguments come from an [`ArgList`]: on x64 Windows every variadic
//! argument takes one 8-byte slot, so a `va_list` is a pointer to slots
//! ([`VaList`]). Characters that change width (narrow strings in wide output
//! and the reverse) go through a [`Convert`] for the current locale. A wide
//! string with a character that has no multibyte encoding is written up to
//! that character, padded on the left as if all of it could be shown, and
//! ends the call; a single character (`%lc`) without one leaves its whole
//! field out and the call goes on.

use crate::num::Decimal;

/// A character unit: `u8` for the narrow functions, `u16` for the wide.
pub trait Unit: Copy + Eq + 'static {
    const WIDE: bool;
    fn from_u8(b: u8) -> Self;
    /// A UTF-16 unit (narrow units keep the low byte; only used when WIDE).
    fn from_u16(c: u16) -> Self;
    fn get(self) -> u32;
}

impl Unit for u8 {
    const WIDE: bool = false;
    fn from_u8(b: u8) -> Self {
        b
    }
    fn from_u16(c: u16) -> Self {
        c as u8
    }
    fn get(self) -> u32 {
        u32::from(self)
    }
}

impl Unit for u16 {
    const WIDE: bool = true;
    fn from_u8(b: u8) -> Self {
        u16::from(b)
    }
    fn from_u16(c: u16) -> Self {
        c
    }
    fn get(self) -> u32 {
        u32::from(self)
    }
}

/// Where the output goes. `write` returns false on an output error, which
/// ends formatting with [`Error::Output`].
pub trait Sink<C> {
    fn write(&mut self, units: &[C]) -> bool;
}

/// The variadic arguments, one 8-byte slot each.
pub trait ArgList {
    fn next(&mut self) -> u64;
}

/// A Windows x64 `va_list`: a pointer to consecutive 8-byte slots.
pub struct VaList(pub *const u64);

impl ArgList for VaList {
    fn next(&mut self) -> u64 {
        // SAFETY: the caller of `format` vouches for the argument list.
        let v = unsafe { self.0.read_unaligned() };
        // SAFETY: as above.
        self.0 = unsafe { self.0.add(1) };
        v
    }
}

/// Arguments from a slice (tests and internal callers); missing ones read 0.
pub struct SliceArgs<'a> {
    pub args: &'a [u64],
    pub at: usize,
}

impl ArgList for SliceArgs<'_> {
    fn next(&mut self) -> u64 {
        let v = self.args.get(self.at).copied().unwrap_or(0);
        self.at += 1;
        v
    }
}

/// Character conversion in the current locale.
pub trait Convert {
    /// The multibyte encoding of `c`, or None if it has none.
    fn wide_to_narrow(&self, c: u16, out: &mut [u8; 8]) -> Option<usize>;
    /// The first character of `bytes` as UTF-16, and how many bytes it took;
    /// None if they do not start a valid character.
    fn narrow_to_wide(&self, bytes: &[u8]) -> Option<(usize, u16)>;
    /// What a wide argument's character becomes in wide output.
    fn wide_shown(&self, c: u16) -> u16 {
        c
    }
}

/// The "C" locale: bytes are the code points 0-255.
pub struct CLocale;

impl Convert for CLocale {
    fn wide_to_narrow(&self, c: u16, out: &mut [u8; 8]) -> Option<usize> {
        let b = u8::try_from(c).ok()?;
        out[0] = b;
        Some(1)
    }
    fn narrow_to_wide(&self, bytes: &[u8]) -> Option<(usize, u16)> {
        bytes.first().map(|&b| (1, u16::from(b)))
    }
}

/// Which runtime to imitate and its options.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Classic `msvcrt.dll` behaviour (else UCRT).
    pub msvcrt: bool,
    /// Exponents get at least three digits (always so for msvcrt).
    pub three_digit_exponent: bool,
    /// In the wide functions, `%s`/`%c` take narrow arguments (ISO C);
    /// otherwise they take wide ones (Microsoft's legacy meaning).
    pub iso_wide: bool,
    /// `%n` is allowed (UCRT, after `_set_printf_count_output`; never in
    /// msvcrt).
    pub allow_count: bool,
    /// The locale's decimal point.
    pub decimal_point: u8,
    /// Exact halves round to even (UCRT option 0x20, which current SDK
    /// headers pass by default).
    pub standard_rounding: bool,
}

impl Options {
    pub const UCRT: Options =
        Options { msvcrt: false, three_digit_exponent: false, iso_wide: false, allow_count: false, decimal_point: b'.', standard_rounding: false };
    pub const MSVCRT: Options =
        Options { msvcrt: true, three_digit_exponent: true, iso_wide: false, allow_count: false, decimal_point: b'.', standard_rounding: false };

    /// UCRT options from the `__stdio_common_v*printf` option bits.
    pub fn ucrt(bits: u64) -> Options {
        Options { three_digit_exponent: bits & 0x10 != 0, iso_wide: bits & 0x04 == 0, standard_rounding: bits & 0x20 != 0, ..Options::UCRT }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A character could not be converted (EILSEQ).
    Encoding,
    /// `%n` while it is disabled (the CRT reports an invalid parameter).
    CountDisabled,
    /// The sink failed.
    Output,
    /// More than `i32::MAX` units.
    Overflow,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Len {
    Default,
    Hh,
    H,
    L,
    Ll,
    BigL,
    J,
    Z,
    T,
    I,
    I32,
    I64,
    W,
}

#[derive(Clone, Copy, Default)]
struct Spec {
    left: bool,
    plus: bool,
    space: bool,
    alt: bool,
    zero: bool,
    width: usize,
    prec: Option<usize>,
}

const BUF: usize = 128;
/// Largest count a printf function can return.
const MAX_TOTAL: usize = i32::MAX as usize;

/// Buffered output with a running count.
struct Out<'a, C: Unit> {
    sink: &'a mut dyn Sink<C>,
    buf: [C; BUF],
    n: usize,
    total: usize,
    failed: bool,
}

impl<C: Unit> Out<'_, C> {
    fn put(&mut self, c: C) {
        if self.n == BUF {
            self.flush();
        }
        self.buf[self.n] = c;
        self.n += 1;
        self.total += 1;
    }

    fn ascii(&mut self, b: u8) {
        self.put(C::from_u8(b));
    }

    fn ascii_all(&mut self, s: &[u8]) {
        for &b in s {
            self.ascii(b);
        }
    }

    fn repeat(&mut self, b: u8, n: usize) {
        for _ in 0..n {
            if self.failed || self.total > MAX_TOTAL {
                return;
            }
            self.ascii(b);
        }
    }

    fn flush(&mut self) {
        if self.n > 0 {
            if !self.failed && !self.sink.write(&self.buf[..self.n]) {
                self.failed = true;
            }
            self.n = 0;
        }
    }
}

/// Reads unit `i` of a NUL-terminated string.
///
/// # Safety
/// `p` must be readable up to and including its terminator, and `i` must
/// not be past it.
unsafe fn at<C: Unit>(p: *const C, i: usize) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { p.add(i).read().get() }
}

/// Formats `fmt` with `args` into `sink`; returns the number of units
/// written.
///
/// # Safety
/// `fmt` must be a NUL-terminated string. The arguments must match the
/// format: string, `%n` and `%Z` arguments are dereferenced.
pub unsafe fn format<C: Unit>(
    sink: &mut dyn Sink<C>,
    fmt: *const C,
    args: &mut dyn ArgList,
    opt: &Options,
    conv: &dyn Convert,
) -> Result<usize, Error> {
    let mut out = Out { sink, buf: [C::from_u8(0); BUF], n: 0, total: 0, failed: false };
    // SAFETY: forwarded caller contract.
    let r = unsafe { run(&mut out, fmt, args, opt, conv) };
    out.flush();
    r?;
    if out.failed {
        return Err(Error::Output);
    }
    if out.total > MAX_TOTAL {
        return Err(Error::Overflow);
    }
    Ok(out.total)
}

fn digit_of(c: u32) -> Option<usize> {
    (0x30..=0x39).contains(&c).then(|| (c - 0x30) as usize)
}

/// # Safety
/// As for [`format`].
unsafe fn run<C: Unit>(out: &mut Out<'_, C>, fmt: *const C, args: &mut dyn ArgList, opt: &Options, conv: &dyn Convert) -> Result<(), Error> {
    let mut i = 0usize;
    // SAFETY (every `at` below): each read is of the unit after one that was
    // not the terminator, so it never passes the terminator.
    loop {
        if out.failed || out.total > MAX_TOTAL {
            return Ok(());
        }
        let c = unsafe { at(fmt, i) };
        if c == 0 {
            return Ok(());
        }
        i += 1;
        if c != u32::from(b'%') {
            out.put(unsafe { fmt.add(i - 1).read() });
            continue;
        }
        let mut s = Spec::default();
        loop {
            match unsafe { at(fmt, i) } {
                0x2D => s.left = true,
                0x2B => s.plus = true,
                0x20 => s.space = true,
                0x23 => s.alt = true,
                0x30 => s.zero = true,
                _ => break,
            }
            i += 1;
        }
        if unsafe { at(fmt, i) } == u32::from(b'*') {
            i += 1;
            let v = args.next() as i32;
            if v < 0 {
                s.left = true;
            }
            s.width = v.unsigned_abs() as usize;
        } else {
            while let Some(d) = digit_of(unsafe { at(fmt, i) }) {
                s.width = s.width.saturating_mul(10).saturating_add(d).min(MAX_TOTAL);
                i += 1;
            }
        }
        if unsafe { at(fmt, i) } == u32::from(b'.') {
            i += 1;
            if unsafe { at(fmt, i) } == u32::from(b'*') {
                i += 1;
                let v = args.next() as i32;
                s.prec = (v >= 0).then_some(v as usize);
            } else {
                let mut p = 0usize;
                while let Some(d) = digit_of(unsafe { at(fmt, i) }) {
                    p = p.saturating_mul(10).saturating_add(d).min(MAX_TOTAL);
                    i += 1;
                }
                s.prec = Some(p);
            }
        }
        let len = unsafe { length(fmt, &mut i, opt) };
        let k = unsafe { at(fmt, i) };
        if k == 0 {
            return Ok(());
        }
        i += 1;
        let Some(k) = u8::try_from(k).ok().filter(u8::is_ascii) else {
            out.put(unsafe { fmt.add(i - 1).read() });
            continue;
        };
        match k {
            b'd' | b'i' => integer(out, &s, len, args.next(), 10, true, false, opt),
            b'u' => integer(out, &s, len, args.next(), 10, false, false, opt),
            b'o' => integer(out, &s, len, args.next(), 8, false, false, opt),
            b'x' => integer(out, &s, len, args.next(), 16, false, false, opt),
            b'X' => integer(out, &s, len, args.next(), 16, false, true, opt),
            b'p' => pointer(out, &s, args.next(), opt),
            b'f' | b'e' | b'g' | b'a' | b'E' | b'G' | b'A' => float(out, &s, k, args.next(), opt),
            b'F' if !opt.msvcrt => float(out, &s, k, args.next(), opt),
            b'c' | b'C' => character(out, &s, k, len, args.next(), opt, conv)?,
            b's' | b'S' => unsafe { string(out, &s, k, len, args.next(), opt, conv)? },
            b'Z' => unsafe { counted_string(out, &s, len, args.next(), conv)? },
            b'n' => {
                if !opt.allow_count {
                    return Err(Error::CountDisabled);
                }
                let p = args.next() as usize;
                let n = out.total;
                // SAFETY: the caller passed a pointer of the size the
                // length modifier names.
                unsafe {
                    match len {
                        Len::Hh if !opt.msvcrt => (p as *mut i8).write_unaligned(n as i8),
                        Len::H | Len::Hh => (p as *mut i16).write_unaligned(n as i16),
                        Len::Ll | Len::I64 | Len::J | Len::Z | Len::T | Len::I => (p as *mut i64).write_unaligned(n as i64),
                        _ => (p as *mut i32).write_unaligned(n as i32),
                    }
                }
            }
            _ => out.ascii(k),
        }
    }
}

/// Parses a length modifier at `fmt[*i]`.
///
/// # Safety
/// `fmt[*i]` must be readable (at or before the terminator).
unsafe fn length<C: Unit>(fmt: *const C, i: &mut usize, opt: &Options) -> Len {
    let ch = |b: u8| u32::from(b);
    // SAFETY: the caller's contract for `*i`; later units are read only
    // after a unit that matched a non-zero character.
    let first = unsafe { at(fmt, *i) };
    if opt.msvcrt && (first == ch(b'F') || first == ch(b'N')) {
        *i += 1;
        return Len::Default;
    }
    let next = |k: usize| unsafe { at(fmt, *i + k) };
    let (len, n) = match u8::try_from(first).unwrap_or(0) {
        b'h' if next(1) == ch(b'h') => (if opt.msvcrt { Len::H } else { Len::Hh }, 2),
        b'h' => (Len::H, 1),
        b'l' if next(1) == ch(b'l') => (Len::Ll, 2),
        b'l' => (Len::L, 1),
        b'L' => (Len::BigL, 1),
        b'j' => (Len::J, 1),
        b'z' => (Len::Z, 1),
        b't' => (Len::T, 1),
        b'w' => (Len::W, 1),
        b'I' => {
            let n1 = next(1);
            if n1 == ch(b'6') && next(2) == ch(b'4') {
                (Len::I64, 3)
            } else if n1 == ch(b'3') && next(2) == ch(b'2') {
                (Len::I32, 3)
            } else if !opt.msvcrt || b"diouxX".iter().any(|&b| n1 == ch(b)) {
                (Len::I, 1)
            } else {
                (Len::Default, 0)
            }
        }
        _ => (Len::Default, 0),
    };
    *i += n;
    len
}

/// Writes a field: `prefix` (sign, `0x`), then zeros or spaces as the spec
/// asks, then `body_len` units from `body`.
fn pad<C: Unit>(out: &mut Out<'_, C>, s: &Spec, prefix: &[u8], zero_ok: bool, body_len: usize, body: impl FnOnce(&mut Out<'_, C>)) {
    let total = prefix.len() + body_len;
    let fill = s.width.saturating_sub(total);
    if s.left {
        out.ascii_all(prefix);
        body(out);
        out.repeat(b' ', fill);
    } else if s.zero && zero_ok {
        out.ascii_all(prefix);
        out.repeat(b'0', fill);
        body(out);
    } else {
        out.repeat(b' ', fill);
        out.ascii_all(prefix);
        body(out);
    }
}

#[allow(clippy::too_many_arguments)]
fn integer<C: Unit>(out: &mut Out<'_, C>, s: &Spec, len: Len, raw: u64, base: u64, signed: bool, upper: bool, opt: &Options) {
    let bits = match len {
        Len::Hh if !opt.msvcrt => 8,
        Len::H | Len::Hh => 16,
        Len::Ll | Len::I64 | Len::J | Len::Z | Len::T | Len::I => 64,
        _ => 32,
    };
    let (neg, mag) = if signed {
        let v = (raw << (64 - bits)) as i64 >> (64 - bits);
        (v < 0, v.unsigned_abs())
    } else {
        (false, if bits == 64 { raw } else { raw & ((1u64 << bits) - 1) })
    };
    let mut buf = [0u8; 24];
    let mut n = 0;
    let mut v = mag;
    while v != 0 {
        let d = (v % base) as u8;
        buf[23 - n] = if d < 10 { b'0' + d } else if upper { b'A' + d - 10 } else { b'a' + d - 10 };
        n += 1;
        v /= base;
    }
    let digits = &buf[24 - n..];
    let mut zeros = s.prec.map_or(0, |p| p.saturating_sub(n));
    if s.prec.is_none() && mag == 0 {
        zeros = 1;
    }
    if base == 8 && s.alt && zeros == 0 && digits.first() != Some(&b'0') {
        zeros = 1;
    }
    let mut prefix = [0u8; 2];
    let mut plen = 0;
    if neg {
        prefix[0] = b'-';
        plen = 1;
    } else if signed && s.plus {
        prefix[0] = b'+';
        plen = 1;
    } else if signed && s.space {
        prefix[0] = b' ';
        plen = 1;
    }
    if base == 16 && s.alt && mag != 0 {
        prefix = [b'0', if upper { b'X' } else { b'x' }];
        plen = 2;
    }
    pad(out, s, &prefix[..plen], s.prec.is_none(), zeros + n, |o| {
        o.repeat(b'0', zeros);
        o.ascii_all(digits);
    });
}

fn pointer<C: Unit>(out: &mut Out<'_, C>, s: &Spec, raw: u64, opt: &Options) {
    let mut digits = [0u8; 16];
    for (k, d) in digits.iter_mut().enumerate() {
        let nib = ((raw >> (60 - 4 * k)) & 0xF) as u8;
        *d = if nib < 10 { b'0' + nib } else { b'A' + nib - 10 };
    }
    let prefix: &[u8] = if opt.msvcrt && s.alt { b"0X" } else { b"" };
    let s = Spec { zero: false, ..*s };
    pad(out, &s, prefix, false, 16, |o| o.ascii_all(&digits));
}

/// How a float's body is laid out.
enum Body {
    /// Fixed notation with `prec` decimals.
    Fixed { prec: usize },
    /// Scientific notation with `prec` decimals and at least `exp_digits`
    /// exponent digits.
    Sci { prec: usize, exp_digits: usize },
    /// Literal text (UCRT's inf and nan).
    Text(&'static [u8]),
    /// Hex float: lead digit, 52-bit fraction (already rounded), digits.
    Hex { lead: u8, mant: u64, digits: usize, exp: i32, special: bool },
}

struct FloatOut<'d> {
    d: &'d Decimal,
    zero: bool,
    body: Body,
    alt: bool,
    upper: bool,
    dp: u8,
}

impl FloatOut<'_> {
    /// Calls `emit` with each byte of the body; returns how many there were.
    fn emit(&self, mut emit: impl FnMut(u8)) -> usize {
        let mut n = 0usize;
        let mut put = |b: u8| {
            emit(b);
            n += 1;
        };
        let up = |b: u8| if self.upper { b.to_ascii_uppercase() } else { b };
        match self.body {
            Body::Text(t) => {
                for &b in t {
                    put(up(b));
                }
            }
            Body::Fixed { prec } => {
                let exp = if self.zero { 1 } else { self.d.exp };
                if exp <= 0 {
                    put(b'0');
                } else {
                    for k in 0..exp as usize {
                        put(self.d.digit(k));
                    }
                }
                if prec > 0 || self.alt {
                    put(self.dp);
                }
                for k in 0..prec {
                    let pos = i64::from(exp) + k as i64;
                    put(if pos < 0 { b'0' } else { self.d.digit(pos as usize) });
                }
            }
            Body::Sci { prec, exp_digits } => {
                put(self.d.digit(0));
                if prec > 0 || self.alt {
                    put(self.dp);
                }
                for k in 1..=prec {
                    put(self.d.digit(k));
                }
                put(if self.upper { b'E' } else { b'e' });
                let x = if self.zero { 0 } else { self.d.exp - 1 };
                put(if x < 0 { b'-' } else { b'+' });
                exponent(x.unsigned_abs(), exp_digits, &mut put);
            }
            Body::Hex { lead, mant, digits, exp, special } => {
                put(lead);
                if digits > 0 || self.alt {
                    put(self.dp);
                }
                for k in 0..digits {
                    if special {
                        put(self.d.digit(k + 1));
                    } else if k < 13 {
                        let nib = ((mant >> (48 - 4 * k)) & 0xF) as u8;
                        put(up(if nib < 10 { b'0' + nib } else { b'a' + nib - 10 }));
                    } else {
                        put(b'0');
                    }
                }
                put(if self.upper { b'P' } else { b'p' });
                put(if exp < 0 { b'-' } else { b'+' });
                exponent(exp.unsigned_abs(), 1, &mut put);
            }
        }
        n
    }
}

fn exponent(x: u32, min_digits: usize, put: &mut impl FnMut(u8)) {
    let mut buf = [0u8; 10];
    let mut n = 0;
    let mut v = x;
    while v != 0 || n < min_digits {
        buf[n] = b'0' + (v % 10) as u8;
        n += 1;
        v /= 10;
    }
    while n > 0 {
        n -= 1;
        put(buf[n]);
    }
}

fn float<C: Unit>(out: &mut Out<'_, C>, s: &Spec, k: u8, raw: u64, opt: &Options) {
    let v = f64::from_bits(raw);
    let neg = raw >> 63 != 0;
    let upper = k.is_ascii_uppercase();
    let kind = k.to_ascii_lowercase();
    let exp_digits = if opt.msvcrt || opt.three_digit_exponent { 3 } else { 2 };
    let mut d;
    let mut zero = false;
    let mut special = false;
    if !v.is_finite() {
        let quiet = raw & (1 << 51) != 0;
        let ind = neg && raw & 0x000F_FFFF_FFFF_FFFF == 1 << 51;
        if !opt.msvcrt {
            let text: &'static [u8] = if v.is_infinite() {
                b"inf"
            } else if !quiet {
                b"nan(snan)"
            } else if ind {
                b"nan(ind)"
            } else {
                b"nan"
            };
            let f = FloatOut { d: &Decimal::zero(), zero: false, body: Body::Text(text), alt: false, upper, dp: opt.decimal_point };
            return finish_float(out, s, neg, b"", false, &f);
        }
        let text: &[u8] = if v.is_infinite() {
            b"1#INF"
        } else if ind {
            b"1#IND"
        } else if quiet {
            b"1#QNAN"
        } else {
            b"1#SNAN"
        };
        d = Decimal::special(text);
        special = true;
    } else {
        d = Decimal::from_f64(v);
        zero = d.is_zero();
        if opt.msvcrt {
            d.round_half_down(17);
        }
    }
    let round = |d: &mut Decimal, n: isize| if opt.standard_rounding && !special { d.round_to_even(n) } else { d.round_to(n) };
    let body = match kind {
        b'f' => {
            let prec = s.prec.unwrap_or(6);
            if !zero {
                let n = d.exp as isize + prec as isize;
                round(&mut d, n);
            }
            Body::Fixed { prec }
        }
        b'e' => {
            let prec = s.prec.unwrap_or(6);
            if !zero {
                round(&mut d, prec as isize + 1);
            }
            Body::Sci { prec, exp_digits }
        }
        b'g' => {
            let p = match s.prec {
                Some(0) => 1,
                Some(p) => p,
                None => 6,
            };
            let x = if zero {
                if opt.msvcrt { -1 } else { 0 }
            } else {
                round(&mut d, p as isize);
                i64::from(d.exp) - 1
            };
            let significant = if zero { 0 } else { d.len as i64 };
            if (p as i64) > x && x >= -4 {
                let mut prec = (p as i64 - 1 - x) as usize;
                if !s.alt {
                    let exp = if zero { 1 } else { i64::from(d.exp) };
                    prec = prec.min((significant - exp).max(0) as usize);
                }
                Body::Fixed { prec }
            } else {
                let mut prec = p - 1;
                if !s.alt {
                    prec = prec.min((significant - 1).max(0) as usize);
                }
                Body::Sci { prec, exp_digits }
            }
        }
        _ => {
            let digits = s.prec.unwrap_or(if opt.msvcrt { 6 } else { 13 });
            if special {
                Body::Hex { lead: b'1', mant: 0, digits, exp: 0, special: true }
            } else {
                let e = ((raw >> 52) & 0x7FF) as i32;
                let mut mant = raw & 0x000F_FFFF_FFFF_FFFF;
                let mut lead = u8::from(e != 0);
                let exp = if e == 0 { if mant == 0 { 0 } else { -1022 } } else { e - 1023 };
                if digits < 13 {
                    let drop = 4 * (13 - digits as u32);
                    let rem = mant & ((1u64 << drop) - 1);
                    let half = 1u64 << (drop - 1);
                    mant >>= drop;
                    // msvcrt looks only at the next hex digit and rounds up
                    // from 9; UCRT rounds halves up, or to even with
                    // standard rounding (the last kept digit is the lead
                    // digit when none follow the point).
                    let odd = if digits == 0 { lead & 1 == 1 } else { mant & 1 == 1 };
                    let round_up = if opt.msvcrt {
                        rem >> (drop - 4) > 8
                    } else if opt.standard_rounding {
                        rem > half || (rem == half && odd)
                    } else {
                        rem >= half
                    };
                    if round_up {
                        mant += 1;
                        if mant >> (4 * digits as u32) != 0 {
                            lead += 1;
                            mant &= (1u64 << (4 * digits as u32)) - 1;
                        }
                    }
                    mant <<= drop;
                }
                Body::Hex { lead: b'0' + lead, mant, digits, exp, special: false }
            }
        }
    };
    let prefix: &[u8] = match kind {
        b'a' if upper => b"0X",
        b'a' => b"0x",
        _ => b"",
    };
    let f = FloatOut { d: &d, zero, body, alt: s.alt, upper, dp: opt.decimal_point };
    if opt.msvcrt && kind == b'a' && s.zero && !s.left {
        // msvcrt zero-pads in front of the "0x".
        let mut pre = [0u8; 1];
        let n = sign(s, neg, &mut pre);
        let len = 2 + f.emit(|_| {});
        let fill = s.width.saturating_sub(n + len);
        out.ascii_all(&pre[..n]);
        out.repeat(b'0', fill);
        out.ascii_all(prefix);
        f.emit(|b| out.ascii(b));
        return;
    }
    finish_float(out, s, neg, prefix, true, &f);
}

/// The sign character of a number, if any; returns its length.
fn sign(s: &Spec, neg: bool, out: &mut [u8; 1]) -> usize {
    let c = if neg {
        b'-'
    } else if s.plus {
        b'+'
    } else if s.space {
        b' '
    } else {
        return 0;
    };
    out[0] = c;
    1
}

fn finish_float<C: Unit>(out: &mut Out<'_, C>, s: &Spec, neg: bool, prefix: &[u8], zero_ok: bool, f: &FloatOut<'_>) {
    let mut pre = [0u8; 3];
    let mut n = 0;
    if neg {
        pre[0] = b'-';
        n = 1;
    } else if s.plus {
        pre[0] = b'+';
        n = 1;
    } else if s.space {
        pre[0] = b' ';
        n = 1;
    }
    pre[n..n + prefix.len()].copy_from_slice(prefix);
    n += prefix.len();
    let len = f.emit(|_| {});
    pad(out, s, &pre[..n], zero_ok, len, |o| {
        f.emit(|b| o.ascii(b));
    });
}

/// Whether a `c`/`s`/`C`/`S` conversion takes a wide argument.
fn wide_arg<C: Unit>(k: u8, len: Len, opt: &Options) -> bool {
    match len {
        Len::H => false,
        Len::L | Len::W => true,
        _ => {
            let upper = k.is_ascii_uppercase();
            if C::WIDE && !opt.iso_wide { !upper } else { upper }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn character<C: Unit>(out: &mut Out<'_, C>, s: &Spec, k: u8, len: Len, raw: u64, opt: &Options, conv: &dyn Convert) -> Result<(), Error> {
    let wide = wide_arg::<C>(k, len, opt);
    let mut units = [C::from_u8(0); 8];
    let n;
    if C::WIDE {
        units[0] = if wide { C::from_u16(conv.wide_shown(raw as u16)) } else { C::from_u16(conv.narrow_to_wide(&[raw as u8]).ok_or(Error::Encoding)?.1) };
        n = 1;
    } else if wide {
        let mut b = [0u8; 8];
        let Some(used) = conv.wide_to_narrow(raw as u16, &mut b) else {
            return Ok(());
        };
        n = used;
        for (u, &x) in units.iter_mut().zip(&b[..n]) {
            *u = C::from_u8(x);
        }
    } else {
        units[0] = C::from_u8(raw as u8);
        n = 1;
    }
    let s = Spec { prec: None, ..*s };
    pad(out, &s, b"", true, n, |o| {
        for &u in &units[..n] {
            o.put(u);
        }
    });
    Ok(())
}

/// A string argument: narrow or wide units.
#[derive(Clone, Copy)]
enum Text<'a> {
    Narrow(&'a [u8]),
    Wide(&'a [u16]),
}

/// Emits `t` into the output (or only counts, when `out` is None), limited
/// to `prec` output units; returns the count. A wide character that cannot
/// be converted counts as one unit and ends the output.
fn emit_text<C: Unit>(mut out: Option<&mut Out<'_, C>>, t: Text<'_>, prec: Option<usize>, conv: &dyn Convert) -> Result<usize, Error> {
    let limit = prec.unwrap_or(usize::MAX);
    let mut n = 0usize;
    match t {
        Text::Narrow(b) if !C::WIDE => {
            n = b.len().min(limit);
            if let Some(o) = out {
                o.ascii_all(&b[..n]);
            }
        }
        Text::Narrow(b) => {
            let mut i = 0;
            while i < b.len() && n < limit {
                let (used, w) = conv.narrow_to_wide(&b[i..]).ok_or(Error::Encoding)?;
                if let Some(o) = out.as_deref_mut() {
                    o.put(C::from_u16(w));
                }
                n += 1;
                i += used.max(1);
            }
        }
        Text::Wide(w) if C::WIDE => {
            n = w.len().min(limit);
            if let Some(o) = out {
                for &x in &w[..n] {
                    o.put(C::from_u16(conv.wide_shown(x)));
                }
            }
        }
        Text::Wide(w) => {
            for &c in w {
                // Characters past the precision are never converted (one
                // that cannot be must not fail the call).
                if n >= limit {
                    break;
                }
                let mut b = [0u8; 8];
                let used = match conv.wide_to_narrow(c, &mut b) {
                    Some(used) => used,
                    None if out.is_none() => 1,
                    None => return Err(Error::Encoding),
                };
                if n + used > limit {
                    break;
                }
                if let Some(o) = out.as_deref_mut() {
                    o.ascii_all(&b[..used]);
                }
                n += used;
            }
        }
    }
    Ok(n)
}

fn field<C: Unit>(out: &mut Out<'_, C>, s: &Spec, t: Text<'_>, conv: &dyn Convert) -> Result<(), Error> {
    let n = emit_text::<C>(None, t, s.prec, conv)?;
    if s.left {
        // Nothing follows a character that cannot be converted.
        emit_text(Some(&mut *out), t, s.prec, conv)?;
        out.repeat(b' ', s.width.saturating_sub(n));
        return Ok(());
    }
    let mut result = Ok(0);
    pad(out, s, b"", true, n, |o| result = emit_text(Some(o), t, s.prec, conv));
    result.map(drop)
}

/// Length of a NUL-terminated string, reading no more than `max` units.
///
/// # Safety
/// `p` must be readable up to its terminator or `max` units.
unsafe fn strnlen<T: Copy + Eq + Default>(p: *const T, max: usize) -> usize {
    let mut n = 0;
    // SAFETY: the caller's contract.
    while n < max && unsafe { p.add(n).read() } != T::default() {
        n += 1;
    }
    n
}

const NULL_W: [u16; 6] = [0x28, 0x6E, 0x75, 0x6C, 0x6C, 0x29];

/// # Safety
/// A non-null `raw` must point at a NUL-terminated string of the argument's
/// width (or at least `precision` readable units).
#[allow(clippy::too_many_arguments)]
unsafe fn string<C: Unit>(out: &mut Out<'_, C>, s: &Spec, k: u8, len: Len, raw: u64, opt: &Options, conv: &dyn Convert) -> Result<(), Error> {
    let wide = wide_arg::<C>(k, len, opt);
    let p = raw as usize;
    // With the precision, reading may stop there when units map one to one.
    let cap = |one_to_one: bool| if one_to_one { s.prec.unwrap_or(usize::MAX) } else { usize::MAX };
    let t = if p == 0 {
        if wide && C::WIDE { Text::Wide(&NULL_W) } else { Text::Narrow(b"(null)") }
    } else if wide {
        // Each wide character gives at least one narrow byte, so no more
        // than the precision is ever read (as both runtimes do).
        // SAFETY: the caller's contract.
        let n = unsafe { strnlen(p as *const u16, cap(true)) };
        Text::Wide(unsafe { core::slice::from_raw_parts(p as *const u16, n) })
    } else {
        // SAFETY: the caller's contract.
        let n = unsafe { strnlen(p as *const u8, cap(!C::WIDE)) };
        Text::Narrow(unsafe { core::slice::from_raw_parts(p as *const u8, n) })
    };
    field(out, s, t, conv)
}

/// `%Z`: a counted ANSI_STRING (or UNICODE_STRING with `l`/`w`).
///
/// # Safety
/// A non-null `raw` must point at a counted string whose buffer holds
/// `Length` bytes.
unsafe fn counted_string<C: Unit>(out: &mut Out<'_, C>, s: &Spec, len: Len, raw: u64, conv: &dyn Convert) -> Result<(), Error> {
    let p = raw as usize;
    let wide = matches!(len, Len::L | Len::W);
    // SAFETY: the caller's contract.
    let (bytes, buffer) = if p == 0 { (0, 0) } else { unsafe { ((p as *const u16).read_unaligned(), ((p + 8) as *const usize).read_unaligned()) } };
    let t = if p == 0 || buffer == 0 {
        Text::Narrow(b"(null)")
    } else if wide {
        // SAFETY: Length bytes at Buffer.
        Text::Wide(unsafe { core::slice::from_raw_parts(buffer as *const u16, usize::from(bytes) / 2) })
    } else {
        // SAFETY: as above.
        Text::Narrow(unsafe { core::slice::from_raw_parts(buffer as *const u8, usize::from(bytes)) })
    };
    field(out, s, t, conv)
}

#[cfg(test)]
mod tests;
