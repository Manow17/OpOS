//! `printf` formats that are read before they are used: the `_s` functions
//! refuse those with a conversion that does not exist, and the `_p`
//! functions let conversions name their arguments (`%2$s %1$d`).
//!
//! Measured on Windows' ucrtbase.dll: a conversion must be complete
//! (`%5%` and a `%` at the end are errors), and `L` before an integer
//! conversion and `w` before a number are errors too, while other sizes
//! that make no sense (`%hf`, `%I64c`) pass. With positions, either all
//! arguments have one or none; the positions must be 1 to at most 100
//! without a gap, and conversions that share one must agree on its type
//! (`%1$d%1$x`, but not `%1$d%1$hd`).

use crate::locale::LocaleT;
use crate::misc::invalid;
use crate::print::{to_buffer, to_stream, ucrt_mode};
use crate::state::EINVAL;
use crate::stdio::File;
use crate::widestream::to_stream_wide;
use alloc::vec::Vec;
use opos_rtl::fmt::{Options, Unit};

/// The highest position.
const POSITIONS: usize = 100;

/// The type of argument a conversion takes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Int8,
    Int16,
    Int32,
    Int64,
    Double,
    Pointer,
    Count,
    Counted,
    Char { wide: bool },
    Text { wide: bool },
}

impl Kind {
    /// The argument of conversion `conversion` with size prefix `size`;
    /// `wide` says what `%s` takes without one. None if there is no such
    /// conversion.
    fn of(size: &[u8], conversion: u8, wide: bool) -> Option<Kind> {
        let character = |plain: bool| match size {
            b"l" | b"w" => true,
            b"h" => false,
            _ => plain,
        };
        match conversion {
            b'c' => Some(Kind::Char { wide: character(wide) }),
            b'C' => Some(Kind::Char { wide: character(!wide) }),
            b's' => Some(Kind::Text { wide: character(wide) }),
            b'S' => Some(Kind::Text { wide: character(!wide) }),
            _ if size == b"w" => None,
            b'd' | b'i' | b'o' | b'u' | b'x' | b'X' => match size {
                b"hh" => Some(Kind::Int8),
                b"h" => Some(Kind::Int16),
                b"" | b"l" | b"I32" => Some(Kind::Int32),
                b"L" => None,
                _ => Some(Kind::Int64),
            },
            b'a' | b'A' | b'e' | b'E' | b'f' | b'F' | b'g' | b'G' => Some(Kind::Double),
            b'p' => Some(Kind::Pointer),
            b'n' => Some(Kind::Count),
            b'Z' => Some(Kind::Counted),
            _ => None,
        }
    }
}

/// The size prefixes, longer ones before their beginnings.
const SIZES: [&[u8]; 12] = [b"hh", b"h", b"ll", b"l", b"L", b"j", b"z", b"t", b"w", b"I64", b"I32", b"I"];

/// Reads `format`: `emit` gets it without the positions (if they are
/// allowed), `argument` the position and type of each argument in the order
/// they are used. `wide` says what `%s` takes. None if there is a
/// conversion that does not exist.
fn read<C: Unit>(format: &[C], positions: bool, wide: bool, emit: impl FnMut(C), argument: impl FnMut(Option<usize>, Kind)) -> Option<()> {
    Reader { format, at: 0, positions, wide, emit, argument }.run()
}

/// The state of [`read`].
struct Reader<'a, C, E, A> {
    format: &'a [C],
    at: usize,
    positions: bool,
    wide: bool,
    emit: E,
    argument: A,
}

impl<C: Unit, E: FnMut(C), A: FnMut(Option<usize>, Kind)> Reader<'_, C, E, A> {
    /// Unit `ahead` units on, if it is ASCII; 0 otherwise and at the end.
    fn peek(&self, ahead: usize) -> u8 {
        self.format.get(self.at + ahead).and_then(|c| u8::try_from(c.get()).ok()).filter(u8::is_ascii).unwrap_or(0)
    }

    /// Passes the next `n` units on.
    fn pass(&mut self, n: usize) {
        for &c in &self.format[self.at..self.at + n] {
            (self.emit)(c);
        }
        self.at += n;
    }

    fn pass_while(&mut self, wanted: impl Fn(u8) -> bool) {
        while self.peek(0) != 0 && wanted(self.peek(0)) {
            self.pass(1);
        }
    }

    /// Takes a position (`2$`) if one is next.
    fn position(&mut self) -> Option<usize> {
        if !self.positions {
            return None;
        }
        let digits = (0..).take_while(|&i| self.peek(i).is_ascii_digit()).count();
        if digits == 0 || self.peek(digits) != b'$' {
            return None;
        }
        let n = (0..digits).fold(0usize, |n, i| n.saturating_mul(10).saturating_add(usize::from(self.peek(i) - b'0')));
        self.at += digits + 1;
        Some(n)
    }

    /// A width or a precision: a number or an argument.
    fn number(&mut self) {
        if self.peek(0) == b'*' {
            self.pass(1);
            let position = self.position();
            (self.argument)(position, Kind::Int32);
        } else {
            self.pass_while(|c| c.is_ascii_digit());
        }
    }

    /// What follows a `%`. None if it is no conversion.
    fn conversion(&mut self) -> Option<()> {
        if self.peek(0) == b'%' {
            self.pass(1);
            return Some(());
        }
        let position = self.position();
        self.pass_while(|c| b"-+ #0".contains(&c));
        self.number();
        if self.peek(0) == b'.' {
            self.pass(1);
            self.number();
        }
        let size = SIZES.into_iter().find(|size| size.iter().enumerate().all(|(i, &c)| self.peek(i) == c)).unwrap_or(b"");
        self.pass(size.len());
        let kind = Kind::of(size, self.peek(0), self.wide)?;
        self.pass(1);
        (self.argument)(position, kind);
        Some(())
    }

    /// The whole format.
    fn run(mut self) -> Option<()> {
        while let Some(c) = self.format.get(self.at) {
            let percent = c.get() == u32::from(b'%');
            self.pass(1);
            if percent {
                self.conversion()?;
            }
        }
        Some(())
    }
}

