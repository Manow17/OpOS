//! Locales: `setlocale`, `localeconv`, `_create_locale` and the queries
//! programs and their headers make.
//!
//! A [`Locale`] holds what each of the five categories is set to and the
//! data derived from them: the character class and case tables (LC_CTYPE),
//! the sort table (LC_COLLATE), the `lconv` (LC_NUMERIC and LC_MONETARY)
//! and the names `setlocale` reports. Names are resolved by
//! [`opos_rtl::locale`], whose rules both runtimes share (the UCRT also
//! takes locale names such as `en-US`). A new locale is built for every
//! change and the old one is kept, as pointers programs took from it
//! (`localeconv`, `setlocale`'s answer) may still be read.
//!
//! The locale is the same for every thread (`_configthreadlocale` only
//! records what is asked). `_locale_t` objects point to a locale and carry
//! the fields headers read directly: the UCRT's public part (`_pctype`,
//! `MB_CUR_MAX`, code page) or msvcrt's `threadlocinfo` layout, which
//! MinGW's headers read.

use crate::state::{self, EILSEQ, EINVAL, set_errno};
use crate::sys;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_char;
use core::sync::atomic::{AtomicI32, AtomicPtr, AtomicU8, Ordering};
use opos_rtl::locale::{self as rl, Flavour, Info};
use opos_rtl::nls::collate::Table;

pub const LC_ALL: i32 = 0;
pub const LC_COLLATE: i32 = 1;
pub const LC_CTYPE: i32 = 2;
pub const LC_MONETARY: i32 = 3;
pub const LC_NUMERIC: i32 = 4;
pub const LC_TIME: i32 = 5;

/// `struct lconv` (with the wide fields both runtimes have).
#[repr(C)]
pub struct Lconv {
    decimal_point: *const u8,
    thousands_sep: *const u8,
    grouping: *const u8,
    int_curr_symbol: *const u8,
    currency_symbol: *const u8,
    mon_decimal_point: *const u8,
    mon_thousands_sep: *const u8,
    mon_grouping: *const u8,
    positive_sign: *const u8,
    negative_sign: *const u8,
    chars: [u8; 8],
    w_decimal_point: *const u16,
    w_thousands_sep: *const u16,
    w_int_curr_symbol: *const u16,
    w_currency_symbol: *const u16,
    w_mon_decimal_point: *const u16,
    w_mon_thousands_sep: *const u16,
    w_positive_sign: *const u16,
    w_negative_sign: *const u16,
}

/// What one category is set to.
#[derive(Clone)]
struct Cat {
    /// None: the C locale.
    info: Option<&'static Info>,
    cp: u32,
    name: Vec<u16>,
    /// The UCRT's name for it (empty for C).
    locale_name: Vec<u16>,
}

impl Cat {
    fn c() -> Cat {
        Cat { info: None, cp: 0, name: alloc::vec![u16::from(b'C')], locale_name: Vec::new() }
    }
    fn from(r: rl::Resolved) -> Cat {
        Cat { info: r.info, cp: r.cp, name: r.name, locale_name: r.locale_name }
    }
}

/// A complete locale.
pub struct Locale {
    cats: [Cat; 6],
    /// LC_CTYPE's code page (0: C).
    pub ctype_cp: u32,
    /// Class bits for -128..=255, at index `c + 128`.
    pub pctype: [u16; 384],
    pub upper: [u8; 256],
    pub lower: [u8; 256],
    /// LC_COLLATE: the sort table and code page; None in the C locale.
    pub collate: Option<(Table, u32)>,
    /// LC_NUMERIC's decimal point (narrow and wide).
    pub decimal_point: u8,
    pub w_decimal_point: u16,
    lconv: Lconv,
    /// What `setlocale` answers, per category (0: LC_ALL), NUL-terminated.
    names: [Vec<u8>; 6],
    wnames: [Vec<u16>; 6],
    /// LCIDs per category (msvcrt's `___lc_handle_func`).
    pub handles: [u32; 6],
    /// The UCRT's `___lc_locale_name_func` (null for C).
    locale_names: [*const u16; 6],
    /// Storage behind the pointers above.
    _text: Vec<Vec<u8>>,
    _wtext: Vec<Vec<u16>>,
}

