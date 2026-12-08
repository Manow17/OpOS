//! The `scanf` family engine, for narrow (`u8`) and wide (`u16`) input.
//!
//! Input comes one unit at a time from an [`Input`], which must be able to
//! give back the last unit it returned: like the Microsoft runtimes, the
//! engine looks at most one unit ahead, so a conversion that stops on a
//! unit it cannot use leaves exactly that unit unread (`"-x"` read with
//! `%d` loses the `-`; `"0x"` read with `%x` is a failure that used both
//! characters). Arguments come from an [`ArgList`], as for [`crate::fmt`]:
//! one 8-byte slot per pointer (and per buffer size in the `_s` functions).
//!
//! It reproduces both Microsoft C runtimes, chosen by [`Options`]. What
//! both do:
//!
//! * An unknown conversion, a missing one, a width of 0 or (UCRT) a size
//!   prefix that does not go with the conversion ends the scan quietly,
//!   with the count so far (no invalid-parameter report).
//! * `%%` does not skip white space before the `%`.
//! * `"0x"` with no hexadecimal digit after it is not a number.
//! * In the `_s` functions a field that does not fit stores as much as
//!   leaves room for the terminator, then empties the buffer (ENOMEM).
//! * A wide character without a narrow form, stored narrow, stores
//!   nothing (EILSEQ) but needs room in an `_s` buffer; the conversion
//!   leaves the code page's `?` where it would have gone, or in the C
//!   locale clears up to 5 bytes there (MB_LEN_MAX; 1 in msvcrt's `_s`
//!   functions, its MB_CUR_MAX), within the buffer.
//!
//! UCRT (`ucrtbase.dll`):
//!
//! * A failure (mismatch, bad number, buffer too small) returns EOF when
//!   nothing was assigned and the input has ended.
//! * Integers that do not fit are clamped like `strtoll`/`strtoull` (ERANGE)
//!   and then cut to the destination's size.
//! * Floats accept `inf`, `infinity`, `nan`, `nan(...)` (`nan` is
//!   0x7FFF...F, `nan(ind)` 0xFFF8... whatever its sign, `nan(snan)`
//!   0x7FF0...1) and hexadecimal (`0x1.8p3`), and are rounded once to the
//!   destination's type. An exponent needs digits.
//! * `hh` is `char`; `I` is a prefix only before `32`, `64` or an integer
//!   conversion, else it is itself a conversion (as `%i`).
//! * In the wide functions without the legacy option (0x2), `%c`, `%C`,
//!   `%s`, `%S` and `%[` all store narrow characters. A narrow byte stored
//!   as a wide character is sign-extended in every locale (0xE9 becomes
//!   0xFFE9; msvcrt converts it by the locale's code page).
//! * A `%c` cut short by the end of the input fails, except with the
//!   msvcrt-compatibility option (0x4).
//! * In a `%[` set a `]` right after the `[` (or `[^`) starts no range:
//!   `%[]-a]` is `]`, `-` and `a`.
//! * An `_s` size of 0 fails (ENOMEM) before the field is read; with the
//!   msvcrt-compatibility option one character is read and the buffer
//!   emptied first.
//!
//! msvcrt (`msvcrt.dll`):
//!
//! * A failure returns EOF only when nothing was converted (even without
//!   assignment) and the input has ended; the wide functions never return
//!   EOF. Once the input has ended, only a directive `%n` is still carried
//!   out (white space or a literal before it ends the scan).
//! * Integers wrap around. `%p` takes no `0x`.
//! * Floats are decimal only (`e`, `E`, `f`, `g`, `G`); an exponent may
//!   have no digits (`1e` is 1).
//! * Size prefixes add up: `h` counts -1 and `l` +1 for the size (`h` once
//!   is `short`, any other non-zero count makes floats `double`), `h` -1
//!   and `l`/`w` +1 for character width; `ll` and `I64` make integers 64
//!   bits, `I32` 32; `L` is `l` for numbers only; `F` and `N` are ignored.
//!   `%D`, `%O` and `%U` are `%ld`, `%lo` and `%lu`.
//! * A `%[` set without its `]` runs to the end of the format; a `]` right
//!   after the `[` can start a range (`%[]-a]` is `]` to `a`).

use crate::fmt::{ArgList, Convert, Unit};
use crate::num::{KEEP, binary_to_f32, binary_to_f64, decimal_to_f32, decimal_to_f64};

/// Where the input comes from.
pub trait Input {
    /// The next unit, or None at the end of the input (or on a read error).
    fn get(&mut self) -> Option<u32>;
    /// Gives back `c`, the unit [`Input::get`] returned last.
    fn unget(&mut self, c: u32);
}

/// A string as input: `len` units, or fewer when `nul_ends` and a NUL
/// comes first (msvcrt's `_snscanf` reads NULs as characters).
pub struct StrInput<C> {
    pub p: *const C,
    pub len: usize,
    pub at: usize,
    pub nul_ends: bool,
}

impl<C: Unit> Input for StrInput<C> {
    fn get(&mut self) -> Option<u32> {
        if self.at >= self.len {
            return None;
        }
        // SAFETY: the creator vouches for `len` units or a NUL before them.
        let c = unsafe { self.p.add(self.at).read() }.get();
        if c == 0 && self.nul_ends {
            return None;
        }
        self.at += 1;
        Some(c)
    }
    fn unget(&mut self, _c: u32) {
        self.at -= 1;
    }
}

