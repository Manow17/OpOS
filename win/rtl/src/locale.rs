//! Locales of the C runtimes: the data of the locales OpOS knows and the
//! rules by which `setlocale` names them.
//!
//! Both runtimes take `Language[_Country][.CodePage]` names, matched
//! without regard to case, and answer with the English names and the code
//! page (`"french"` is `"French_France.1252"`). The language may be the
//! English name, its three-letter Windows abbreviation (`"fra"`) or one of
//! the runtimes' aliases (`"american"`, `"uk"`, `"swiss"`); the country the
//! English name, the three-letter abbreviation (`"USA"`) or an alias
//! (`"america"`, `"britain"`). Without a country the language's default
//! one is used, without a code page the locale's ANSI code page. `.ACP` and
//! `.OCP` (upper case only) name the locale's ANSI and OEM code pages; a
//! code page alone (`".1252"`) applies to the user's default locale, and so
//! does `""`, with the system's ANSI code page. `"C"` is the C locale.
//!
//! The UCRT also takes locale names (`"en-US"`, `"en_US"`, `"fr"`) and
//! returns them as given; a Language_Country name is tried first.
//!
//! Composite strings (`LC_COLLATE=...;LC_CTYPE=...`) are split by
//! [`composite`].
//!
//! UTF-8 locales (the UCRT's `.utf8`) and code pages other than those
//! [`crate::nls`] converts are not supported: such names fail.

use crate::nls;
use crate::nls::collate::Table;
use alloc::vec::Vec;

/// One locale.
#[derive(Debug)]
pub struct Info {
    pub lcid: u32,
    /// The locale name (`en-US`).
    pub name: &'static str,
    /// English names of the language and country.
    pub language: &'static str,
    pub country: &'static str,
    /// LOCALE_SABBREVLANGNAME and LOCALE_SABBREVCTRYNAME.
    pub lang_abbrev: &'static str,
    pub ctry_abbrev: &'static str,
    /// ANSI and OEM code pages (0: none, a Unicode-only locale).
    pub ansi_cp: u32,
    pub oem_cp: u32,
    /// The UCRT names a locale given by Language_Country by its language
    /// alone (`en`) when this is the language's default country.
    pub language_default: bool,
    pub table: Table,
    pub numeric: Numeric,
    pub monetary: Monetary,
}

/// LC_NUMERIC data (wide).
#[derive(Debug)]
pub struct Numeric {
    pub decimal_point: &'static str,
    pub thousands_sep: &'static str,
    /// `lconv` grouping bytes.
    pub grouping: &'static [u8],
}

/// LC_MONETARY data (wide).
#[derive(Debug)]
pub struct Monetary {
    pub int_curr_symbol: &'static str,
    pub currency_symbol: &'static str,
    pub mon_decimal_point: &'static str,
    pub mon_thousands_sep: &'static str,
    pub mon_grouping: &'static [u8],
    pub positive_sign: &'static str,
    pub negative_sign: &'static str,
    pub int_frac_digits: u8,
    pub frac_digits: u8,
    /// p_cs_precedes, p_sep_by_space, n_cs_precedes, n_sep_by_space,
    /// p_sign_posn, n_sign_posn.
    pub signs: [u8; 6],
}

const G3: &[u8] = &[3];

macro_rules! euro {
    ($dp:literal, $ts:literal, $signs:expr) => {
        (
            Numeric { decimal_point: $dp, thousands_sep: $ts, grouping: G3 },
            Monetary {
                int_curr_symbol: "EUR",
                currency_symbol: "\u{20AC}",
                mon_decimal_point: $dp,
                mon_thousands_sep: $ts,
                mon_grouping: G3,
                positive_sign: "",
                negative_sign: "-",
                int_frac_digits: 2,
                frac_digits: 2,
                signs: $signs,
            },
        )
    };
}

const fn money(int: &'static str, cur: &'static str, dp: &'static str, ts: &'static str, signs: [u8; 6]) -> Monetary {
    Monetary {
        int_curr_symbol: int,
        currency_symbol: cur,
        mon_decimal_point: dp,
        mon_thousands_sep: ts,
        mon_grouping: G3,
        positive_sign: "",
        negative_sign: "-",
        int_frac_digits: 2,
        frac_digits: 2,
        signs,
    }
}

