//! `<ctype.h>` and `<wctype.h>`.
//!
//! The classification table has the Microsoft layout: 16-bit entries with
//! the bits `_UPPER` 0x1, `_LOWER` 0x2, `_DIGIT` 0x4, `_SPACE` 0x8,
//! `_PUNCT` 0x10, `_CONTROL` 0x20, `_BLANK` 0x40, `_HEX` 0x80, `_ALPHA`
//! 0x100 and (outside the C locale) C1_DEFINED 0x200. Programs read it
//! directly through `_pctype`, `__pctype_func()` and `_ctype` (the C
//! locale's, from EOF on). In the C locale letters do not carry the 0x100
//! bit (the headers' `_ALPHA` is 0x103, so `isalpha` returns 1 or 2) and
//! characters 128-255 have no class; a locale's table is what
//! GetStringTypeW says of each byte's character in its code page, and its
//! case maps are each character's other case, where the code page has it
//! (`toupper(0xFF)` is 0x9F, Ÿ, in 1252).
//!
//! Signed characters (-128..-2) index the entries of 128-255 in the table
//! and for `_isctype`; EOF has no class. msvcrt's `is*` functions read the
//! table there too, the UCRT's give no class to anything outside -1..=255.
//! Values above 255 have no class (msvcrt reads past its table there).
//! `__iscsym` looks at the low byte only.
//!
//! The wide functions classify by Unicode in every locale, with the
//! runtimes' own table below U+0100 (the two differ at U+0085, U+00A0 and
//! the ordinals). `towupper`/`towlower` map only ASCII in the C locale; in
//! a locale, characters below U+0100 go through the narrow case map
//! indexed by the character's value (so `towupper(U+00FF)` is U+009F, as
//! on Windows) and the rest by Unicode.

use crate::locale::{self, LocaleT};
use crate::state;

pub const UPPER: u16 = 0x1;
pub const LOWER: u16 = 0x2;
pub const DIGIT: u16 = 0x4;
pub const SPACE: u16 = 0x8;
pub const PUNCT: u16 = 0x10;
pub const CONTROL: u16 = 0x20;
pub const BLANK: u16 = 0x40;
pub const HEX: u16 = 0x80;
/// The headers' `_ALPHA`: the alphabetic bit or upper or lower case.
pub const ALPHA: u16 = 0x100 | UPPER | LOWER;

const fn class(c: u8) -> u16 {
    match c {
        b'\t'..=b'\r' => CONTROL | SPACE,
        0..=31 | 127 => CONTROL,
        b' ' => SPACE | BLANK,
        b'0'..=b'9' => DIGIT | HEX,
        b'A'..=b'F' => UPPER | HEX,
        b'G'..=b'Z' => UPPER,
        b'a'..=b'f' => LOWER | HEX,
        b'g'..=b'z' => LOWER,
        33..=126 => PUNCT,
        _ => 0,
    }
}

const fn table() -> [u16; 257] {
    let mut t = [0u16; 257];
    let mut i = 0;
    while i < 256 {
        t[i + 1] = class(i as u8);
        i += 1;
    }
    t
}

/// The C locale's table, from EOF on (exported as `_ctype`).
#[unsafe(no_mangle)]
pub static _ctype: [u16; 257] = table();

/// Pointer to the current locale's entry of character 0 (exported as
/// `_pctype`; `setlocale` changes it).
#[unsafe(no_mangle)]
pub static mut _pctype: *const u16 = unsafe { (&raw const _ctype).cast::<u16>().add(1) };

#[unsafe(no_mangle)]
pub extern "C" fn __pctype_func() -> *const u16 {
    locale::current().pctype_ptr()
}

/// The class bits of `c` (an `unsigned char` value or EOF) in the current
/// locale.
pub fn bits(c: i32) -> u16 {
    locale::current().bits(c)
}

/// The class bits of `c` as the `is*` functions of the running runtime see
/// them in locale `l`.
fn is_bits(l: &locale::Locale, c: i32) -> u16 {
    if c < -1 && state::ucrt() { 0 } else { l.bits(c) }
}