// SAFETY: a locale never changes once built; its pointers point into it.
unsafe impl Sync for Locale {}
unsafe impl Send for Locale {}

fn nul8(v: &[u8]) -> Vec<u8> {
    v.iter().copied().chain([0]).collect()
}

fn nul16(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

impl Locale {
    fn build(cats: [Cat; 6]) -> Box<Locale> {
        let ct = &cats[LC_CTYPE as usize];
        let mut pctype = [0u16; 384];
        let (mut upper, mut lower) = ([0u8; 256], [0u8; 256]);
        for b in 0..256 {
            upper[b] = crate::ctype::upper(b as i32) as u8;
            lower[b] = crate::ctype::lower(b as i32) as u8;
            pctype[128 + b] = crate::ctype::_ctype[b + 1];
        }
        if ct.info.is_some() {
            let t = rl::ctype_table(ct.cp);
            pctype[128..].copy_from_slice(&t);
            // Signed characters: the entries of 128-255 again, except EOF
            // (-1), which has no class in either runtime.
            for c in 0..127 {
                pctype[c] = t[c + 128];
            }
            upper = rl::case_map(ct.cp, true);
            lower = rl::case_map(ct.cp, false);
        }
        let co = &cats[LC_COLLATE as usize];
        let collate = co.info.map(|i| (i.table, co.cp));

        let mut text: Vec<Vec<u8>> = Vec::new();
        let mut wtext: Vec<Vec<u16>> = Vec::new();
        let mut keep8 = |v: Vec<u8>| -> *const u8 {
            text.push(v);
            text.last().unwrap().as_ptr()
        };
        let mut keep16 = |v: Vec<u16>| -> *const u16 {
            wtext.push(v);
            wtext.last().unwrap().as_ptr()
        };
        let num = &cats[LC_NUMERIC as usize];
        let mon = &cats[LC_MONETARY as usize];
        let n8 = |c: &Cat, s: &str| nul8(&rl::narrow(s, c.cp));
        let (dp, ts, grp) = match num.info {
            Some(i) => (i.numeric.decimal_point, i.numeric.thousands_sep, i.numeric.grouping),
            None => (".", "", &[][..]),
        };
        let decimal_point = rl::narrow(dp, num.cp.max(1252)).first().copied().unwrap_or(b'.');
        let w_decimal_point = dp.encode_utf16().next().unwrap_or(u16::from(b'.'));
        let lconv = match mon.info {
            Some(i) => {
                let m = &i.monetary;
                Lconv {
                    decimal_point: keep8(n8(num, dp)),
                    thousands_sep: keep8(n8(num, ts)),
                    grouping: keep8(nul8(grp)),
                    int_curr_symbol: keep8(n8(mon, m.int_curr_symbol)),
                    currency_symbol: keep8(n8(mon, m.currency_symbol)),
                    mon_decimal_point: keep8(n8(mon, m.mon_decimal_point)),
                    mon_thousands_sep: keep8(n8(mon, m.mon_thousands_sep)),
                    mon_grouping: keep8(nul8(m.mon_grouping)),
                    positive_sign: keep8(n8(mon, m.positive_sign)),
                    negative_sign: keep8(n8(mon, m.negative_sign)),
                    chars: [m.int_frac_digits, m.frac_digits, m.signs[0], m.signs[1], m.signs[2], m.signs[3], m.signs[4], m.signs[5]],
                    w_decimal_point: keep16(nul16(dp)),
                    w_thousands_sep: keep16(nul16(ts)),
                    w_int_curr_symbol: keep16(nul16(m.int_curr_symbol)),
                    w_currency_symbol: keep16(nul16(m.currency_symbol)),
                    w_mon_decimal_point: keep16(nul16(m.mon_decimal_point)),
                    w_mon_thousands_sep: keep16(nul16(m.mon_thousands_sep)),
                    w_positive_sign: keep16(nul16(m.positive_sign)),
                    w_negative_sign: keep16(nul16(m.negative_sign)),
                }
            }
            None => Lconv {
                decimal_point: keep8(n8(num, dp)),
                thousands_sep: keep8(n8(num, ts)),
                grouping: keep8(nul8(grp)),
                int_curr_symbol: keep8(alloc::vec![0]),
                currency_symbol: keep8(alloc::vec![0]),
                mon_decimal_point: keep8(alloc::vec![0]),
                mon_thousands_sep: keep8(alloc::vec![0]),
                mon_grouping: keep8(alloc::vec![0]),
                positive_sign: keep8(alloc::vec![0]),
                negative_sign: keep8(alloc::vec![0]),
                chars: [CHAR_MAX.load(Ordering::Relaxed); 8],
                w_decimal_point: keep16(nul16(dp)),
                w_thousands_sep: keep16(nul16(ts)),
                w_int_curr_symbol: keep16(alloc::vec![0]),
                w_currency_symbol: keep16(alloc::vec![0]),
                w_mon_decimal_point: keep16(alloc::vec![0]),
                w_mon_thousands_sep: keep16(alloc::vec![0]),
                w_positive_sign: keep16(alloc::vec![0]),
                w_negative_sign: keep16(alloc::vec![0]),
            },
        };

        let mut names: [Vec<u8>; 6] = Default::default();
        let mut wnames: [Vec<u16>; 6] = Default::default();
        for k in 1..6 {
            wnames[k] = cats[k].name.iter().copied().chain([0]).collect();
        }
        let same = (2..6).all(|k| cats[k].name == cats[1].name);
        wnames[0] = if same {
            wnames[1].clone()
        } else {
            let mut all = Vec::new();
            for k in 1..6 {
                if k > 1 {
                    all.push(u16::from(b';'));
                }
                all.extend(rl::CATEGORY_NAMES[k].encode_utf16());
                all.push(u16::from(b'='));
                all.extend_from_slice(&cats[k].name);
            }
            all.push(0);
            all
        };
        for k in 0..6 {
            names[k] = wnames[k].iter().map(|&c| opos_rtl::nls::wide_to_sb(1252, c).unwrap_or(b'?')).collect();
        }
        let mut handles = [0u32; 6];
        let mut locale_names = [core::ptr::null::<u16>(); 6];
        for k in 1..6 {
            if let Some(i) = cats[k].info {
                handles[k] = i.lcid;
                locale_names[k] = keep16(cats[k].locale_name.iter().copied().chain([0]).collect());
            }
        }
        Box::new(Locale {
            ctype_cp: ct.cp,
            pctype,
            upper,
            lower,
            collate,
            decimal_point,
            w_decimal_point,
            lconv,
            names,
            wnames,
            handles,
            locale_names,
            _text: text,
            _wtext: wtext,
            cats,
        })
    }

    fn c() -> Box<Locale> {
        Locale::build([Cat::c(), Cat::c(), Cat::c(), Cat::c(), Cat::c(), Cat::c()])
    }

    /// The `_pctype` view: entry 0 is character 0.
    pub fn pctype_ptr(&self) -> *const u16 {
        self.pctype[128..].as_ptr()
    }

    /// The class bits of `c` as the `is*` functions see them.
    pub fn bits(&self, c: i32) -> u16 {
        if (-128..=255).contains(&c) { self.pctype[(c + 128) as usize] } else { 0 }
    }

    /// LC_TIME: the names and pictures, and the code page narrow text is
    /// in; None in the C locale.
    pub fn time(&self) -> Option<(&'static opos_rtl::time::names::Times, u32)> {
        let time = &self.cats[LC_TIME as usize];
        time.info.map(|i| (opos_rtl::time::names::of(Some(i)), time.cp))
    }

    pub fn is_c_ctype(&self) -> bool {
        self.ctype_cp == 0
    }
}

/// What the C locale's `lconv` has in fields that are not available: the
/// program's CHAR_MAX.
static CHAR_MAX: AtomicU8 = AtomicU8::new(127);

/// The current locale.
static CURRENT: AtomicPtr<Locale> = AtomicPtr::new(core::ptr::null_mut());
static LOCK: sys::Lock = sys::Lock::new();

/// The current locale (the C locale until `setlocale` changes it).
pub fn current() -> &'static Locale {
    let p = CURRENT.load(Ordering::Acquire);
    if !p.is_null() {
        // SAFETY: locales are never freed once current.
        return unsafe { &*p };
    }
    let c = Box::into_raw(Locale::c());
    match CURRENT.compare_exchange(core::ptr::null_mut(), c, Ordering::AcqRel, Ordering::Acquire) {
        // SAFETY: just published.
        Ok(_) => unsafe { &*c },
        Err(other) => {
            // SAFETY: ours, never published.
            drop(unsafe { Box::from_raw(c) });
            // SAFETY: as above.
            unsafe { &*other }
        }
    }
}