/// Which runtime to imitate and its options.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Classic `msvcrt.dll` behaviour (else UCRT).
    pub msvcrt: bool,
    /// The `_s` functions: `%c`, `%s` and `%[` take the buffer size (in
    /// characters) after the pointer.
    pub secure: bool,
    /// In the wide functions, `%c`, `%s` and `%[` store wide characters
    /// (Microsoft's legacy meaning; UCRT option 0x2); otherwise they store
    /// narrow ones, as ISO C says.
    pub legacy_wide: bool,
    /// UCRT option 0x4 (msvcrt compatibility): a `%c` cut short by the end
    /// of the input still counts.
    pub compat: bool,
    /// The locale's decimal point.
    pub decimal_point: u8,
}

impl Options {
    pub const MSVCRT: Options = Options { msvcrt: true, secure: false, legacy_wide: true, compat: true, decimal_point: b'.' };
    pub const UCRT: Options = Options { msvcrt: false, secure: false, legacy_wide: false, compat: false, decimal_point: b'.' };

    /// UCRT options from the `__stdio_common_v*scanf` option bits.
    pub fn ucrt(bits: u64) -> Options {
        Options { secure: bits & 1 != 0, legacy_wide: bits & 2 != 0, compat: bits & 4 != 0, ..Options::UCRT }
    }
}

/// An error that ended the scan, beyond a mismatch or the end of the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A `_s` buffer was too small for the field (the runtimes set ENOMEM).
    BufferTooSmall,
}

/// The result: what the C function returns, an error if one ended the
/// scan, whether an integer was clamped (the UCRT then sets ERANGE) and
/// whether a character had no narrow form (EILSEQ; the scan goes on).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub value: i32,
    pub error: Option<Error>,
    pub range: bool,
    pub ilseq: bool,
}

pub const EOF: i32 = -1;

/// What the engine needs from the locale.
pub trait Locale: Convert {
    /// `isspace` (narrow) or `iswspace` (wide) of a unit.
    fn is_space(&self, c: u32) -> bool;
    /// True for the "C" locale, whose conversion of a wide character
    /// without a narrow form clears bytes (a locale's writes `?`).
    fn is_c(&self) -> bool {
        false
    }
}

/// The "C" locale.
pub struct CLocale;

impl Convert for CLocale {
    fn wide_to_narrow(&self, c: u16, out: &mut [u8; 8]) -> Option<usize> {
        crate::fmt::CLocale.wide_to_narrow(c, out)
    }
    fn narrow_to_wide(&self, bytes: &[u8]) -> Option<(usize, u16)> {
        crate::fmt::CLocale.narrow_to_wide(bytes)
    }
}

impl Locale for CLocale {
    fn is_space(&self, c: u32) -> bool {
        c == 0x20 || (0x09..=0x0D).contains(&c)
    }
    fn is_c(&self) -> bool {
        true
    }
}

/// A locale for the wide functions, which classify by Unicode (msvcrt's
/// `iswspace` leaves out U+0085).
pub struct WideSpace<'a> {
    pub loc: &'a dyn Locale,
    pub msvcrt: bool,
}

impl Convert for WideSpace<'_> {
    fn wide_to_narrow(&self, c: u16, out: &mut [u8; 8]) -> Option<usize> {
        self.loc.wide_to_narrow(c, out)
    }
    fn narrow_to_wide(&self, bytes: &[u8]) -> Option<(usize, u16)> {
        self.loc.narrow_to_wide(bytes)
    }
}

impl Locale for WideSpace<'_> {
    fn is_space(&self, c: u32) -> bool {
        if self.msvcrt && c == 0x85 {
            return false;
        }
        u16::try_from(c).is_ok_and(|c| crate::nls::ctype1(c) & crate::nls::C1_SPACE != 0)
    }
    fn is_c(&self) -> bool {
        self.loc.is_c()
    }
}

/// The input, with a count of units taken (for `%n`) and whether its end
/// was seen.
struct Reader<'a> {
    inp: &'a mut dyn Input,
    used: usize,
    eof: bool,
}

impl Reader<'_> {
    fn get(&mut self) -> Option<u32> {
        let c = self.inp.get();
        match c {
            Some(_) => self.used += 1,
            None => self.eof = true,
        }
        c
    }
    fn unget(&mut self, c: u32) {
        self.used -= 1;
        self.inp.unget(c);
    }
    /// Skips white space; false at the end of the input.
    fn skip_space(&mut self, loc: &dyn Locale) -> bool {
        loop {
            match self.get() {
                Some(c) if loc.is_space(c) => {}
                Some(c) => {
                    self.unget(c);
                    return true;
                }
                None => return false,
            }
        }
    }
}

/// The input of one conversion: at most `left` units; `cur` is the unit
/// read but not yet taken. With `peek`, the unit after the last one the
/// width allows is still read (and given back): the runtimes do that, and
/// it shows when the input ends there (a failure then returns EOF).
struct Field<'r, 'a> {
    r: &'r mut Reader<'a>,
    left: usize,
    cur: Option<u32>,
    peek: bool,
}

