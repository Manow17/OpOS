//! `strftime` and its kin: [`opos_rtl::time::format`] with the locale's
//! names and the zone, and the lists of names the C++ library asks for.
//!
//! Measured on Windows: a wrong conversion is one invalid parameter, a
//! field out of range two (the handler is called twice), a text too long
//! only ERANGE.

use crate::locale::{self, Locale, LocaleT};
use crate::misc::invalid;
use crate::state::{EINVAL, ERANGE, set_errno, ucrt};
use crate::string::{self, Ch};
use crate::time::{zone, zone_names};
use alloc::vec::Vec;
use opos_rtl::time::Tm;
use opos_rtl::time::format::{Error, Format};
use opos_rtl::time::names::{self, Times};

/// LC_TIME data; the C++ library keeps such a block (`_Gettnames`) and
/// hands it back.
#[derive(Clone, Copy)]
pub struct TimeData {
    times: &'static Times,
    /// The code page of narrow text.
    cp: u32,
    c_locale: bool,
}

fn data(l: &Locale) -> TimeData {
    match l.time() {
        Some((times, cp)) => TimeData { times, cp, c_locale: false },
        None => TimeData { times: &names::C, cp: 1252, c_locale: true },
    }
}

impl TimeData {
    /// A name as the units of narrow (`C` is `u8`) or wide text.
    fn text<C: Ch>(&self, s: &str) -> Vec<u16> {
        if size_of::<C>() == 1 {
            opos_rtl::locale::narrow(s, self.cp).into_iter().map(u16::from).collect()
        } else {
            s.encode_utf16().collect()
        }
    }
}

/// `strftime`: the length, or 0 with errno. A text that does not fit is
/// ERANGE; the buffer is empty after an error.
///
/// # Safety
/// `buf` is null or has room for `max` characters, `pattern` null or
/// NUL-terminated, `tm` null or readable.
unsafe fn format<C: Ch>(buf: *mut C, max: usize, pattern: *const C, tm: *const Tm, data: TimeData) -> usize {
    if buf.is_null() || max == 0 {
        invalid(EINVAL);
        return 0;
    }
    // SAFETY: the caller's buffers.
    let (pattern, tm) = unsafe {
        *buf = C::NUL;
        if pattern.is_null() || (tm.is_null() && ucrt()) {
            invalid(EINVAL);
            return 0;
        }
        (core::slice::from_raw_parts(pattern, string::len(pattern)), tm.as_ref())
    };
    let units: Vec<u16> = pattern.iter().map(|&c| c.into() as u16).collect();
    let offsets = zone();
    let [standard, daylight] = zone_names::<C>();
    let format = Format {
        times: data.times,
        c_locale: data.c_locale,
        ucrt: ucrt(),
        offsets,
        zone: [&standard, &daylight],
        text: &|s| data.text::<C>(s),
    };
    match format.format(&units, tm) {
        Ok(text) if text.len() < max => {
            for (i, &unit) in text.iter().chain(&[0]).enumerate() {
                // SAFETY: the text and its terminator fit.
                unsafe { *buf.add(i) = C::from_u32(unit.into()) };
            }
            text.len()
        }
        Ok(_) => {
            set_errno(ERANGE);
            0
        }
        Err(e) => {
            if e == Error::Field {
                invalid(EINVAL);
            }
            invalid(EINVAL);
            0
        }
    }
}

macro_rules! formats {
    ($($plain:ident, $in_locale:ident, $with_data:ident: $char:ty;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $plain(buf: *mut $char, max: usize, pattern: *const $char, tm: *const Tm) -> usize {
            // SAFETY: the caller's buffers.
            unsafe { format(buf, max, pattern, tm, data(locale::current())) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $in_locale(buf: *mut $char, max: usize, pattern: *const $char, tm: *const Tm, l: *const LocaleT) -> usize {
            // SAFETY: the caller's buffers and locale.
            unsafe { format(buf, max, pattern, tm, data(locale::of(l))) }
        }

        /// The C++ library's form, with the data `_Gettnames` gave it (null:
        /// the current locale's).
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $with_data(buf: *mut $char, max: usize, pattern: *const $char, tm: *const Tm, given: *const TimeData) -> usize {
            // SAFETY: the caller's buffers; a block of `_Gettnames`.
            unsafe { format(buf, max, pattern, tm, given.as_ref().copied().unwrap_or_else(|| data(locale::current()))) }
        }
    )*};
}

formats! {
    strftime, _strftime_l, _Strftime: u8;
    wcsftime, _wcsftime_l, _Wcsftime: u16;
}

/// A block of the C heap with `items` in it (null without memory).
fn block<T: Copy>(items: &[T]) -> *mut T {
    let p = crate::heap::alloc(size_of_val(items), false).cast::<T>();
    if !p.is_null() {
        // SAFETY: a fresh block of the right size.
        unsafe { core::ptr::copy_nonoverlapping(items.as_ptr(), p, items.len()) };
    }
    p
}

/// The current locale's LC_TIME data, for `_Strftime`. With it `%c` is the
/// locale's date and time also in the C locale.
#[unsafe(no_mangle)]
pub extern "C" fn _Gettnames() -> *mut TimeData {
    block(&[TimeData { c_locale: false, ..data(locale::current()) }])
}

#[unsafe(no_mangle)]
pub extern "C" fn _W_Gettnames() -> *mut TimeData {
    _Gettnames()
}

/// `:Sun:Sunday:Mon:Monday...`, for the C++ library's `time_get`.
fn list<C: Ch>(short: &[&str], long: &[&str], data: &TimeData) -> *mut C {
    let mut text: Vec<C> = Vec::new();
    for name in short.iter().zip(long).flat_map(|(s, l)| [s, l]) {
        text.push(C::from_u32(u32::from(b':')));
        text.extend(data.text::<C>(name).into_iter().map(|u| C::from_u32(u.into())));
    }
    text.push(C::NUL);
    block(&text)
}

fn days<C: Ch>() -> *mut C {
    let data = data(locale::current());
    list(&data.times.names.short_days, &data.times.names.days, &data)
}

fn months<C: Ch>() -> *mut C {
    let data = data(locale::current());
    list(&data.times.names.short_months, &data.times.names.months, &data)
}

#[unsafe(no_mangle)]
pub extern "C" fn _Getdays() -> *mut u8 {
    days()
}

#[unsafe(no_mangle)]
pub extern "C" fn _Getmonths() -> *mut u8 {
    months()
}

#[unsafe(no_mangle)]
pub extern "C" fn _W_Getdays() -> *mut u16 {
    days()
}

#[unsafe(no_mangle)]
pub extern "C" fn _W_Getmonths() -> *mut u16 {
    months()
}