/// msvcrt's data exports of the LC_CTYPE and LC_COLLATE code pages.
#[unsafe(no_mangle)]
pub static __lc_codepage: AtomicI32 = AtomicI32::new(0);
#[unsafe(no_mangle)]
pub static __lc_collate_cp: AtomicI32 = AtomicI32::new(0);

/// Set once a category was set to anything but "C": both runtimes then
/// take a slower path in `toupper` and `tolower` that maps values outside
/// 0..=255 by the ANSI code page even in the C locale (the UCRT leaves EOF
/// alone).
pub static CHANGED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

fn publish(l: Box<Locale>) -> &'static Locale {
    let l: &'static Locale = Box::leak(l);
    if l.cats.iter().skip(1).any(|c| c.info.is_some()) {
        CHANGED.store(true, Ordering::Relaxed);
    }
    CURRENT.store(l as *const Locale as *mut Locale, Ordering::Release);
    // SAFETY: programs read `_pctype` as a plain pointer.
    unsafe { crate::ctype::_pctype = l.pctype_ptr() };
    __lc_codepage.store(l.ctype_cp as i32, Ordering::Relaxed);
    __lc_collate_cp.store(l.collate.map_or(0, |(_, cp)| cp) as i32, Ordering::Relaxed);
    l
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetUserDefaultLocaleName(buf: *mut u16, n: i32) -> i32;
}

