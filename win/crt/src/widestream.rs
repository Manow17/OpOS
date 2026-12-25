//! Wide characters on streams: `fwprintf` and its kin, `fputwc`, `fputws`,
//! `fgetwc`, `fgetws`, `ungetwc`.
//!
//! Measured on both runtimes: a stream in text mode holds bytes, each the
//! character of the locale's code page (in the C locale the character of
//! the same value); a stream in binary mode holds the UTF-16 units
//! themselves, two bytes each. A character that a text stream cannot show
//! ends `fputwc` and `fputws` with EILSEQ. In formatted output the UCRT
//! puts a `?` for one that comes from an argument and stops at one in the
//! format itself, and msvcrt leaves every such character out, counts it all
//! the same and sets EILSEQ.

use crate::locale::{self, Conv, Locale, LocaleT};
use crate::lowio;
use crate::misc::invalid;
use crate::print::{StreamSink, outcome, ucrt_refuses, with_locale};
use crate::state::{EILSEQ, EINVAL, set_errno};
use crate::stdio::{self, File};
use opos_rtl::fmt::{self, Convert, Error, Options, Sink, VaList};

const WEOF: u16 = 0xFFFF;

/// Wide output to a stream.
struct WideStreamSink<'a> {
    inner: StreamSink<'a>,
    /// The stream takes the units as they are.
    binary: bool,
    /// A character that cannot be shown is left out (else it ends the
    /// output).
    skip: bool,
    /// Such a character ended the output.
    bad: bool,
    loc: &'a Locale,
}

impl<'a> WideStreamSink<'a> {
    fn new(f: &'a mut File, loc: &'a Locale, skip: bool) -> WideStreamSink<'a> {
        let binary = !lowio::is_text(f.file);
        WideStreamSink { inner: StreamSink::new(f), binary, skip, bad: false, loc }
    }

    /// Hands the rest to the stream; what went wrong, if anything did.
    fn finish(&mut self) -> Result<(), Error> {
        self.inner.flush();
        match (self.bad, self.inner.ok) {
            (true, _) => Err(Error::Encoding),
            (_, false) => Err(Error::Output),
            _ => Ok(()),
        }
    }
}

impl Sink<u16> for WideStreamSink<'_> {
    fn write(&mut self, units: &[u16]) -> bool {
        for &w in units {
            let written = if self.binary {
                self.inner.write(&w.to_le_bytes())
            } else if let Some(b) = self.loc.wide_to_mb(w) {
                self.inner.write(&[b])
            } else {
                set_errno(EILSEQ);
                self.bad = !self.skip;
                self.skip
            };
            if !written {
                return false;
            }
        }
        true
    }
}

/// The locale as the UCRT's formatted output to a text stream sees it: a
/// character of an argument that cannot be shown becomes a `?`.
struct Marked<'a>(&'a Locale);

impl Convert for Marked<'_> {
    fn wide_to_narrow(&self, c: u16, out: &mut [u8; 8]) -> Option<usize> {
        Conv(self.0).wide_to_narrow(c, out)
    }
    fn narrow_to_wide(&self, bytes: &[u8]) -> Option<(usize, u16)> {
        Conv(self.0).narrow_to_wide(bytes)
    }
    fn wide_shown(&self, c: u16) -> u16 {
        if self.0.wide_to_mb(c).is_some() { c } else { u16::from(b'?') }
    }
}

/// Formats wide text to stream `f`.
///
/// # Safety
/// `f` is null or a stream; `format` and `va` are a valid format and
/// argument list.
pub unsafe fn to_stream_wide(f: *mut File, format: *const u16, va: *const u64, opt: &Options, l: *const LocaleT) -> i32 {
    if f.is_null() || format.is_null() {
        invalid(EINVAL);
        return -1;
    }
    let (opt, loc) = with_locale(opt, l);
    let opt = &opt;
    // SAFETY: the caller's contract.
    unsafe {
        stdio::with(f, -1, |f| {
            if let Some(r) = ucrt_refuses(f, opt) {
                return r;
            }
            let mut sink = WideStreamSink::new(f, loc, opt.msvcrt);
            let plain = Conv(loc);
            let marked = Marked(loc);
            let conv: &dyn Convert = if sink.binary || opt.msvcrt { &plain } else { &marked };
            let r = fmt::format(&mut sink, format, &mut VaList(va), opt, conv);
            let r = match (sink.finish(), r) {
                (Err(Error::Encoding), _) => Err(Error::Encoding),
                (Err(e), Ok(_)) => Err(e),
                (_, r) => r,
            };
            outcome(r).map_or(-1, |n| n as i32)
        })
    }
}

