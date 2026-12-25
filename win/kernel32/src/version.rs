//! The Windows version programs see, and the questions about it.
//!
//! GetVersion, GetVersionEx and VerifyVersionInfo answer the truth only to a
//! program whose manifest names Windows 10 (which stands for 11 too); 6.3 if
//! it names Windows 8.1, and 6.2 to all others, as Windows does
//! (k32man10.c, k32man81.c). ntdll's RtlGetVersion tells everybody the truth.
//! A manifest in a file beside the program is not read.
//!
//! Measured on Windows 11 (k32ver.c): VerifyVersionInfo compares the major
//! and minor version and the service pack as one number, whose parts count
//! only up to the first that differs; the condition is that of the first
//! part, or of the next as long as they are VER_EQUAL. The build, platform,
//! product type and suites are looked at each for itself. VerLanguageName
//! cuts a name that is too long (k32query.c).

use crate::error::{GetLastError, SetLastError};
use crate::out::ERROR_INSUFFICIENT_BUFFER;
use crate::resource::{FindResourceW, LoadResource, SizeofResource};
use core::cmp::Ordering;
use core::sync::atomic::{self, AtomicU32};
use opos_rtl::condition;
use opos_rtl::locale::by_lcid;
use opos_rtl::manifest::{Known, newest_known};
use opos_winabi::peb as P;

const ERROR_BAD_ARGUMENTS: u32 = 160;
const ERROR_OLD_WIN_VERSION: u32 = 1150;

const VER_PLATFORM_WIN32_NT: u32 = 2;
const VER_SUITE_SINGLEUSERTS: u16 = 0x100;
const VER_NT_WORKSTATION: u8 = 1;

const VER_MINORVERSION: u32 = 0x1;
const VER_MAJORVERSION: u32 = 0x2;
const VER_BUILDNUMBER: u32 = 0x4;
const VER_PLATFORMID: u32 = 0x8;
const VER_SERVICEPACKMINOR: u32 = 0x10;
const VER_SERVICEPACKMAJOR: u32 = 0x20;
const VER_SUITENAME: u32 = 0x40;
const VER_PRODUCT_TYPE: u32 = 0x80;

const VER_EQUAL: u64 = 1;
const VER_GREATER: u64 = 2;
const VER_GREATER_EQUAL: u64 = 3;
const VER_LESS: u64 = 4;
const VER_LESS_EQUAL: u64 = 5;
const VER_AND: u64 = 6;
const VER_OR: u64 = 7;

/// OSVERSIONINFOEXA (`C` = `u8`) or OSVERSIONINFOEXW (`u16`); without what
/// follows `csd` it is OSVERSIONINFO.
#[repr(C)]
pub struct OsVersionInfo<C> {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
    csd: [C; 128],
    sp_major: u16,
    sp_minor: u16,
    suite: u16,
    product_type: u8,
    reserved: u8,
}

const _: () = assert!(size_of::<OsVersionInfo<u8>>() == 156 && size_of::<OsVersionInfo<u16>>() == 284);
/// What OSVERSIONINFOEX has more than OSVERSIONINFO.
const EXTENSION: usize = 8;

/// # Safety
/// `info` is an OSVERSIONINFO or OSVERSIONINFOEX, as its size says.
unsafe fn version<C: Copy + Default>(info: *mut OsVersionInfo<C>) -> i32 {
    // SAFETY: the caller's contract; the extension is written only if the
    // size has it.
    unsafe {
        let size = (*info).size as usize;
        let extended = size == size_of::<OsVersionInfo<C>>();
        if !extended && size != size_of::<OsVersionInfo<C>>() - EXTENSION {
            SetLastError(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        ((*info).major, (*info).minor, (*info).build) = told();
        (*info).platform = VER_PLATFORM_WIN32_NT;
        (*info).csd = [C::default(); 128];
        if extended {
            (*info).sp_major = 0;
            (*info).sp_minor = 0;
            (*info).suite = VER_SUITE_SINGLEUSERTS;
            (*info).product_type = VER_NT_WORKSTATION;
            (*info).reserved = 0;
        }
    }
    1
}

/// # Safety
/// `info` is an OSVERSIONINFOW or OSVERSIONINFOEXW with its size set.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVersionExW(info: *mut OsVersionInfo<u16>) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { version(info) }
}

/// # Safety
/// `info` is an OSVERSIONINFOA or OSVERSIONINFOEXA with its size set.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVersionExA(info: *mut OsVersionInfo<u8>) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { version(info) }
}

