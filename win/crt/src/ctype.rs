//! `<ctype.h>` in the C locale.
//!
//! The classification table has the Microsoft layout: 257 entries of 16
//! bits, the first for EOF (-1), with the bits `_UPPER` 0x1, `_LOWER` 0x2,
//! `_DIGIT` 0x4, `_SPACE` 0x8, `_PUNCT` 0x10, `_CONTROL` 0x20, `_BLANK`
//! 0x40 (the space only) and `_HEX` 0x80. Programs read it directly through
//! `_pctype`, `__pctype_func()` and `_ctype`. Letters do not carry the
//! 0x100 bit in this table (both runtimes' C locale tables are so); the
//! headers' `_ALPHA` mask is 0x103, so `isalpha` returns 1 or 2. Characters
//! 128-255 have no class in the C locale. The wide functions classify by
//! Unicode in every locale, and there letters do have 0x100.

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

/// The table, from EOF on (exported as `_ctype`).
#[unsafe(no_mangle)]
pub static _ctype: [u16; 257] = table();

/// Pointer to the entry of character 0 (exported as `_pctype`).
#[unsafe(no_mangle)]
pub static mut _pctype: *const u16 = unsafe { (&raw const _ctype).cast::<u16>().add(1) };

#[unsafe(no_mangle)]
pub extern "C" fn __pctype_func() -> *const u16 {
    // SAFETY: reads a pointer that is never changed.
    unsafe { _pctype }
}

/// The class bits of `c` (an `unsigned char` value or EOF).
pub fn bits(c: i32) -> u16 {
    if (-1..=255).contains(&c) { _ctype[(c + 1) as usize] } else { 0 }
}

/// The class bits of a wide character: GetStringTypeW's CT_CTYPE1, whose
/// bits are the same.
pub fn wbits(c: u32) -> u16 {
    opos_rtl::nls::ctype1(c as u16) & 0x1FF
}

#[unsafe(no_mangle)]
pub extern "C" fn _isctype(c: i32, mask: i32) -> i32 {
    i32::from(bits(c)) & mask
}

#[unsafe(no_mangle)]
pub extern "C" fn _isctype_l(c: i32, mask: i32, _locale: usize) -> i32 {
    _isctype(c, mask)
}

macro_rules! is {
    ($($name:ident $wname:ident = $mask:expr;)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(c: i32) -> i32 {
            i32::from(bits(c) & ($mask))
        }
        #[unsafe(no_mangle)]
        pub extern "C" fn $wname(c: u16) -> i32 {
            i32::from(wbits(u32::from(c)) & ($mask))
        }
    )*};
}

is! {
    isalpha iswalpha = ALPHA;
    isupper iswupper = UPPER;
    islower iswlower = LOWER;
    isdigit iswdigit = DIGIT;
    isxdigit iswxdigit = HEX;
    isspace iswspace = SPACE;
    ispunct iswpunct = PUNCT;
    isalnum iswalnum = ALPHA | DIGIT;
    isprint iswprint = BLANK | PUNCT | ALPHA | DIGIT;
    isgraph iswgraph = PUNCT | ALPHA | DIGIT;
    iscntrl iswcntrl = CONTROL;
}

#[unsafe(no_mangle)]
pub extern "C" fn isblank(c: i32) -> i32 {
    // The table gives _BLANK to the space only; the tab is blank too.
    if c == 9 { BLANK.into() } else { i32::from(bits(c) & BLANK) }
}

#[unsafe(no_mangle)]
pub extern "C" fn iswblank(c: u16) -> i32 {
    if c == 9 { BLANK.into() } else { i32::from(wbits(u32::from(c)) & BLANK) }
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

#[unsafe(no_mangle)]
pub extern "C" fn __iscsym(c: i32) -> i32 {
    i32::from(c == i32::from(b'_') || bits(c) & (ALPHA | DIGIT) != 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn __iscsymf(c: i32) -> i32 {
    i32::from(c == i32::from(b'_') || bits(c) & ALPHA != 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn iswctype(c: u16, mask: u16) -> i32 {
    i32::from(wbits(u32::from(c)) & mask)
}

/// `toupper` in the C locale: only 'a'-'z' change.
pub fn upper(c: i32) -> i32 {
    if (0x61..=0x7A).contains(&c) { c - 0x20 } else { c }
}

pub fn lower(c: i32) -> i32 {
    if (0x41..=0x5A).contains(&c) { c + 0x20 } else { c }
}

#[unsafe(no_mangle)]
pub extern "C" fn toupper(c: i32) -> i32 {
    upper(c)
}

#[unsafe(no_mangle)]
pub extern "C" fn tolower(c: i32) -> i32 {
    lower(c)
}

#[unsafe(no_mangle)]
pub extern "C" fn _toupper(c: i32) -> i32 {
    c - 0x20
}

#[unsafe(no_mangle)]
pub extern "C" fn _tolower(c: i32) -> i32 {
    c + 0x20
}

#[unsafe(no_mangle)]
pub extern "C" fn towupper(c: u16) -> u16 {
    upper(i32::from(c)) as u16
}

#[unsafe(no_mangle)]
pub extern "C" fn towlower(c: u16) -> u16 {
    lower(i32::from(c)) as u16
}