impl<'r, 'a> Field<'r, 'a> {
    fn new(r: &'r mut Reader<'a>, width: usize, peek: bool) -> Self {
        let cur = if width > 0 { r.get() } else { None };
        Field { r, left: width, cur, peek }
    }
    /// Takes the current unit and reads the next (none once the width is
    /// used up).
    fn take(&mut self) {
        self.left -= 1;
        self.cur = if self.left > 0 { self.r.get() } else { None };
        if self.left == 0 && self.peek {
            self.look();
        }
    }
    /// Reads the next unit and gives it back.
    fn look(&mut self) -> Option<u32> {
        let c = self.r.get();
        if let Some(c) = c {
            self.r.unget(c);
        }
        c
    }
    fn is(&self, b: u8) -> bool {
        self.cur == Some(u32::from(b))
    }
    fn is_lower(&self, b: u8) -> bool {
        self.cur.is_some_and(|c| c | 0x20 == u32::from(b))
    }
    /// Takes the letters of `word` (lower case ASCII), ignoring case.
    fn take_word(&mut self, word: &[u8]) -> bool {
        for &b in word {
            if !self.is_lower(b) {
                return false;
            }
            self.take();
        }
        true
    }
    /// Gives back the unit looked at and not taken.
    fn end(self) {
        if let Some(c) = self.cur {
            self.r.unget(c);
        }
    }
}

/// A size prefix as the UCRT reads it (one at most).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Len {
    None,
    Hh,
    H,
    L,
    Ll,
    BigL,
    /// `j`, `z`, `t`.
    Jzt,
    /// `I` alone: pointer size.
    I,
    I32,
    I64,
    W,
}

/// The size prefixes of one conversion.
#[derive(Clone, Copy)]
struct Prefix {
    /// The UCRT's reading.
    len: Len,
    /// msvcrt: `l`/`L` minus `h`.
    long: i32,
    /// msvcrt: `l`/`w` minus `h`.
    wide: i32,
    /// msvcrt: `ll`, `I64` or `I`.
    int64: bool,
}

/// Reads unit `i` of a NUL-terminated format.
///
/// # Safety
/// `p` must be readable up to its terminator and `i` not past it.
unsafe fn at<C: Unit>(p: *const C, i: usize) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { p.add(i).read().get() }
}

fn digit(c: Option<u32>, base: u32) -> Option<u32> {
    let c = c?;
    let d = match c {
        0x30..=0x39 => c - 0x30,
        0x41..=0x5A => c - 0x41 + 10,
        0x61..=0x7A => c - 0x61 + 10,
        _ => return None,
    };
    (d < base).then_some(d)
}

fn is_int_conversion(c: u32) -> bool {
    u8::try_from(c).is_ok_and(|c| b"diouxX".contains(&c))
}

/// The state of one call.
struct Scan<'a, 'r> {
    r: &'r mut Reader<'a>,
    args: &'r mut dyn ArgList,
    opt: &'r Options,
    loc: &'r dyn Locale,
    wide: bool,
    /// Items assigned.
    count: i32,
    /// Some conversion read a field (assigned or not).
    converted: bool,
    range: bool,
    ilseq: bool,
}

/// What a directive did.
enum Step {
    Go,
    /// A mismatch, a bad field or a bad format: the scan ends.
    Stop,
    Fail(Error),
}

/// Scans `input` by `fmt`, storing through the pointers in `args`.
///
/// # Safety
/// `fmt` must be a NUL-terminated string; the arguments must match it (the
/// pointers are written through, with the sizes the format names).
pub unsafe fn scan<C: Unit>(input: &mut dyn Input, fmt: *const C, args: &mut dyn ArgList, opt: &Options, loc: &dyn Locale) -> Outcome {
    let mut r = Reader { inp: input, used: 0, eof: false };
    let mut s = Scan { r: &mut r, args, opt, loc, wide: C::WIDE, count: 0, converted: false, range: false, ilseq: false };
    // SAFETY: forwarded caller contract.
    let step = unsafe { s.run(fmt) };
    s.finish(step)
}

impl Scan<'_, '_> {
    fn finish(&self, step: Step) -> Outcome {
        let ended = match step {
            Step::Go => false,
            Step::Fail(Error::BufferTooSmall) if self.opt.msvcrt => false,
            _ if self.opt.msvcrt => !self.wide && !self.converted && self.r.eof,
            _ => self.r.eof,
        };
        let value = if ended && self.count == 0 { EOF } else { self.count };
        let error = match step {
            Step::Fail(e) => Some(e),
            _ => None,
        };
        Outcome { value, error, range: self.range, ilseq: self.ilseq }
    }

    /// # Safety
    /// As for [`scan`].
    unsafe fn run<C: Unit>(&mut self, fmt: *const C) -> Step {
        let mut i = 0usize;
        // SAFETY (every `at`): each read is of a unit after one that was not
        // the terminator.
        loop {
            let c = unsafe { at(fmt, i) };
            if c == 0 {
                return Step::Go;
            }
            // msvcrt: once the input has ended, only a `%n` is carried out.
            if self.opt.msvcrt && self.r.eof && !(c == u32::from(b'%') && unsafe { at(fmt, i + 1) } == u32::from(b'n')) {
                return Step::Stop;
            }
            if self.loc.is_space(c) {
                while self.loc.is_space(unsafe { at(fmt, i) }) {
                    i += 1;
                }
                self.r.skip_space(self.loc);
                continue;
            }
            i += 1;
            let step = if c != u32::from(b'%') {
                self.literal(c)
            } else {
                // SAFETY: forwarded.
                unsafe { self.conversion(fmt, &mut i) }
            };
            if !matches!(step, Step::Go) {
                return step;
            }
        }
    }