const fn num(dp: &'static str, ts: &'static str) -> Numeric {
    Numeric { decimal_point: dp, thousands_sep: ts, grouping: G3 }
}

const EURO_SUFFIX: [u8; 6] = [0, 1, 0, 1, 1, 1];
const EURO_DUTCH: [u8; 6] = [1, 1, 1, 1, 4, 4];

/// The locales, each language's default country first. The data were
/// measured on Windows (`localeconv` of both runtimes).
pub static LOCALES: [Info; 11] = [
    Info {
        lcid: 0x0409,
        name: "en-US",
        language: "English",
        country: "United States",
        lang_abbrev: "ENU",
        ctry_abbrev: "USA",
        ansi_cp: 1252,
        oem_cp: 437,
        language_default: true,
        table: Table::Default,
        numeric: num(".", ","),
        monetary: money("USD", "$", ".", ",", [1, 0, 1, 0, 3, 0]),
    },
    Info {
        lcid: 0x040C,
        name: "fr-FR",
        language: "French",
        country: "France",
        lang_abbrev: "FRA",
        ctry_abbrev: "FRA",
        ansi_cp: 1252,
        oem_cp: 850,
        language_default: true,
        table: Table::French,
        numeric: euro!(",", "\u{202F}", EURO_SUFFIX).0,
        monetary: euro!(",", "\u{202F}", EURO_SUFFIX).1,
    },
    Info {
        lcid: 0x0407,
        name: "de-DE",
        language: "German",
        country: "Germany",
        lang_abbrev: "DEU",
        ctry_abbrev: "DEU",
        ansi_cp: 1252,
        oem_cp: 850,
        language_default: true,
        table: Table::Default,
        numeric: euro!(",", ".", EURO_SUFFIX).0,
        monetary: euro!(",", ".", EURO_SUFFIX).1,
    },
    Info {
        lcid: 0x0C0A,
        name: "es-ES",
        language: "Spanish",
        country: "Spain",
        lang_abbrev: "ESN",
        ctry_abbrev: "ESP",
        ansi_cp: 1252,
        oem_cp: 850,
        language_default: true,
        table: Table::Spanish,
        numeric: euro!(",", ".", EURO_SUFFIX).0,
        monetary: euro!(",", ".", EURO_SUFFIX).1,
    },
    Info {
        lcid: 0x0410,
        name: "it-IT",
        language: "Italian",
        country: "Italy",
        lang_abbrev: "ITA",
        ctry_abbrev: "ITA",
        ansi_cp: 1252,
        oem_cp: 850,
        language_default: true,
        table: Table::Default,
        numeric: euro!(",", ".", EURO_SUFFIX).0,
        monetary: euro!(",", ".", EURO_SUFFIX).1,
    },
    Info {
        lcid: 0x0413,
        name: "nl-NL",
        language: "Dutch",
        country: "Netherlands",
        lang_abbrev: "NLD",
        ctry_abbrev: "NLD",
        ansi_cp: 1252,
        oem_cp: 850,
        language_default: true,
        table: Table::Default,
        numeric: euro!(",", ".", EURO_DUTCH).0,
        monetary: euro!(",", ".", EURO_DUTCH).1,
    },
    Info {
        lcid: 0x0416,
        name: "pt-BR",
        language: "Portuguese",
        country: "Brazil",
        lang_abbrev: "PTB",
        ctry_abbrev: "BRA",
        ansi_cp: 1252,
        oem_cp: 850,
        language_default: true,
        table: Table::Default,
        numeric: num(",", "."),
        monetary: money("BRL", "R$", ",", ".", [1, 1, 1, 1, 3, 3]),
    },
    Info {
        lcid: 0x041D,
        name: "sv-SE",
        language: "Swedish",
        country: "Sweden",
        lang_abbrev: "SVE",
        ctry_abbrev: "SWE",
        ansi_cp: 1252,
        oem_cp: 850,
        language_default: true,
        table: Table::Swedish,
        numeric: num(",", "\u{A0}"),
        monetary: money("SEK", "kr", ",", "\u{A0}", EURO_SUFFIX),
    },
    Info {
        lcid: 0x0809,
        name: "en-GB",
        language: "English",
        country: "United Kingdom",
        lang_abbrev: "ENG",
        ctry_abbrev: "GBR",
        ansi_cp: 1252,
        oem_cp: 850,
        language_default: false,
        table: Table::Default,
        numeric: num(".", ","),
        monetary: money("GBP", "\u{A3}", ".", ",", [1, 0, 1, 0, 3, 3]),
    },
    Info {
        lcid: 0x0807,
        name: "de-CH",
        language: "German",
        country: "Switzerland",
        lang_abbrev: "DES",
        ctry_abbrev: "CHE",
        ansi_cp: 1252,
        oem_cp: 850,
        language_default: false,
        table: Table::Default,
        numeric: num(".", "\u{2019}"),
        monetary: money("CHF", "CHF", ".", "\u{2019}", [1, 1, 1, 0, 4, 4]),
    },
    // A locale with no code pages of its own (LCID 0x2000: a user locale
    // that has no LCID).
    Info {
        lcid: 0x2000,
        name: "en-NL",
        language: "English",
        country: "Netherlands",
        lang_abbrev: "ENL",
        ctry_abbrev: "NLD",
        ansi_cp: 0,
        oem_cp: 0,
        language_default: false,
        table: Table::Default,
        numeric: euro!(",", ".", EURO_DUTCH).0,
        monetary: euro!(",", ".", EURO_DUTCH).1,
    },
];