/// The program's manifest.
fn manifest() -> &'static [u8] {
    const RT_MANIFEST: *const u16 = core::ptr::without_provenance(24);
    const CREATEPROCESS_MANIFEST: *const u16 = core::ptr::without_provenance(1);
    let error = GetLastError();
    let found = FindResourceW(0, CREATEPROCESS_MANIFEST, RT_MANIFEST);
    let (at, size) = if found == 0 { (0, 0) } else { (LoadResource(0, found), SizeofResource(0, found)) };
    // A program without one does not hear of it.
    SetLastError(error);
    if at == 0 {
        return &[];
    }
    // SAFETY: a resource of that size, in the program's image, which stays.
    unsafe { core::slice::from_raw_parts(at as *const u8, size as usize) }
}

/// The version the program is told: the major and minor number in the low
/// bytes, the build above.
#[unsafe(no_mangle)]
pub extern "system" fn GetVersion() -> u32 {
    /// The answer; 0 before the manifest is read.
    static VERSION: AtomicU32 = AtomicU32::new(0);
    let known = VERSION.load(atomic::Ordering::Relaxed);
    if known != 0 {
        return known;
    }
    let (major, minor, build) = match newest_known(manifest()) {
        Known::Windows10 => (P::OS_MAJOR, P::OS_MINOR, u32::from(P::OS_BUILD)),
        Known::Windows81 => (6, 3, 9600),
        Known::Windows8 => (6, 2, 9200),
    };
    let version = build << 16 | minor << 8 | major;
    VERSION.store(version, atomic::Ordering::Relaxed);
    version
}

/// The major and minor version and the build the program is told.
fn told() -> (u32, u32, u32) {
    let version = GetVersion();
    (version & 0xFF, version >> 8 & 0xFF, version >> 16)
}

/// Adds the condition for `what` (the highest VER_ bit counts) to `mask`.
#[unsafe(no_mangle)]
pub extern "system" fn VerSetConditionMask(mask: u64, what: u32, condition: u8) -> u64 {
    condition::add(mask, what, condition)
}

/// Whether `order` (this system's version to the asked one) is what
/// `condition` wants. The suites' conditions, and none, are VER_EQUAL here.
fn holds(condition: u64, order: Ordering) -> bool {
    match condition {
        VER_GREATER => order.is_gt(),
        VER_GREATER_EQUAL => order.is_ge(),
        VER_LESS => order.is_lt(),
        VER_LESS_EQUAL => order.is_le(),
        _ => order.is_eq(),
    }
}

/// Whether the suites this system has are what is wanted of `asked`.
fn suites_hold(condition: u64, asked: u16) -> bool {
    match condition {
        VER_AND => VER_SUITE_SINGLEUSERTS & asked == asked,
        VER_OR => asked == 0 || VER_SUITE_SINGLEUSERTS & asked != 0,
        _ => holds(condition, VER_SUITE_SINGLEUSERTS.cmp(&asked)),
    }
}

/// # Safety
/// `info` is an OSVERSIONINFOEX.
unsafe fn verify<C>(info: *const OsVersionInfo<C>, what: u32, mask: u64) -> i32 {
    if what == 0 {
        SetLastError(ERROR_BAD_ARGUMENTS);
        return 0;
    }
    // SAFETY: the caller's contract.
    let asked = unsafe { &*info };
    let (major, minor, build) = told();
    let mut wanted = VER_EQUAL;
    let mut order = Ordering::Equal;
    for (part, ours, theirs) in [
        (VER_MAJORVERSION, major, asked.major),
        (VER_MINORVERSION, minor, asked.minor),
        (VER_SERVICEPACKMAJOR, 0, u32::from(asked.sp_major)),
        (VER_SERVICEPACKMINOR, 0, u32::from(asked.sp_minor)),
    ] {
        if what & part != 0 && order.is_eq() {
            if wanted == VER_EQUAL {
                wanted = condition::of(mask, part);
            }
            order = ours.cmp(&theirs);
        }
    }
    let alone = |part: u32, order: Ordering| what & part == 0 || holds(condition::of(mask, part), order);
    let ok = holds(wanted, order)
        && alone(VER_BUILDNUMBER, build.cmp(&asked.build))
        && alone(VER_PLATFORMID, VER_PLATFORM_WIN32_NT.cmp(&asked.platform))
        && alone(VER_PRODUCT_TYPE, VER_NT_WORKSTATION.cmp(&asked.product_type))
        && (what & VER_SUITENAME == 0 || suites_hold(condition::of(mask, VER_SUITENAME), asked.suite));
    if !ok {
        SetLastError(ERROR_OLD_WIN_VERSION);
    }
    i32::from(ok)
}