/// Writes `units` to `f` as they are; false on an error.
///
/// # Safety
/// `f` is null or a stream.
unsafe fn put(f: *mut File, units: &[u16]) -> bool {
    let loc = locale::of(core::ptr::null());
    // SAFETY: the caller's stream.
    unsafe {
        stdio::with(f, false, |f| {
            let mut sink = WideStreamSink::new(f, loc, false);
            sink.write(units);
            sink.finish().is_ok()
        })
    }
}

/// The next character of `f`, or None at its end.
fn get(f: &mut File) -> Option<u16> {
    let first = u8::try_from(stdio::getc(f)).ok()?;
    if lowio::is_text(f.file) {
        return Some(locale::of(core::ptr::null()).mb_to_wide(first));
    }
    let second = u8::try_from(stdio::getc(f)).ok()?;
    Some(u16::from_le_bytes([first, second]))
}

/// Writes one character; WEOF when it cannot be shown (EILSEQ) or written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fputwc(c: u16, f: *mut File) -> u16 {
    // SAFETY: the caller's stream.
    if unsafe { put(f, &[c]) } { c } else { WEOF }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn putwc(c: u16, f: *mut File) -> u16 {
    // SAFETY: forwarded.
    unsafe { fputwc(c, f) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn putwchar(c: u16) -> u16 {
    // SAFETY: standard output.
    unsafe { fputwc(c, stdio::stream(1)) }
}

/// 0 on success, -1 (the UTF-16 WEOF as an int) on failure; the characters
/// before one that cannot be shown are written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fputws(s: *const u16, f: *mut File) -> i32 {
    if s.is_null() {
        invalid(EINVAL);
        return -1;
    }
    let mut n = 0;
    // SAFETY: the caller's NUL-terminated string and stream.
    unsafe {
        while *s.add(n) != 0 {
            n += 1;
        }
        if put(f, core::slice::from_raw_parts(s, n)) { 0 } else { -1 }
    }
}

/// [`fputws`] to standard output, and a new line.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _putws(s: *const u16) -> i32 {
    // SAFETY: the caller's string, standard output.
    unsafe {
        let out = stdio::stream(1);
        if fputws(s, out) == 0 && fputwc(u16::from(b'\n'), out) != WEOF { 0 } else { -1 }
    }
}

/// Reads one character; WEOF at the end.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fgetwc(f: *mut File) -> u16 {
    // SAFETY: the caller's stream.
    unsafe { stdio::with(f, WEOF, |f| get(f).unwrap_or(WEOF)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn getwc(f: *mut File) -> u16 {
    // SAFETY: forwarded.
    unsafe { fgetwc(f) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn getwchar() -> u16 {
    // SAFETY: standard input.
    unsafe { fgetwc(stdio::stream(0)) }
}

/// Reads up to `n - 1` characters, to the end of the line and with it; null
/// at the end of the file (`s` stays) and for no room at all.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn fgetws(s: *mut u16, n: i32, f: *mut File) -> *mut u16 {
    let none = core::ptr::null_mut();
    if n == 0 {
        return none;
    }
    if s.is_null() || n < 0 {
        invalid(EINVAL);
        return none;
    }
    let room = n as usize - 1;
    // SAFETY: the caller's buffer of n units and stream.
    unsafe {
        stdio::with(f, none, |f| {
            let mut i = 0;
            while i < room {
                let Some(c) = get(f) else {
                    if i == 0 {
                        return none;
                    }
                    break;
                };
                *s.add(i) = c;
                i += 1;
                if c == u16::from(b'\n') {
                    break;
                }
            }
            *s.add(i) = 0;
            s
        })
    }
}

/// Puts a character back, to be read next: WEOF for one the stream could
/// not hold.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ungetwc(c: u16, f: *mut File) -> u16 {
    let put_back = |f: &mut File| {
        if c == WEOF {
            return false;
        }
        if lowio::is_text(f.file) {
            return locale::of(core::ptr::null()).wide_to_mb(c).is_some_and(|b| stdio::unget(&[b], f));
        }
        stdio::unget(&c.to_le_bytes(), f)
    };
    // SAFETY: the caller's stream.
    unsafe { stdio::with(f, WEOF, |f| if put_back(f) { c } else { WEOF }) }
}