/// The user's default locale (en-US when it is one OpOS has no data for).
fn user_default() -> &'static Info {
    let mut buf = [0u16; 85];
    // SAFETY: a valid buffer.
    let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    let name = &buf[..(n.max(1) - 1) as usize];
    rl::by_name(name).unwrap_or(&rl::LOCALES[0])
}

fn flavour() -> Flavour {
    if state::ucrt() { Flavour::Ucrt } else { Flavour::Msvcrt }
}

fn resolve(name: &[u16]) -> Option<Cat> {
    // SAFETY: GetACP has no preconditions.
    let acp = unsafe { sys::GetACP() };
    rl::resolve(name, flavour(), user_default(), acp).map(Cat::from)
}

/// The categories of `base` after setting category `cat` to `name`; None
/// if nothing could be set.
fn apply(base: &[Cat; 6], cat: i32, name: &[u16]) -> Option<[Cat; 6]> {
    let mut cats = base.clone();
    if cat == LC_ALL {
        if let Some(parts) = rl::composite(name) {
            let mut any = false;
            for (k, part) in parts.iter().enumerate().skip(1) {
                if let Some(c) = part.and_then(resolve) {
                    cats[k] = c;
                    any = true;
                }
            }
            return any.then_some(cats);
        }
        let c = resolve(name)?;
        for slot in cats.iter_mut().skip(1) {
            *slot = c.clone();
        }
        return Some(cats);
    }
    cats[cat as usize] = resolve(name)?;
    Some(cats)
}