    fn literal(&mut self, c: u32) -> Step {
        match self.r.get() {
            Some(x) if x == c => Step::Go,
            Some(x) => {
                self.r.unget(x);
                Step::Stop
            }
            None => Step::Stop,
        }
    }

    /// One `%` directive; `*i` is just past the `%`.
    ///
    /// # Safety
    /// As for [`scan`].
    unsafe fn conversion<C: Unit>(&mut self, fmt: *const C, i: &mut usize) -> Step {
        let ch = |b: u8| u32::from(b);
        // SAFETY (every `at`): as in `run`.
        let mut suppress = false;
        if unsafe { at(fmt, *i) } == ch(b'*') {
            suppress = true;
            *i += 1;
        }
        let mut width: Option<usize> = None;
        while let Some(d) = digit(Some(unsafe { at(fmt, *i) }), 10) {
            width = Some(width.unwrap_or(0).saturating_mul(10).saturating_add(d as usize));
            *i += 1;
        }
        if width == Some(0) {
            return Step::Stop;
        }
        let pre = unsafe { self.prefix(fmt, i) };
        let k = unsafe { at(fmt, *i) };
        let Some(mut k) = u8::try_from(k).ok().filter(|&k| k != 0 && k.is_ascii()) else {
            return Step::Stop;
        };
        *i += 1;
        let ms = self.opt.msvcrt;
        // msvcrt's `%D`, `%O`, `%U`: long, which is `int`'s size.
        if ms && matches!(k, b'D' | b'O' | b'U') {
            k = k.to_ascii_lowercase();
        }
        if !ms && !ucrt_allows(pre.len, k) {
            return Step::Stop;
        }
        let w = width.unwrap_or(usize::MAX);
        match k {
            b'%' => self.literal(ch(b'%')),
            b'n' => {
                // For msvcrt's EOF result `%n` counts as a conversion.
                self.converted |= ms;
                if !suppress {
                    let p = self.args.next();
                    let bytes = self.int_bytes(&pre);
                    store(p, self.r.used as u64, bytes);
                }
                Step::Go
            }
            b'c' | b'C' => {
                let dest = self.char_dest(k, &pre);
                let buf = self.buffer(suppress);
                self.chars(buf, width.unwrap_or(1), dest, suppress, |_| true, false)
            }
            b's' | b'S' => {
                let more = self.r.skip_space(self.loc);
                let dest = self.char_dest(k, &pre);
                let buf = self.buffer(suppress);
                // The UCRT refuses a size of 0 even at the end of the input.
                if !more && (ms || buf.1 != 0) {
                    return Step::Stop;
                }
                let loc = self.loc;
                self.chars(buf, w, dest, suppress, |c| !loc.is_space(c), true)
            }
            b'[' => {
                let Some(set) = (unsafe { ScanSet::parse(fmt, i, ms) }) else {
                    return Step::Stop;
                };
                let dest = self.char_dest(b'c', &pre);
                let buf = self.buffer(suppress);
                // SAFETY: the set's format units stay readable.
                self.chars(buf, w, dest, suppress, |c| unsafe { set.contains(c) }, true)
            }
            b'd' | b'i' | b'u' | b'o' | b'x' | b'X' | b'p' | b'I' => {
                if !self.r.skip_space(self.loc) {
                    return Step::Stop;
                }
                let base = match k {
                    b'd' | b'u' => 10,
                    b'i' | b'I' => 0,
                    b'o' => 8,
                    _ => 16,
                };
                let bytes = if k == b'p' { 8 } else { self.int_bytes(&pre) };
                let signed = matches!(k, b'd' | b'i' | b'I');
                self.integer(w, base, bytes, signed, k == b'p' && ms, suppress)
            }
            b'e' | b'f' | b'g' | b'E' | b'G' | b'a' | b'A' | b'F' if !ms || matches!(k, b'e' | b'f' | b'g' | b'E' | b'G') => {
                if !self.r.skip_space(self.loc) {
                    return Step::Stop;
                }
                let double = if ms { pre.long != 0 } else { matches!(pre.len, Len::L | Len::BigL) };
                self.float(w, double, suppress)
            }
            _ => Step::Stop,
        }
    }