/// The locale named `name` (`en-US`, any case, `-` or `_`; a language
/// alone gives its default country).
pub fn by_name(name: &[u16]) -> Option<&'static Info> {
    let eq = |a: &str| a.len() == name.len() && a.bytes().zip(name).all(|(x, &y)| fold(u16::from(x)) == fold(y) || (x == b'-' && y == u16::from(b'_')));
    LOCALES.iter().find(|l| eq(l.name)).or_else(|| LOCALES.iter().find(|l| l.language_default && eq(&l.name[..2])))
}

/// The locale of LCID `lcid`.
pub fn by_lcid(lcid: u32) -> Option<&'static Info> {
    LOCALES.iter().find(|l| l.lcid == lcid)
}

/// Which runtime's rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavour {
    Msvcrt,
    Ucrt,
}

/// What a name resolves to.
#[derive(Clone, Debug)]
pub struct Resolved {
    /// None: the C locale.
    pub info: Option<&'static Info>,
    /// The code page (0 for C).
    pub cp: u32,
    /// What `setlocale` reports for it.
    pub name: Vec<u16>,
    /// The UCRT's name of the locale (`___lc_locale_name_func`): the given
    /// locale name, or the language (`en`) for a default country.
    pub locale_name: Vec<u16>,
}

fn fold(c: u16) -> u16 {
    if (0x41..=0x5A).contains(&c) { c + 0x20 } else { c }
}

fn eq_ignore_case(a: &[u16], b: &str) -> bool {
    a.len() == b.encode_utf16().count() && a.iter().zip(b.encode_utf16()).all(|(&x, y)| fold(x) == fold(y))
}

/// The runtimes' language aliases: (alias, LOCALE_SABBREVLANGNAME).
const LANGUAGE_ALIASES: &[(&str, &str)] = &[
    ("american", "ENU"),
    ("american english", "ENU"),
    ("american-english", "ENU"),
    ("english-american", "ENU"),
    ("english-us", "ENU"),
    ("english-usa", "ENU"),
    ("us", "ENU"),
    ("usa", "ENU"),
    ("english-uk", "ENG"),
    ("uk", "ENG"),
    ("german-swiss", "DES"),
    ("swiss", "DES"),
    ("portuguese-brazilian", "PTB"),
    ("spanish-modern", "ESN"),
];

/// The runtimes' country aliases: (alias, LOCALE_SABBREVCTRYNAME).
const COUNTRY_ALIASES: &[(&str, &str)] = &[
    ("america", "USA"),
    ("united-states", "USA"),
    ("us", "USA"),
    ("britain", "GBR"),
    ("england", "GBR"),
    ("great britain", "GBR"),
    ("united-kingdom", "GBR"),
    ("uk", "GBR"),
    ("holland", "NLD"),
];

