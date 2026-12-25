//! The locales that dates, times and numbers are written for: English
//! (United States), which is also the user's and the system's, and the
//! invariant one. OpOS has no others: asked for one, the functions fail with
//! ERROR_INVALID_PARAMETER, as Windows does for a name it does not know.

use crate::file::wide_z;
use crate::nls::locale_value;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Culture {
    EnUs,
    Invariant,
}

const LOCALE_INVARIANT: u32 = 0x007F;
/// LOCALE_NEUTRAL, en, en-US, LOCALE_USER_DEFAULT, LOCALE_SYSTEM_DEFAULT,
/// LOCALE_CUSTOM_DEFAULT.
const EN_US: [u32; 6] = [0, 0x0009, 0x0409, 0x0400, 0x0800, 0x0C00];

/// Whether `s` is the ASCII `name`, whatever the case.
pub fn is(s: &[u16], name: &str) -> bool {
    s.len() == name.len() && s.iter().zip(name.bytes()).all(|(&c, b)| u8::try_from(c).is_ok_and(|c| c.eq_ignore_ascii_case(&b)))
}

impl Culture {
    /// The locale of a name (null: the user's).
    pub fn by_name(name: *const u16) -> Option<Culture> {
        let s = wide_z(name);
        if !name.is_null() && s.is_empty() {
            return Some(Culture::Invariant);
        }
        (name.is_null() || ["en-US", "en", "!x-sys-default-locale"].iter().any(|n| is(s, n))).then_some(Culture::EnUs)
    }

    pub fn by_lcid(lcid: u32) -> Option<Culture> {
        match lcid {
            LOCALE_INVARIANT => Some(Culture::Invariant),
            _ => EN_US.contains(&lcid).then_some(Culture::EnUs),
        }
    }

    pub fn short_date(self) -> &'static str {
        if self == Culture::EnUs { "M/d/yyyy" } else { "MM/dd/yyyy" }
    }

    pub fn long_date(self) -> &'static str {
        if self == Culture::EnUs { "dddd, MMMM d, yyyy" } else { "dddd, dd MMMM yyyy" }
    }

    pub fn year_month(self) -> &'static str {
        if self == Culture::EnUs { "MMMM yyyy" } else { "yyyy MMMM" }
    }

    pub fn time(self) -> &'static str {
        if self == Culture::EnUs { "h:mm:ss tt" } else { "HH:mm:ss" }
    }

    pub fn currency(self) -> &'static str {
        if self == Culture::EnUs { "$" } else { "\u{A4}" }
    }
}

/// The names that both locales share: entry `i` of the LCTYPEs from `first`.
pub fn name(first: u32, i: u16) -> Vec<u16> {
    locale_value(first + u32::from(i)).unwrap_or_default().encode_utf16().collect()
}