    /// Reads the size prefixes at `fmt[*i]`: the UCRT takes at most one,
    /// msvcrt any number.
    ///
    /// # Safety
    /// `fmt[*i]` must be readable (at or before the terminator).
    unsafe fn prefix<C: Unit>(&self, fmt: *const C, i: &mut usize) -> Prefix {
        let ch = |b: u8| u32::from(b);
        let mut p = Prefix { len: Len::None, long: 0, wide: 0, int64: false };
        loop {
            // SAFETY: the caller's contract; later units are read only after
            // units that matched non-zero characters.
            let next = |k: usize| unsafe { at(fmt, *i + k) };
            let c = u8::try_from(next(0)).unwrap_or(0);
            if self.opt.msvcrt {
                match c {
                    b'F' | b'N' => {}
                    b'h' => {
                        p.long -= 1;
                        p.wide -= 1;
                    }
                    b'l' if next(1) == ch(b'l') => {
                        p.int64 = true;
                        *i += 1;
                    }
                    b'l' => {
                        p.long += 1;
                        p.wide += 1;
                    }
                    b'L' => p.long += 1,
                    b'w' => p.wide += 1,
                    b'j' | b'z' | b't' => p.int64 = true,
                    b'I' if next(1) == ch(b'6') && next(2) == ch(b'4') => {
                        p.int64 = true;
                        *i += 2;
                    }
                    b'I' if next(1) == ch(b'3') && next(2) == ch(b'2') => *i += 2,
                    // `I` before anything else is itself the conversion.
                    b'I' if is_int_conversion(next(1)) => p.int64 = true,
                    b'I' => {
                        p.int64 = true;
                        return p;
                    }
                    _ => return p,
                }
                *i += 1;
                continue;
            }
            let (len, n) = match c {
                b'h' if next(1) == ch(b'h') => (Len::Hh, 2),
                b'h' => (Len::H, 1),
                b'l' if next(1) == ch(b'l') => (Len::Ll, 2),
                b'l' => (Len::L, 1),
                b'L' => (Len::BigL, 1),
                b'j' | b'z' | b't' => (Len::Jzt, 1),
                b'w' => (Len::W, 1),
                b'I' if next(1) == ch(b'6') && next(2) == ch(b'4') => (Len::I64, 3),
                b'I' if next(1) == ch(b'3') && next(2) == ch(b'2') => (Len::I32, 3),
                b'I' if is_int_conversion(next(1)) => (Len::I, 1),
                _ => (Len::None, 0),
            };
            p.len = len;
            *i += n;
            return p;
        }
    }

    /// The size of an integer destination in bytes.
    fn int_bytes(&self, p: &Prefix) -> u8 {
        if self.opt.msvcrt {
            return if p.int64 {
                8
            } else if p.long == -1 {
                2
            } else {
                4
            };
        }
        match p.len {
            Len::Hh => 1,
            Len::H => 2,
            Len::Ll | Len::Jzt | Len::I | Len::I64 => 8,
            _ => 4,
        }
    }

    /// Whether `%c`, `%s` or `%[` (`k` is `c`, `C`, `s` or `S`) stores
    /// wide characters.
    fn char_dest(&self, k: u8, p: &Prefix) -> bool {
        let upper = k.is_ascii_uppercase();
        if self.opt.msvcrt {
            return match p.wide {
                1.. => true,
                ..0 => false,
                0 => self.wide != upper,
            };
        }
        match p.len {
            Len::H => false,
            Len::L | Len::Ll | Len::BigL | Len::W => true,
            _ if self.wide && !self.opt.legacy_wide => false,
            _ => self.wide != upper,
        }
    }

    /// `%d` and the other integers: `bytes` is the destination's size;
    /// `no_prefix` refuses `0x` (msvcrt's `%p`).
    fn integer(&mut self, width: usize, base: u32, bytes: u8, signed: bool, no_prefix: bool, suppress: bool) -> Step {
        let ms = self.opt.msvcrt;
        let mut base = base;
        let mut f = Field::new(self.r, width, !ms);
        let mut neg = false;
        if f.is(b'-') || f.is(b'+') {
            neg = f.is(b'-');
            f.take();
        }
        let mut seen = false;
        if (base == 0 || base == 16) && f.is(b'0') {
            f.take();
            seen = true;
            if ms && f.left == 0 && !no_prefix {
                // msvcrt looks at the unit after the 0 even past the
                // width; an `x` there is taken, and the field fails.
                if f.look().is_some_and(|c| c | 0x20 == u32::from(b'x')) {
                    f.r.get();
                    f.look();
                    return Step::Stop;
                }
            } else if f.is_lower(b'x') && !no_prefix {
                f.take();
                if ms && f.left == 0 {
                    f.look();
                }
                base = 16;
                seen = false;
            } else if base == 0 {
                base = 8;
            }
        } else if base == 0 {
            base = 10;
        }
        let mut v: u64 = 0;
        let mut over = false;
        while let Some(d) = digit(f.cur, base) {
            match v.checked_mul(u64::from(base)).and_then(|x| x.checked_add(u64::from(d))) {
                Some(x) => v = x,
                None => {
                    over = true;
                    v = v.wrapping_mul(u64::from(base)).wrapping_add(u64::from(d));
                }
            }
            seen = true;
            f.take();
        }
        f.end();
        if !seen {
            return Step::Stop;
        }
        self.converted = true;
        let value = if ms {
            if neg { v.wrapping_neg() } else { v }
        } else if signed {
            // strtoll's clamping.
            let max = i64::MAX as u64 + u64::from(neg);
            if over || v > max {
                self.range = true;
                if neg { i64::MIN as u64 } else { i64::MAX as u64 }
            } else if neg {
                v.wrapping_neg()
            } else {
                v
            }
        } else if over {
            // strtoull's: the maximum, not negated.
            self.range = true;
            u64::MAX
        } else if neg {
            v.wrapping_neg()
        } else {
            v
        };
        if !suppress {
            let p = self.args.next();
            store(p, value, bytes);
            self.count += 1;
        }
        Step::Go
    }