/// # Safety
/// `info` is an OSVERSIONINFOEXW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerifyVersionInfoW(info: *const OsVersionInfo<u16>, what: u32, mask: u64) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { verify(info, what, mask) }
}

/// # Safety
/// `info` is an OSVERSIONINFOEXA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerifyVersionInfoA(info: *const OsVersionInfo<u8>, what: u32, mask: u64) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { verify(info, what, mask) }
}

// ------------------------------------------------------------- names ----

/// The name of a language as a file's version information gives it.
fn language_name(language: u32) -> alloc::string::String {
    /// What is said of a number that is no language's.
    const NEUTRAL: &str = "Language Neutral";
    const INVARIANT: u16 = 0x7F;
    // LANG_NEUTRAL with SUBLANG_DEFAULT, SUBLANG_SYS_DEFAULT: the user's.
    const USER: u16 = 0x400;
    const SYSTEM: u16 = 0x800;
    const ENGLISH_US: u32 = 0x409;
    const SPANISH_MODERN: u16 = 0xC0A;
    let id = language as u16;
    let of = |lcid: u32| by_lcid(lcid).map_or(NEUTRAL.into(), |l| alloc::format!("{} ({})", l.language, l.country));
    match id {
        0 => NEUTRAL.into(),
        INVARIANT => "Invariant Language (Invariant Country)".into(),
        USER => "Process Default Language".into(),
        SYSTEM => of(ENGLISH_US),
        SPANISH_MODERN => "Spanish (Spain, International Sort)".into(),
        // Without a country: the language alone.
        1..0x400 => by_lcid(u32::from(id) | 0x400).map_or(NEUTRAL.into(), |l| l.language.into()),
        _ => of(id.into()),
    }
}

/// Gives as much of a name as fits, and its length.
///
/// # Safety
/// `out` is null or has `size` units.
unsafe fn give_name<T: Copy + Default>(name: &[T], out: *mut T, size: u32) -> u32 {
    if out.is_null() || size == 0 {
        return 0;
    }
    let n = name.len().min(size as usize - 1);
    // SAFETY: `n` units and the NUL fit.
    unsafe {
        core::ptr::copy_nonoverlapping(name.as_ptr(), out, n);
        out.add(n).write(T::default());
    }
    n as u32
}

/// # Safety
/// `out` is null or has `size` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerLanguageNameW(language: u32, out: *mut u16, size: u32) -> u32 {
    let name: alloc::vec::Vec<u16> = language_name(language).encode_utf16().collect();
    // SAFETY: the caller's contract.
    unsafe { give_name(&name, out, size) }
}

/// # Safety
/// `out` is null or has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerLanguageNameA(language: u32, out: *mut u8, size: u32) -> u32 {
    // The names are ASCII.
    // SAFETY: the caller's contract.
    unsafe { give_name(language_name(language).as_bytes(), out, size) }
}

/// The edition that a program written for version `major`.`minor` knows; none
/// existed before version 6.
///
/// # Safety
/// `product` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProductInfo(major: u32, _minor: u32, _sp_major: u32, _sp_minor: u32, product: *mut u32) -> i32 {
    const PRODUCT_PROFESSIONAL: u32 = 0x30;
    if product.is_null() {
        return 0;
    }
    let known = major >= 6;
    // SAFETY: the caller's contract.
    unsafe { product.write_unaligned(if known { PRODUCT_PROFESSIONAL } else { 0 }) };
    known.into()
}