/// A language part: the locales it may name, and whether it names the
/// country too (an alias or abbreviation of a specific locale).
fn language(part: &[u16]) -> Option<(&'static str, Option<&'static Info>)> {
    if let Some(&(_, abbrev)) = LANGUAGE_ALIASES.iter().find(|(a, _)| eq_ignore_case(part, a)) {
        let l = LOCALES.iter().find(|l| l.lang_abbrev == abbrev)?;
        return Some((l.language, Some(l)));
    }
    if let Some(l) = LOCALES.iter().find(|l| eq_ignore_case(part, l.lang_abbrev)) {
        return Some((l.language, Some(l)));
    }
    LOCALES.iter().find(|l| eq_ignore_case(part, l.language)).map(|l| (l.language, None))
}

/// A country part, for `language`.
fn country(language: &str, part: &[u16]) -> Option<&'static Info> {
    let abbrev = COUNTRY_ALIASES.iter().find(|(a, _)| eq_ignore_case(part, a)).map(|&(_, c)| c);
    LOCALES
        .iter()
        .filter(|l| l.language == language)
        .find(|l| eq_ignore_case(part, l.country) || eq_ignore_case(part, l.ctry_abbrev) || abbrev == Some(l.ctry_abbrev))
}

/// The code page part after `.`: `ACP`, `OCP` or a number read like
/// `atol` (leading blanks and zeros, a `+`, trailing characters are
/// allowed). None if it names no code page.
fn code_page(part: &[u16], info: &Info, acp: u32) -> Option<u32> {
    let s: Vec<u16> = part.to_vec();
    if s == "ACP".encode_utf16().collect::<Vec<_>>() {
        return Some(if info.ansi_cp != 0 { info.ansi_cp } else { acp });
    }
    if s == "OCP".encode_utf16().collect::<Vec<_>>() {
        return (info.oem_cp != 0).then_some(info.oem_cp);
    }
    let mut i = 0;
    while i < s.len() && (s[i] == 0x20 || (0x09..=0x0D).contains(&s[i])) {
        i += 1;
    }
    if i < s.len() && s[i] == u16::from(b'+') {
        i += 1;
    }
    let start = i;
    let mut v: u32 = 0;
    while i < s.len() && (0x30..=0x39).contains(&s[i]) {
        v = v.saturating_mul(10).saturating_add(u32::from(s[i] - 0x30));
        i += 1;
    }
    (i > start && v != 0).then_some(v)
}