    fn float(&mut self, width: usize, double: bool, suppress: bool) -> Step {
        let opt = *self.opt;
        let mut f = Field::new(self.r, width, true);
        let mut neg = false;
        if f.is(b'-') || f.is(b'+') {
            neg = f.is(b'-');
            f.take();
        }
        let mut t = FloatText::new();
        // A special value: (double bits, float bits), the sign applied.
        let mut special: Option<(u64, u32)> = None;
        let ucrt = !opt.msvcrt;
        if ucrt && f.is_lower(b'i') {
            if !f.take_word(b"inf") || (f.is_lower(b'i') && !f.take_word(b"inity")) {
                f.end();
                return Step::Stop;
            }
            special = Some((0x7FF0_0000_0000_0000, 0x7F80_0000));
        } else if ucrt && f.is_lower(b'n') {
            if !f.take_word(b"nan") {
                f.end();
                return Step::Stop;
            }
            let mut bits = (0x7FFF_FFFF_FFFF_FFFF, 0x7FFF_FFFF);
            if f.is(b'(') {
                f.take();
                let mut word = [0u8; 5];
                let mut n = 0usize;
                while let Some(c) = f.cur.filter(|&c| digit(Some(c), 36).is_some() || c == 0x5F) {
                    if n < word.len() {
                        word[n] = (c as u8).to_ascii_lowercase();
                    }
                    n += 1;
                    f.take();
                }
                if !f.is(b')') {
                    f.end();
                    return Step::Stop;
                }
                f.take();
                match &word[..n.min(5)] {
                    b"ind" if n == 3 => {
                        // Negative whatever the sign.
                        neg = false;
                        bits = (0xFFF8_0000_0000_0000, 0xFFC0_0000);
                    }
                    b"snan" if n == 4 => bits = (0x7FF0_0000_0000_0001, 0x7F80_0001),
                    _ => {}
                }
            }
            special = Some(bits);
        } else {
            let mut hex = false;
            if ucrt && f.is(b'0') {
                f.take();
                t.digit(0, false);
                if f.is_lower(b'x') {
                    f.take();
                    hex = true;
                    t = FloatText::new();
                    t.hex = true;
                }
            }
            let base = if hex { 16 } else { 10 };
            while let Some(d) = digit(f.cur, base) {
                t.digit(d, hex);
                f.take();
            }
            if f.is(opt.decimal_point) {
                f.take();
                t.point = true;
                while let Some(d) = digit(f.cur, base) {
                    t.digit(d, hex);
                    f.take();
                }
            }
            if !t.seen {
                f.end();
                return Step::Stop;
            }
            if (hex && f.is_lower(b'p')) || (!hex && f.is_lower(b'e')) {
                f.take();
                let mut eneg = false;
                if f.is(b'-') || f.is(b'+') {
                    eneg = f.is(b'-');
                    f.take();
                }
                let mut e: i64 = 0;
                let mut any = false;
                while let Some(d) = digit(f.cur, 10) {
                    e = (e * 10 + i64::from(d)).min(1_000_000_000);
                    any = true;
                    f.take();
                }
                if !any && ucrt {
                    f.end();
                    return Step::Stop;
                }
                t.exp += if eneg { -e } else { e };
            }
        }
        f.end();
        self.converted = true;
        if suppress {
            return Step::Go;
        }
        let p = self.args.next();
        if double {
            let bits = match special {
                Some((d, _)) => d,
                None => t.to_f64().to_bits(),
            };
            store(p, bits | u64::from(neg) << 63, 8);
        } else {
            let bits = match special {
                Some((_, s)) => s,
                None if opt.msvcrt => ms_to_f32(t.to_f64()).to_bits(),
                None => t.to_f32().to_bits(),
            };
            store(p, u64::from(bits | u32::from(neg) << 31), 4);
        }
        self.count += 1;
        Step::Go
    }

    /// The pointer and `_s` size of a `%c`, `%s` or `%[` destination
    /// (unlimited without a size).
    fn buffer(&mut self, suppress: bool) -> (usize, usize) {
        if suppress {
            return (0, usize::MAX);
        }
        let p = self.args.next() as usize;
        let size = if self.opt.secure { self.args.next() as u32 as usize } else { usize::MAX };
        (p, size)
    }