fn set(cat: i32, name: Option<&[u16]>) -> Option<&'static Locale> {
    if !(LC_ALL..=LC_TIME).contains(&cat) {
        set_errno(EINVAL);
        return None;
    }
    let Some(name) = name else { return Some(current()) };
    LOCK.with(|| {
        let cats = apply(&current().cats, cat, name)?;
        Some(publish(Locale::build(cats)))
    })
}

/// A NUL-terminated narrow name as UTF-16 (the ANSI code page).
///
/// # Safety
/// `s` is a NUL-terminated string.
unsafe fn widen(s: *const u8) -> Vec<u16> {
    // SAFETY: the caller's contract.
    unsafe { sys::cstr(s) }.iter().map(|&b| opos_rtl::nls::sb_to_wide(1252, b)).collect()
}

/// # Safety
/// `s` is a NUL-terminated wide string.
unsafe fn wide_slice<'a>(s: *const u16) -> &'a [u16] {
    let mut n = 0;
    // SAFETY: the caller's contract.
    while unsafe { *s.add(n) } != 0 {
        n += 1;
    }
    // SAFETY: as above.
    unsafe { core::slice::from_raw_parts(s, n) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn setlocale(category: i32, name: *const c_char) -> *const c_char {
    // SAFETY: the caller's string.
    let w = (!name.is_null()).then(|| unsafe { widen(name.cast()) });
    match set(category, w.as_deref()) {
        Some(l) => l.names[category as usize].as_ptr().cast(),
        None => core::ptr::null(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wsetlocale(category: i32, name: *const u16) -> *const u16 {
    // SAFETY: the caller's string.
    let w = (!name.is_null()).then(|| unsafe { wide_slice(name) });
    match set(category, w) {
        Some(l) => l.wnames[category as usize].as_ptr(),
        None => core::ptr::null(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn localeconv() -> *const Lconv {
    &current().lconv
}

/// `__lconv_init`: programs whose `char` is unsigned call it at start-up;
/// what is not available in `localeconv`'s answer is then 255.
#[unsafe(no_mangle)]
pub extern "C" fn __lconv_init() -> i32 {
    LOCK.with(|| {
        CHAR_MAX.store(255, Ordering::Relaxed);
        publish(Locale::build(current().cats.clone()));
    });
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn ___lc_codepage_func() -> u32 {
    current().ctype_cp
}

#[unsafe(no_mangle)]
pub extern "C" fn ___lc_collate_cp_func() -> u32 {
    current().collate.map_or(0, |(_, cp)| cp)
}

#[unsafe(no_mangle)]
pub extern "C" fn ___lc_handle_func() -> *const u32 {
    current().handles.as_ptr()
}

/// `___lc_locale_name_func`: the UCRT's names of the categories (six wide
/// strings; null for those in the C locale).
#[unsafe(no_mangle)]
pub extern "C" fn ___lc_locale_name_func() -> *const *const u16 {
    current().locale_names.as_ptr()
}

#[unsafe(no_mangle)]
pub static __mb_cur_max: i32 = 1;

#[unsafe(no_mangle)]
pub extern "C" fn ___mb_cur_max_func() -> i32 {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn ___mb_cur_max_l_func(_locale: *const LocaleT) -> i32 {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn __p___mb_cur_max() -> *const i32 {
    &__mb_cur_max
}

/// `_ENABLE_PER_THREAD_LOCALE` (1) or `_DISABLE_PER_THREAD_LOCALE` (2);
/// 2 by default. Only recorded: the locale is the same in every thread.
static THREAD_LOCALE: AtomicI32 = AtomicI32::new(2);

#[unsafe(no_mangle)]
pub extern "C" fn _configthreadlocale(kind: i32) -> i32 {
    match kind {
        0 => THREAD_LOCALE.load(Ordering::Relaxed),
        1 | 2 => THREAD_LOCALE.swap(kind, Ordering::Relaxed),
        -1 => THREAD_LOCALE.swap(2, Ordering::Relaxed),
        _ => {
            set_errno(EINVAL);
            -1
        }
    }
}

// -------------------------------------------------------------- _locale_t ----

/// A `_locale_t`: the two pointers headers know, then OpOS's locale.
#[repr(C)]
pub struct LocaleT {
    locinfo: *mut u8,
    mbcinfo: *mut u8,
    locale: *const Locale,
    /// The locale was made for this object (and goes with it).
    owned: bool,
}

const INFO_SIZE: usize = 512;

/// The `locinfo` block. UCRT: `_locale_pctype`, `_locale_mb_cur_max`,
/// `_locale_lc_codepage`. msvcrt (`threadlocinfo`): refcount, code pages,
/// LCIDs, LC_IDs, the category names, then `lc_clike`, `mb_cur_max`, the
/// lconv and the class and case tables, where MinGW's macros read them.
fn locinfo(l: &Locale) -> *mut u8 {
    let p = crate::heap::alloc(INFO_SIZE, true);
    if p.is_null() {
        return p;
    }
    let put32 = |off: usize, v: u32| unsafe { (p.add(off) as *mut u32).write_unaligned(v) };
    let put_ptr = |off: usize, v: usize| unsafe { (p.add(off) as *mut usize).write_unaligned(v) };
    let collate_cp = l.collate.map_or(0, |(_, cp)| cp);
    if state::ucrt() {
        put_ptr(0, l.pctype_ptr() as usize);
        put32(8, 1);
        put32(12, l.ctype_cp);
    } else {
        put32(0, 1);
        put32(4, l.ctype_cp);
        put32(8, collate_cp);
        for k in 0..6 {
            put32(12 + 4 * k, l.handles[k]);
            // LC_ID: language, country, code page.
            let lang = l.handles[k] as u16;
            let cp = if k == LC_COLLATE as usize { collate_cp } else { l.cats[k].cp };
            // SAFETY: inside the block.
            unsafe {
                (p.add(36 + 6 * k) as *mut [u16; 3]).write_unaligned([lang, lang, cp as u16]);
            }
            put_ptr(72 + 32 * k, l.names[k].as_ptr() as usize);
        }
        put32(264, u32::from(l.is_c_ctype()));
        put32(268, 1);
        put_ptr(296, &l.lconv as *const Lconv as usize);
        put_ptr(320, l.pctype_ptr() as usize);
        put_ptr(328, l.lower.as_ptr() as usize);
        put_ptr(336, l.upper.as_ptr() as usize);
    }
    p
}

fn handle(l: &'static Locale, owned: bool) -> *mut LocaleT {
    let info = locinfo(l);
    let mbc = crate::heap::alloc(INFO_SIZE, true);
    if info.is_null() || mbc.is_null() {
        // SAFETY: blocks from heap::alloc (or null).
        unsafe {
            crate::heap::free(info);
            crate::heap::free(mbc);
        }
        return core::ptr::null_mut();
    }
    // SAFETY: a zeroed block of INFO_SIZE bytes: refcount, code page.
    unsafe {
        (mbc as *mut u32).write(1);
        (mbc.add(4) as *mut u32).write(l.ctype_cp);
    }
    Box::into_raw(Box::new(LocaleT { locinfo: info, mbcinfo: mbc, locale: l, owned }))
}

/// The locale a `_locale_t` names (the current one for null).
pub fn of(h: *const LocaleT) -> &'static Locale {
    if h.is_null() {
        return current();
    }
    // SAFETY: a handle made by `handle`.
    unsafe { &*(*h).locale }
}

fn create(category: i32, name: Option<&[u16]>) -> *mut LocaleT {
    if !(LC_ALL..=LC_TIME).contains(&category) {
        set_errno(EINVAL);
        return core::ptr::null_mut();
    }
    let Some(name) = name else { return core::ptr::null_mut() };
    let base = [Cat::c(), Cat::c(), Cat::c(), Cat::c(), Cat::c(), Cat::c()];
    match apply(&base, category, name) {
        Some(cats) => handle(Box::leak(Locale::build(cats)), true),
        None => core::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _create_locale(category: i32, name: *const c_char) -> *mut LocaleT {
    // SAFETY: the caller's string.
    let w = (!name.is_null()).then(|| unsafe { widen(name.cast()) });
    create(category, w.as_deref())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wcreate_locale(category: i32, name: *const u16) -> *mut LocaleT {
    // SAFETY: the caller's string.
    let w = (!name.is_null()).then(|| unsafe { wide_slice(name) });
    create(category, w)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __create_locale(category: i32, name: *const c_char) -> *mut LocaleT {
    // SAFETY: forwarded.
    unsafe { _create_locale(category, name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _free_locale(h: *mut LocaleT) {
    if h.is_null() {
        return;
    }
    // SAFETY: a handle made by `handle`.
    let t = unsafe { Box::from_raw(h) };
    // SAFETY: the handle's blocks.
    unsafe {
        crate::heap::free(t.locinfo);
        crate::heap::free(t.mbcinfo);
    }
    if t.owned {
        // SAFETY: made for this handle and never published.
        drop(unsafe { Box::from_raw(t.locale as *mut Locale) });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __free_locale(h: *mut LocaleT) {
    // SAFETY: forwarded.
    unsafe { _free_locale(h) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_current_locale() -> *mut LocaleT {
    handle(current(), false)
}

#[unsafe(no_mangle)]
pub extern "C" fn __get_current_locale() -> *mut LocaleT {
    _get_current_locale()
}

// ------------------------------------------------------------ conversion ----

impl Locale {
    /// The character of byte `b` (LC_CTYPE).
    pub fn mb_to_wide(&self, b: u8) -> u16 {
        if self.ctype_cp == 0 { u16::from(b) } else { opos_rtl::nls::sb_to_wide(self.ctype_cp, b) }
    }

    /// The byte of character `w`, if it has one (LC_CTYPE; in a locale with
    /// Windows's best fit).
    pub fn wide_to_mb(&self, w: u16) -> Option<u8> {
        if self.ctype_cp == 0 { u8::try_from(w).ok() } else { rl::best_fit(self.ctype_cp, w) }
    }
}

/// A locale as the formatting and scanning engines see it.
pub struct Conv<'a>(pub &'a Locale);

impl opos_rtl::fmt::Convert for Conv<'_> {
    /// A character without a byte sets errno, also where printf only leaves
    /// it out (`%lc`; measured in both runtimes).
    fn wide_to_narrow(&self, c: u16, out: &mut [u8; 8]) -> Option<usize> {
        let Some(b) = self.0.wide_to_mb(c) else {
            set_errno(EILSEQ);
            return None;
        };
        out[0] = b;
        Some(1)
    }
    fn narrow_to_wide(&self, bytes: &[u8]) -> Option<(usize, u16)> {
        bytes.first().map(|&b| (1, self.0.mb_to_wide(b)))
    }
}

impl opos_rtl::scan::Locale for Conv<'_> {
    fn is_space(&self, c: u32) -> bool {
        c <= 0xFF && self.0.bits(c as i32) & crate::ctype::SPACE != 0
    }
    fn is_c(&self) -> bool {
        self.0.ctype_cp == 0
    }
}