/// The units of a NUL-terminated format.
///
/// # Safety
/// `format` is NUL-terminated and outlives the slice.
unsafe fn units<'a, C: Unit>(format: *const C) -> &'a [C] {
    let mut n = 0;
    // SAFETY: the caller's contract.
    unsafe {
        while (*format.add(n)).get() != 0 {
            n += 1;
        }
        core::slice::from_raw_parts(format, n)
    }
}

/// Whether the `_s` functions take `format`.
///
/// # Safety
/// `format` is NUL-terminated.
pub(crate) unsafe fn valid<C: Unit>(format: *const C) -> bool {
    // SAFETY: the caller's contract.
    let format = unsafe { units(format) };
    read(format, false, C::WIDE, |_| {}, |_, _| {}).is_some()
}

/// Which argument (from 0) each use takes. None if the uses do not fit
/// together.
fn order(uses: &[(Option<usize>, Kind)]) -> Option<Vec<usize>> {
    let mut kinds = [None; POSITIONS];
    let mut order = Vec::with_capacity(uses.len());
    for &(position, kind) in uses {
        let index = position?.checked_sub(1)?;
        let known = kinds.get_mut(index)?;
        if known.is_some_and(|k| k != kind) {
            return None;
        }
        *known = Some(kind);
        order.push(index);
    }
    let used = kinds.iter().take_while(|k| k.is_some()).count();
    kinds[used..].iter().all(Option::is_none).then_some(order)
}

/// Calls `print` with `format` and its arguments put into the order the
/// conversions use them. An invalid parameter and -1 for a format that is
/// null or not valid; `reset` is called first for the latter.
///
/// # Safety
/// `format` is null or NUL-terminated and `va` holds its arguments.
unsafe fn positional<C: Unit>(format: *const C, va: *const u64, opt: &Options, reset: impl Fn(), print: impl FnOnce(*const C, *const u64) -> i32) -> i32 {
    if format.is_null() {
        invalid(EINVAL);
        return -1;
    }
    let refuse = || {
        reset();
        invalid(EINVAL);
        -1
    };
    let mut plain = Vec::new();
    let mut uses = Vec::new();
    // SAFETY: the caller's contract.
    let units = unsafe { units(format) };
    let wide = C::WIDE && !opt.iso_wide;
    if read(units, true, wide, |c| plain.push(c), |position, kind| uses.push((position, kind))).is_none() {
        return refuse();
    }
    if uses.iter().all(|(position, _)| position.is_none()) {
        return print(format, va);
    }
    let Some(order) = order(&uses) else {
        return refuse();
    };
    plain.push(C::from_u8(0));
    // SAFETY: every argument up to the highest position is there.
    let arguments: Vec<u64> = order.into_iter().map(|i| unsafe { va.add(i).read_unaligned() }).collect();
    print(plain.as_ptr(), arguments.as_ptr())
}

/// [`positional`] for a buffer of `count` units: a format that is not valid
/// leaves it empty.
///
/// # Safety
/// As [`positional`]; `buf` is null or has room for `count` units.
unsafe fn positional_to_buffer<C: Unit>(options: u64, buf: *mut C, count: usize, format: *const C, locale: *const LocaleT, va: *const u64) -> i32 {
    let opt = Options::ucrt(options);
    let reset = || {
        if !buf.is_null() && count != 0 {
            // SAFETY: the caller's buffer has room for a terminator.
            unsafe { *buf = C::from_u8(0) };
        }
    };
    // SAFETY: the caller's contract.
    unsafe { positional(format, va, &opt, reset, |format, va| to_buffer(buf, count, format, va, &opt, ucrt_mode(options), locale)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vfprintf_p(options: u64, f: *mut File, format: *const u8, locale: *const LocaleT, va: *const u64) -> i32 {
    let opt = Options::ucrt(options);
    // SAFETY: the caller's stream, format and arguments.
    unsafe { positional(format, va, &opt, || {}, |format, va| to_stream(f, format, va, &opt, locale)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vfwprintf_p(options: u64, f: *mut File, format: *const u16, locale: *const LocaleT, va: *const u64) -> i32 {
    let opt = Options::ucrt(options);
    // SAFETY: as above.
    unsafe { positional(format, va, &opt, || {}, |format, va| to_stream_wide(f, format, va, &opt, locale)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vsprintf_p(options: u64, buf: *mut u8, count: usize, format: *const u8, locale: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: the caller's buffer of `count` bytes, format and arguments.
    unsafe { positional_to_buffer(options, buf, count, format, locale, va) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __stdio_common_vswprintf_p(options: u64, buf: *mut u16, count: usize, format: *const u16, locale: *const LocaleT, va: *const u64) -> i32 {
    // SAFETY: as above.
    unsafe { positional_to_buffer(options, buf, count, format, locale, va) }
}