    /// `%c`, `%s` and `%[`: up to `width` units that `ok` accepts, stored
    /// as narrow or wide characters; `terminate` adds a NUL and requires
    /// at least one unit.
    fn chars(&mut self, (p, size): (usize, usize), width: usize, wide_dest: bool, suppress: bool, ok: impl Fn(u32) -> bool, terminate: bool) -> Step {
        // Characters that fit: the terminator needs room too.
        let room = if terminate { size.saturating_sub(1) } else { size };
        let mut out = Store { p, room, n: 0, wide: wide_dest, suppress };
        if size == 0 && !self.opt.msvcrt {
            // The UCRT refuses a size of 0 before reading the field; with
            // the msvcrt-compatibility option it first reads a character
            // and empties the buffer.
            let compat = self.opt.compat;
            if compat && !self.r.eof {
                self.r.get();
            }
            // Whether the input has ended still decides between EOF and 0.
            if !self.r.eof {
                if let Some(c) = self.r.get() {
                    self.r.unget(c);
                }
            }
            return if compat { out.fail(Error::BufferTooSmall) } else { Step::Fail(Error::BufferTooSmall) };
        }
        let src_wide = self.wide;
        let sign_extend = !self.opt.msvcrt;
        let loc = self.loc;
        let mark = if !loc.is_c() {
            Mark::Default
        } else if self.opt.msvcrt && self.opt.secure {
            Mark::Zero(1)
        } else {
            Mark::Zero(5)
        };
        let mut f = Field::new(self.r, width, !self.opt.msvcrt);
        if size == 0 && f.cur.is_some() {
            // msvcrt refuses a size of 0 once the field has a character,
            // whatever it is.
            f.end();
            return out.fail(Error::BufferTooSmall);
        }
        let mut taken = 0usize;
        let mut pending: [u8; 4] = [0; 4];
        let mut np = 0usize;
        while let Some(c) = f.cur {
            if !ok(c) {
                break;
            }
            f.take();
            taken += 1;
            let r = if src_wide == wide_dest {
                out.put(c as u16)
            } else if src_wide {
                // Wide input to narrow storage. A character with no narrow
                // form stores nothing and the field goes on.
                let mut b = [0u8; 8];
                match loc.wide_to_narrow(c as u16, &mut b) {
                    Some(n) => b[..n].iter().try_for_each(|&x| out.put(u16::from(x))),
                    None if suppress => Ok(()),
                    None => {
                        self.ilseq = true;
                        out.mark(mark)
                    }
                }
            } else if sign_extend {
                out.put(c as u8 as i8 as u16)
            } else {
                // Narrow input to wide storage: a character may take
                // several bytes.
                pending[np] = c as u8;
                np += 1;
                match loc.narrow_to_wide(&pending[..np]) {
                    Some((_, w)) => {
                        np = 0;
                        out.put(w)
                    }
                    None if np < pending.len() => Ok(()),
                    None => {
                        np = 0;
                        self.ilseq = true;
                        Ok(())
                    }
                }
            };
            if let Err(e) = r {
                f.end();
                return out.fail(e);
            }
        }
        let short = taken < width && f.cur.is_none();
        f.end();
        // msvcrt's field of wide characters stored narrow fails unless it
        // stored a byte.
        let empty = if self.opt.msvcrt && src_wide && !wide_dest && !suppress { out.n == 0 } else { taken == 0 };
        if empty {
            return Step::Stop;
        }
        if terminate {
            out.room += 1;
            if let Err(e) = out.put(0) {
                return out.fail(e);
            }
        } else if short && !self.opt.msvcrt && !self.opt.compat {
            // The UCRT's `%c` needs all its characters.
            return Step::Stop;
        }
        self.converted = true;
        if !suppress {
            self.count += 1;
        }
        Step::Go
    }
}

/// msvcrt's `%f`: the double rounded to the nearest float, a tie toward
/// zero (FLT_MAX + 2^103 stays FLT_MAX).
fn ms_to_f32(d: f64) -> f32 {
    let v = d as f32;
    if v.is_nan() || f64::from(v) == d || f64::from(v).abs() < d.abs() {
        return v;
    }
    // Rounded away from zero: was it a tie?
    let (toward, away) = if v.is_infinite() {
        (f32::MAX.copysign(v), f64::from(f32::MAX) * 2.0 - f64::from(f32::MAX.next_down()))
    } else {
        (f32::from_bits(v.to_bits() - 1), f64::from(v).abs())
    };
    if d.abs() - f64::from(toward).abs() == away - d.abs() { toward } else { v }
}

/// Stores the low `bytes` bytes of `v` at `p`.
fn store(p: u64, v: u64, bytes: u8) {
    let p = p as usize;
    // SAFETY: the caller of `scan` passed a pointer of the size the format
    // names.
    unsafe {
        match bytes {
            1 => (p as *mut u8).write_unaligned(v as u8),
            2 => (p as *mut u16).write_unaligned(v as u16),
            4 => (p as *mut u32).write_unaligned(v as u32),
            _ => (p as *mut u64).write_unaligned(v),
        }
    }
}

/// Whether the UCRT accepts size prefix `len` with conversion `k`.
fn ucrt_allows(len: Len, k: u8) -> bool {
    match k {
        b'p' | b'%' => true,
        b'e' | b'f' | b'g' | b'a' | b'E' | b'F' | b'G' | b'A' => matches!(len, Len::None | Len::L | Len::BigL | Len::W),
        b'c' | b'C' | b's' | b'S' => matches!(len, Len::None | Len::H | Len::L | Len::Ll | Len::BigL | Len::W),
        b'[' => matches!(len, Len::None | Len::L | Len::W),
        _ => len != Len::BigL,
    }
}

/// What the conversion leaves where a wide character without a narrow
/// form would have gone.
#[derive(Clone, Copy)]
enum Mark {
    /// The C locale's `wctomb_s` clears the bytes it is given: up to this
    /// many, within the buffer.
    Zero(usize),
    /// A locale's writes the code page's default character.
    Default,
}

/// Characters stored for `%c`, `%s` and `%[`.
struct Store {
    p: usize,
    /// How many more characters fit (the `_s` size; else unlimited).
    room: usize,
    n: usize,
    wide: bool,
    suppress: bool,
}

impl Store {
    fn put(&mut self, c: u16) -> Result<(), Error> {
        if self.suppress {
            return Ok(());
        }
        if self.n >= self.room {
            return Err(Error::BufferTooSmall);
        }
        // SAFETY: the caller's buffer holds the `_s` size (without one, the
        // caller vouches for the input's length).
        unsafe {
            if self.wide {
                (self.p as *mut u16).add(self.n).write_unaligned(c);
            } else {
                (self.p as *mut u8).add(self.n).write(c as u8);
            }
        }
        self.n += 1;
        Ok(())
    }