/// Whether OpOS's locales can use code page `cp`: a single-byte one that
/// [`nls`] converts.
pub fn usable_code_page(cp: u32) -> bool {
    cp != nls::UTF8 && nls::supported(cp)
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// `Language_Country.cp`.
fn long_name(info: &Info, cp: u32) -> Vec<u16> {
    let mut n = utf16(info.language);
    n.push(u16::from(b'_'));
    n.extend(info.country.encode_utf16());
    n.push(u16::from(b'.'));
    let mut digits = [0u16; 10];
    let mut k = 0;
    let mut v = cp;
    loop {
        digits[k] = 0x30 + (v % 10) as u16;
        k += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    n.extend(digits[..k].iter().rev());
    n
}

fn ucrt_locale_name(info: &Info) -> Vec<u16> {
    if info.language_default { utf16(&info.name[..2]) } else { utf16(info.name) }
}

/// Resolves a locale name (not a composite) as `setlocale` does. `user` is
/// the user's default locale and `acp` the system's ANSI code page.
pub fn resolve(name: &[u16], flavour: Flavour, user: &'static Info, acp: u32) -> Option<Resolved> {
    if name == [u16::from(b'C')] {
        return Some(Resolved { info: None, cp: 0, name: utf16("C"), locale_name: Vec::new() });
    }
    let make = |info: &'static Info, cp: u32| -> Option<Resolved> {
        usable_code_page(cp).then(|| Resolved { info: Some(info), cp, name: long_name(info, cp), locale_name: ucrt_locale_name(info) })
    };
    if name.is_empty() {
        return make(user, acp).map(|r| Resolved { locale_name: utf16(user.name), ..r });
    }
    // `language[_country][.cp]`, the code page after the last dot.
    let (base, cp_part) = match name.iter().rposition(|&c| c == u16::from(b'.')) {
        Some(d) => (&name[..d], Some(&name[d + 1..])),
        None => (name, None),
    };
    if base.is_empty() {
        let cp = code_page(cp_part?, user, acp)?;
        return make(user, cp).map(|r| Resolved { locale_name: utf16(user.name), ..r });
    }
    let (lang_part, ctry_part) = match base.iter().position(|&c| c == u16::from(b'_')) {
        Some(u) => (&base[..u], Some(&base[u + 1..])),
        None => (base, None),
    };
    let named = (|| {
        let (language, fixed) = language(lang_part)?;
        let info = match (ctry_part, fixed) {
            (Some(c), _) => country(language, c)?,
            (None, Some(l)) => l,
            (None, None) => LOCALES.iter().find(|l| l.language == language && l.language_default)?,
        };
        let cp = match cp_part {
            Some(p) => code_page(p, info, acp)?,
            None if info.ansi_cp != 0 => info.ansi_cp,
            // A locale without an ANSI code page: msvcrt uses the system's,
            // the UCRT UTF-8 (which OpOS does not have).
            None if flavour == Flavour::Msvcrt => acp,
            None => return None,
        };
        make(info, cp)
    })();
    if named.is_some() || flavour == Flavour::Msvcrt {
        return named;
    }
    // The UCRT: a locale name, returned as given; no code page part.
    if cp_part.is_some() {
        return None;
    }
    let info = by_name(name)?;
    let cp = if info.ansi_cp != 0 { info.ansi_cp } else { return None };
    usable_code_page(cp).then(|| Resolved { info: Some(info), cp, name: name.to_vec(), locale_name: name.to_vec() })
}

/// The categories in composite strings, by their `LC_*` numbers (1-5).
pub const CATEGORY_NAMES: [&str; 6] = ["LC_ALL", "LC_COLLATE", "LC_CTYPE", "LC_MONETARY", "LC_NUMERIC", "LC_TIME"];

/// Splits a composite string (`LC_COLLATE=x;LC_CTYPE=y;...`) into the names
/// it gives each category (1-5); None if `s` is not one. Entries with an
/// unknown category are ignored; an entry without `=` ends the string.
pub fn composite(s: &[u16]) -> Option<[Option<&[u16]>; 6]> {
    if !s.starts_with(&utf16("LC_")) {
        return None;
    }
    let mut out: [Option<&[u16]>; 6] = [None; 6];
    for entry in s.split(|&c| c == u16::from(b';')) {
        if entry.is_empty() {
            continue;
        }
        let eq = entry.iter().position(|&c| c == u16::from(b'='))?;
        let (cat, value) = (&entry[..eq], &entry[eq + 1..]);
        if let Some(k) = (1..6).find(|&k| cat == utf16(CATEGORY_NAMES[k]).as_slice()) {
            out[k] = Some(value);
        }
    }
    Some(out)
}

/// The narrow form of `s` in code page `cp` (the runtimes convert with
/// Windows's best fit: U+202F, the narrow no-break space, becomes the code
/// page's no-break space); characters without one become `?`.
pub fn narrow(s: &str, cp: u32) -> Vec<u8> {
    s.encode_utf16().map(|c| best_fit(cp, c).unwrap_or(b'?')).collect()
}

/// The byte of `c` in single-byte code page `cp`, with Windows's best fit
/// where the code page has none: a Latin letter loses its diacritic, the
/// narrow no-break space is the no-break space.
pub fn best_fit(cp: u32, c: u16) -> Option<u8> {
    nls::wide_to_sb(cp, c).or_else(|| match c {
        0x202F => nls::wide_to_sb(cp, 0xA0),
        _ => nls::collate::base_letter(c),
    })
}

/// The `_pctype` entries of code page `cp` (bytes 0-255): the
/// GetStringTypeW classes of each byte's character.
pub fn ctype_table(cp: u32) -> [u16; 256] {
    let mut t = [0u16; 256];
    for (b, e) in t.iter_mut().enumerate() {
        *e = nls::ctype1(nls::sb_to_wide(cp, b as u8)) & 0x3FF;
    }
    t
}

/// The `toupper` (else `tolower`) map of code page `cp`: each byte's
/// character in the other case, if that has a byte of its own.
pub fn case_map(cp: u32, upper: bool) -> [u8; 256] {
    let mut m = [0u8; 256];
    for (b, e) in m.iter_mut().enumerate() {
        let w = nls::sb_to_wide(cp, b as u8);
        let x = if upper { nls::upper(w) } else { nls::lower(w) };
        *e = if x != w { best_fit(cp, x).unwrap_or(b as u8) } else { b as u8 };
    }
    m
}

// Tested against the real runtimes in tests/locale.rs.