/// The class bits of a wide character (locale-independent).
pub fn wbits(c: u32) -> u16 {
    let Ok(c) = u16::try_from(c) else { return 0 };
    if c >= 0x100 {
        return opos_rtl::nls::ctype1(c);
    }
    let b = opos_rtl::nls::ctype1(c) & 0x1FF;
    if state::ucrt() {
        if c == 0xA0 { SPACE } else { b }
    } else {
        match c {
            0x85 => CONTROL,
            0xAA | 0xB5 | 0xBA => PUNCT,
            _ => b,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _isctype(c: i32, mask: i32) -> i32 {
    i32::from(bits(c)) & mask
}

#[unsafe(no_mangle)]
pub extern "C" fn _isctype_l(c: i32, mask: i32, l: *const LocaleT) -> i32 {
    i32::from(locale::of(l).bits(c)) & mask
}

macro_rules! is {
    ($($name:ident $lname:ident $wname:ident $wlname:ident = $mask:expr;)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(c: i32) -> i32 {
            i32::from(is_bits(locale::current(), c) & ($mask))
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn $lname(c: i32, l: *const LocaleT) -> i32 {
            i32::from(is_bits(locale::of(l), c) & ($mask))
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn $wname(c: u16) -> i32 {
            i32::from(wbits(u32::from(c)) & ($mask))
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn $wlname(c: u16, _l: *const LocaleT) -> i32 {
            i32::from(wbits(u32::from(c)) & ($mask))
        }
    )*};
}

is! {
    isalpha _isalpha_l iswalpha _iswalpha_l = ALPHA;
    isupper _isupper_l iswupper _iswupper_l = UPPER;
    islower _islower_l iswlower _iswlower_l = LOWER;
    isdigit _isdigit_l iswdigit _iswdigit_l = DIGIT;
    isxdigit _isxdigit_l iswxdigit _iswxdigit_l = HEX;
    isspace _isspace_l iswspace _iswspace_l = SPACE;
    ispunct _ispunct_l iswpunct _iswpunct_l = PUNCT;
    isalnum _isalnum_l iswalnum _iswalnum_l = ALPHA | DIGIT;
    isprint _isprint_l iswprint _iswprint_l = BLANK | PUNCT | ALPHA | DIGIT;
    isgraph _isgraph_l iswgraph _iswgraph_l = PUNCT | ALPHA | DIGIT;
    iscntrl _iscntrl_l iswcntrl _iswcntrl_l = CONTROL;
}

fn blank(l: &locale::Locale, c: i32) -> i32 {
    // The C table gives _BLANK to the space only; the tab is blank too.
    if c == 9 { BLANK.into() } else { i32::from(is_bits(l, c) & BLANK) }
}

#[unsafe(no_mangle)]
pub extern "C" fn isblank(c: i32) -> i32 {
    blank(locale::current(), c)
}

#[unsafe(no_mangle)]
pub extern "C" fn _isblank_l(c: i32, l: *const LocaleT) -> i32 {
    blank(locale::of(l), c)
}

#[unsafe(no_mangle)]
pub extern "C" fn iswblank(c: u16) -> i32 {
    if c == 9 { BLANK.into() } else { i32::from(wbits(u32::from(c)) & BLANK) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _iswblank_l(c: u16, _l: *const LocaleT) -> i32 {
    iswblank(c)
}

/// No lead bytes: every locale here is single-byte.
#[unsafe(no_mangle)]
pub extern "C" fn isleadbyte(_c: i32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _isleadbyte_l(_c: i32, _l: *const LocaleT) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn __isascii(c: i32) -> i32 {
    i32::from((c as u32) < 0x80)
}

#[unsafe(no_mangle)]
pub extern "C" fn __toascii(c: i32) -> i32 {
    c & 0x7F
}

#[unsafe(no_mangle)]
pub extern "C" fn iswascii(c: u16) -> i32 {
    i32::from(c < 0x80)
}

/// The low byte only (`__iscsym(EOF)` is that of 0xFF).
#[unsafe(no_mangle)]
pub extern "C" fn __iscsym(c: i32) -> i32 {
    let b = i32::from(c as u8);
    i32::from(b == i32::from(b'_') || bits(b) & (ALPHA | DIGIT) != 0)
}

/// `isalpha(c)` or `_`.
#[unsafe(no_mangle)]
pub extern "C" fn __iscsymf(c: i32) -> i32 {
    i32::from(c == i32::from(b'_') || is_bits(locale::current(), c) & ALPHA != 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn iswctype(c: u16, mask: u16) -> i32 {
    i32::from(wbits(u32::from(c)) & mask)
}

#[unsafe(no_mangle)]
pub extern "C" fn _iswctype_l(c: u16, mask: u16, _l: *const LocaleT) -> i32 {
    iswctype(c, mask)
}

/// `toupper` in the C locale: only 'a'-'z' change.
pub fn upper(c: i32) -> i32 {
    if (0x61..=0x7A).contains(&c) { c - 0x20 } else { c }
}

pub fn lower(c: i32) -> i32 {
    if (0x41..=0x5A).contains(&c) { c + 0x20 } else { c }
}

/// `toupper`/`tolower` in locale `l`.
fn case(l: &locale::Locale, c: i32, to_upper: bool) -> i32 {
    if l.is_c_ctype() {
        let ucrt = state::ucrt();
        // msvcrt maps EOF too (toupper(EOF) is 0x9F with code page 1252).
        let plain = (0..=255).contains(&c) || (c == -1 && ucrt) || (c > 255 && !ucrt);
        if plain || !locale::CHANGED.load(core::sync::atomic::Ordering::Relaxed) {
            return if to_upper { upper(c) } else { lower(c) };
        }
        // The low byte, by the ANSI code page's case map.
        return i32::from(opos_rtl::locale::case_map(opos_rtl::nls::ANSI, to_upper)[(c & 0xFF) as usize]);
    }
    let map = if to_upper { &l.upper } else { &l.lower };
    if (0..=255).contains(&c) {
        return i32::from(map[c as usize]);
    }
    if state::ucrt() {
        // EOF stays; other values map their low byte.
        if c == -1 { c } else { i32::from(map[(c & 0xFF) as usize]) }
    } else if (-128..0).contains(&c) {
        // msvcrt indexes with the byte (toupper(EOF) is 0x9F in 1252).
        i32::from(map[(c & 0xFF) as usize])
    } else {
        c
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn toupper(c: i32) -> i32 {
    case(locale::current(), c, true)
}

#[unsafe(no_mangle)]
pub extern "C" fn tolower(c: i32) -> i32 {
    case(locale::current(), c, false)
}

#[unsafe(no_mangle)]
pub extern "C" fn _toupper_l(c: i32, l: *const LocaleT) -> i32 {
    case(locale::of(l), c, true)
}

#[unsafe(no_mangle)]
pub extern "C" fn _tolower_l(c: i32, l: *const LocaleT) -> i32 {
    case(locale::of(l), c, false)
}

#[unsafe(no_mangle)]
pub extern "C" fn _toupper(c: i32) -> i32 {
    c - 0x20
}

#[unsafe(no_mangle)]
pub extern "C" fn _tolower(c: i32) -> i32 {
    c + 0x20
}

fn wcase(l: &locale::Locale, c: u16, to_upper: bool) -> u16 {
    if l.is_c_ctype() {
        return (if to_upper { upper(i32::from(c)) } else { lower(i32::from(c)) }) as u16;
    }
    if c >= 0x100 {
        return if to_upper { opos_rtl::nls::upper(c) } else { opos_rtl::nls::lower(c) };
    }
    let (want, map) = if to_upper { (LOWER, &l.upper) } else { (UPPER, &l.lower) };
    if wbits(u32::from(c)) & want != 0 { u16::from(map[usize::from(c)]) } else { c }
}

#[unsafe(no_mangle)]
pub extern "C" fn towupper(c: u16) -> u16 {
    wcase(locale::current(), c, true)
}

#[unsafe(no_mangle)]
pub extern "C" fn towlower(c: u16) -> u16 {
    wcase(locale::current(), c, false)
}

#[unsafe(no_mangle)]
pub extern "C" fn _towupper_l(c: u16, l: *const LocaleT) -> u16 {
    wcase(locale::of(l), c, true)
}

#[unsafe(no_mangle)]
pub extern "C" fn _towlower_l(c: u16, l: *const LocaleT) -> u16 {
    wcase(locale::of(l), c, false)
}