    /// A wide character without a narrow form: nothing is stored, but it
    /// needs room, and the conversion leaves `m` where it would have gone.
    fn mark(&mut self, m: Mark) -> Result<(), Error> {
        if self.suppress || self.wide {
            return Ok(());
        }
        if self.n >= self.room {
            return Err(Error::BufferTooSmall);
        }
        // SAFETY: inside the caller's buffer (see `put`).
        unsafe {
            let p = (self.p as *mut u8).add(self.n);
            match m {
                Mark::Zero(k) => core::ptr::write_bytes(p, 0, k.min(self.room - self.n)),
                Mark::Default => p.write(b'?'),
            }
        }
        Ok(())
    }

    /// Ends the field with an error; a buffer too small is emptied.
    fn fail(&mut self, e: Error) -> Step {
        if e == Error::BufferTooSmall && !self.suppress {
            self.n = 0;
            self.room = 1;
            let _ = self.put(0);
        }
        Step::Fail(e)
    }
}

/// The digits of a float being read.
struct FloatText {
    digits: [u8; KEEP],
    n: usize,
    sticky: bool,
    /// Decimal (or, for hex, binary) exponent adjustment.
    exp: i64,
    point: bool,
    seen: bool,
    hex: bool,
    /// Hexadecimal mantissa.
    m: u64,
}

impl FloatText {
    fn new() -> Self {
        FloatText { digits: [0; KEEP], n: 0, sticky: false, exp: 0, point: false, seen: false, hex: false, m: 0 }
    }

    fn digit(&mut self, d: u32, hex: bool) {
        self.seen = true;
        if hex {
            if self.m >> 60 == 0 {
                self.m = self.m << 4 | u64::from(d);
                if self.point {
                    self.exp -= 4;
                }
            } else {
                self.sticky |= d != 0;
                if !self.point {
                    self.exp += 4;
                }
            }
            return;
        }
        if self.n == 0 && d == 0 {
            if self.point {
                self.exp -= 1;
            }
        } else if self.n < KEEP {
            self.digits[self.n] = d as u8;
            self.n += 1;
            if self.point {
                self.exp -= 1;
            }
        } else {
            self.sticky |= d != 0;
            if !self.point {
                self.exp += 1;
            }
        }
    }

    fn to_f64(&self) -> f64 {
        if self.hex { binary_to_f64(self.m, self.exp, self.sticky).0 } else { decimal_to_f64(&self.digits[..self.n], self.exp, self.sticky).0 }
    }

    fn to_f32(&self) -> f32 {
        if self.hex { binary_to_f32(self.m, self.exp, self.sticky).0 } else { decimal_to_f32(&self.digits[..self.n], self.exp, self.sticky).0 }
    }
}

/// A `%[...]` set, read from the format.
struct ScanSet<C> {
    fmt: *const C,
    /// The units between `[` (after `^`) and the closing `]`.
    start: usize,
    end: usize,
    negate: bool,
    /// The UCRT: the set began with a `]` (not part of `start..end`).
    close: bool,
}

impl<C: Unit> ScanSet<C> {
    /// Parses the set starting at `fmt[*i]` (just after `[`). Without a
    /// closing `]` the UCRT refuses it (None) and msvcrt takes the rest of
    /// the format.
    ///
    /// # Safety
    /// `fmt` is NUL-terminated and `*i` not past the terminator.
    unsafe fn parse(fmt: *const C, i: &mut usize, msvcrt: bool) -> Option<Self> {
        // SAFETY: each read follows a non-terminator unit.
        let mut k = *i;
        let negate = unsafe { at(fmt, k) } == u32::from(b'^');
        if negate {
            k += 1;
        }
        let mut start = k;
        // A `]` right at the start belongs to the set; in the UCRT it
        // starts no range.
        let mut close = false;
        if unsafe { at(fmt, k) } == u32::from(b']') {
            k += 1;
            if !msvcrt {
                close = true;
                start = k;
            }
        }
        loop {
            match unsafe { at(fmt, k) } {
                0 if msvcrt => {
                    *i = k;
                    return Some(ScanSet { fmt, start, end: k, negate, close });
                }
                0 => return None,
                0x5D => break,
                _ => k += 1,
            }
        }
        *i = k + 1;
        Some(ScanSet { fmt, start, end: k, negate, close })
    }

    /// # Safety
    /// The format must still be readable.
    unsafe fn contains(&self, c: u32) -> bool {
        let mut k = self.start;
        let mut found = self.close && c == u32::from(b']');
        // SAFETY: indices inside the set, which lies before the format's
        // terminator.
        let get = |k: usize| unsafe { at(self.fmt, k) };
        while k < self.end {
            let a = get(k);
            if k + 2 < self.end && get(k + 1) == u32::from(b'-') {
                let b = get(k + 2);
                let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                if (lo..=hi).contains(&c) {
                    found = true;
                }
                k += 3;
            } else {
                if a == c {
                    found = true;
                }
                k += 1;
            }
        }
        found != self.negate
    }
}

#[cfg(test)]
mod tests;
