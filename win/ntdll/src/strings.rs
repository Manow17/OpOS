//! Counted strings: making, copying, converting and comparing them.
//!
//! Measured on Windows 11 (k32ntstr.c):
//!
//! * What a converting function allocates, RtlFreeUnicodeString and
//!   RtlFreeAnsiString free. Given a buffer instead, only
//!   RtlUnicodeStringToAnsiString fills one that is too short.
//! * RtlCopyUnicodeString cuts what does not fit; the appending functions
//!   change nothing then. All end the string with a NUL if there is room.
//! * The case is that of the invariant locale, one character at a time.

use crate::heap::{RtlAllocateHeap, RtlFreeHeap};
use crate::ldr::UnicodeString;
use crate::teb::process_heap;
use alloc::vec::Vec;
use opos_rtl::nls;

const STATUS_SUCCESS: i32 = 0;
const STATUS_BUFFER_OVERFLOW: i32 = 0x8000_0005u32 as i32;
const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
const STATUS_NO_MEMORY: i32 = 0xC000_0017u32 as i32;
const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
const STATUS_INVALID_PARAMETER_2: i32 = 0xC000_00F0u32 as i32;
const STATUS_NAME_TOO_LONG: i32 = 0xC000_0106u32 as i32;

/// The most characters a UNICODE_STRING and an ANSI_STRING hold before a NUL.
pub(crate) const MOST_UNITS: usize = 0x7FFE;
const MOST_BYTES: usize = 0xFFFE;

/// ANSI_STRING.
#[repr(C)]
pub struct AnsiString {
    length: u16,
    maximum: u16,
    buffer: *mut u8,
}

/// The characters of a string at `p`; none for null.
///
/// # Safety
/// `p` is null or points at a string whose buffer holds its length.
pub(crate) unsafe fn units<'a>(p: *const UnicodeString) -> &'a [u16] {
    // SAFETY: the caller's contract.
    unsafe {
        match p.as_ref() {
            Some(s) => s.units(),
            None => &[],
        }
    }
}

/// As [`units`], of an ANSI string.
///
/// # Safety
/// As [`units`].
unsafe fn bytes<'a>(p: *const AnsiString) -> &'a [u8] {
    // SAFETY: the caller's contract.
    unsafe {
        match p.as_ref() {
            Some(s) if !s.buffer.is_null() => core::slice::from_raw_parts(s.buffer, s.length.into()),
            _ => &[],
        }
    }
}

/// How many elements are before the NUL at `p`.
///
/// # Safety
/// `p` is null or ends with a NUL.
pub(crate) unsafe fn count<T: Copy + Default + PartialEq>(p: *const T) -> usize {
    if p.is_null() {
        return 0;
    }
    // SAFETY: the caller's contract.
    (0..).take_while(|&i| unsafe { p.add(i).read() } != T::default()).count()
}

/// `size` bytes of the process's heap.
fn allocate<T>(size: usize) -> *mut T {
    RtlAllocateHeap(process_heap(), 0, size).cast()
}

// ------------------------------------------------- making and freeing ----

/// # Safety
/// `out` is writable; `text` is null or ends with a NUL, and stays as long as
/// the string is used.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitUnicodeString(out: *mut UnicodeString, text: *const u16) {
    // SAFETY: the caller's contract.
    unsafe {
        let length = (count(text).min(MOST_UNITS) * 2) as u16;
        let maximum = if text.is_null() { 0 } else { length + 2 };
        out.write(UnicodeString { length, maximum, buffer: text.cast_mut() });
    }
}

/// As [`RtlInitUnicodeString`], but refuses a text that is too long.
///
/// # Safety
/// As [`RtlInitUnicodeString`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitUnicodeStringEx(out: *mut UnicodeString, text: *const u16) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        if count(text) > MOST_UNITS {
            out.write(UnicodeString { length: 0, maximum: 0, buffer: text.cast_mut() });
            return STATUS_NAME_TOO_LONG;
        }
        RtlInitUnicodeString(out, text);
    }
    STATUS_SUCCESS
}

/// # Safety
/// As [`RtlInitUnicodeString`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitAnsiString(out: *mut AnsiString, text: *const u8) {
    // SAFETY: the caller's contract.
    unsafe {
        let length = count(text).min(MOST_BYTES) as u16;
        let maximum = if text.is_null() { 0 } else { length + 1 };
        out.write(AnsiString { length, maximum, buffer: text.cast_mut() });
    }
}

/// # Safety
/// As [`RtlInitUnicodeString`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitString(out: *mut AnsiString, text: *const u8) {
    // SAFETY: the caller's contract.
    unsafe { RtlInitAnsiString(out, text) }
}

/// # Safety
/// `s` is null or a string whose buffer a function here allocated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFreeUnicodeString(s: *mut UnicodeString) {
    // SAFETY: the caller's contract.
    unsafe {
        if s.is_null() || (*s).buffer.is_null() {
            return;
        }
        RtlFreeHeap(process_heap(), 0, (*s).buffer.cast());
        s.write(UnicodeString { length: 0, maximum: 0, buffer: core::ptr::null_mut() });
    }
}

/// # Safety
/// As [`RtlFreeUnicodeString`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFreeAnsiString(s: *mut AnsiString) {
    // SAFETY: the caller's contract.
    unsafe {
        if s.is_null() || (*s).buffer.is_null() {
            return;
        }
        RtlFreeHeap(process_heap(), 0, (*s).buffer);
        s.write(AnsiString { length: 0, maximum: 0, buffer: core::ptr::null_mut() });
    }
}

/// Makes `out` a new string of `text`, with a NUL behind it if `end`.
///
/// # Safety
/// `out` is writable.
pub(crate) unsafe fn create(out: *mut UnicodeString, text: &[u16], end: bool) -> i32 {
    let length = size_of_val(text);
    let maximum = length + if end { 2 } else { 0 };
    if maximum > usize::from(u16::MAX) {
        return STATUS_INVALID_PARAMETER_2;
    }
    let buffer = allocate::<u16>(maximum);
    if buffer.is_null() {
        return STATUS_NO_MEMORY;
    }
    // SAFETY: the buffer has room for the text and the NUL if wanted.
    unsafe {
        buffer.copy_from_nonoverlapping(text.as_ptr(), text.len());
        if end {
            buffer.add(text.len()).write(0);
        }
        out.write(UnicodeString { length: length as u16, maximum: maximum as u16, buffer });
    }
    STATUS_SUCCESS
}

/// # Safety
/// `out` is writable; `text` ends with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateUnicodeString(out: *mut UnicodeString, text: *const u16) -> u8 {
    // SAFETY: the caller's contract; the text has its length.
    unsafe { (create(out, core::slice::from_raw_parts(text, count(text)), true) == STATUS_SUCCESS).into() }
}

/// # Safety
/// `out` is writable; `text` is null (an empty text) or ends with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateUnicodeStringFromAsciiz(out: *mut UnicodeString, text: *const u8) -> u8 {
    let text = if text.is_null() { c"".as_ptr().cast() } else { text };
    // SAFETY: the caller's contract; the text has its length.
    unsafe { (create(out, &widened(core::slice::from_raw_parts(text, count(text))), true) == STATUS_SUCCESS).into() }
}

/// # Safety
/// `from` is a string, `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDuplicateUnicodeString(flags: u32, from: *const UnicodeString, out: *mut UnicodeString) -> i32 {
    const NUL_TERMINATE: u32 = 1;
    const ALLOCATE_NULL_STRING: u32 = 2;
    if flags & !(NUL_TERMINATE | ALLOCATE_NULL_STRING) != 0 || flags == ALLOCATE_NULL_STRING || from.is_null() || out.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    // SAFETY: the caller's contract.
    unsafe {
        let text = units(from);
        if text.is_empty() && flags & ALLOCATE_NULL_STRING == 0 {
            out.write(UnicodeString { length: 0, maximum: 0, buffer: core::ptr::null_mut() });
            return STATUS_SUCCESS;
        }
        create(out, text, flags & NUL_TERMINATE != 0)
    }
}

// --------------------------------------------- copying and appending ----

/// Puts `text` into `out` behind its first `at` bytes, as many bytes as there
/// is room for, and a NUL if there is still room.
///
/// # Safety
/// `out` is a string with room for its maximum, `at` within it; `text` is
/// readable for `size` bytes and may overlap.
unsafe fn put(out: *mut UnicodeString, at: u16, text: *const u16, size: usize) {
    // SAFETY: the caller's contract.
    unsafe {
        let maximum = usize::from((*out).maximum);
        let size = size.min(maximum - usize::from(at));
        let end = usize::from(at) + size;
        let buffer = (*out).buffer.cast::<u8>();
        buffer.add(at.into()).copy_from(text.cast(), size);
        (*out).length = end as u16;
        if end + 2 <= maximum {
            buffer.add(end).cast::<u16>().write_unaligned(0);
        }
    }
}

/// # Safety
/// `out` is a string with room for its maximum; `from` is null or a string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCopyUnicodeString(out: *mut UnicodeString, from: *const UnicodeString) {
    // SAFETY: the caller's contract.
    unsafe {
        match from.as_ref() {
            Some(from) => put(out, 0, from.buffer, from.length.into()),
            None => (*out).length = 0,
        }
    }
}

/// Appends `size` bytes of `text` to `out`, or nothing if they do not fit.
///
/// # Safety
/// As [`put`].
unsafe fn append(out: *mut UnicodeString, text: *const u16, size: usize) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        if size == 0 {
            return STATUS_SUCCESS;
        }
        if usize::from((*out).length) + size > usize::from((*out).maximum) {
            return STATUS_BUFFER_TOO_SMALL;
        }
        put(out, (*out).length, text, size);
    }
    STATUS_SUCCESS
}

/// # Safety
/// `out` is a string with room for its maximum; `text` is null or ends with a
/// NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAppendUnicodeToString(out: *mut UnicodeString, text: *const u16) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { append(out, text, count(text) * 2) }
}

/// # Safety
/// Both are strings, `out` with room for its maximum.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAppendUnicodeStringToString(out: *mut UnicodeString, from: *const UnicodeString) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { append(out, (*from).buffer, (*from).length.into()) }
}

// ----------------------------------------------- between code pages ----

/// ANSI text as UTF-16.
fn widened(text: &[u8]) -> Vec<u16> {
    text.iter().map(|&b| nls::sb_to_wide(nls::ANSI, b)).collect()
}

/// UTF-16 text as ANSI: the nearest character for what the code page has not,
/// or a `?`.
fn narrowed(text: &[u16]) -> impl Iterator<Item = u8> {
    text.iter().map(|&c| nls::nearest_sb(nls::ANSI, c).unwrap_or(b'?'))
}

/// # Safety
/// Both are strings; `out` needs a buffer unless one is to be allocated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAnsiStringToUnicodeString(out: *mut UnicodeString, from: *const AnsiString, allocate: u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let text = widened(bytes(from));
        let size = size_of_val(&text[..]);
        if size + 2 > usize::from(u16::MAX) {
            return STATUS_INVALID_PARAMETER_2;
        }
        if allocate != 0 {
            return create(out, &text, true);
        }
        if size + 2 > usize::from((*out).maximum) {
            return STATUS_BUFFER_OVERFLOW;
        }
        put(out, 0, text.as_ptr(), size);
    }
    STATUS_SUCCESS
}

/// # Safety
/// As [`RtlAnsiStringToUnicodeString`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUnicodeStringToAnsiString(out: *mut AnsiString, from: *const UnicodeString, allocate: u8) -> i32 {
    // SAFETY: the caller's contract; no more than the maximum is written.
    unsafe {
        let text = units(from);
        if allocate != 0 {
            let buffer = self::allocate::<u8>(text.len() + 1);
            if buffer.is_null() {
                return STATUS_NO_MEMORY;
            }
            out.write(AnsiString { length: 0, maximum: text.len() as u16 + 1, buffer });
        }
        let Some(room) = (*out).maximum.checked_sub(1) else { return STATUS_BUFFER_OVERFLOW };
        let mut length = 0;
        for b in narrowed(text).take(room.into()) {
            (*out).buffer.add(length).write(b);
            length += 1;
        }
        (*out).buffer.add(length).write(0);
        (*out).length = length as u16;
        if length < text.len() { STATUS_BUFFER_OVERFLOW } else { STATUS_SUCCESS }
    }
}

/// Copies as much of `text` as `size` bytes at `out` hold, and tells how much
/// that is if `written` is not null.
///
/// # Safety
/// `out` has room for `size` bytes; `written` is null or writable.
unsafe fn fill<T: Copy>(out: *mut T, size: u32, written: *mut u32, text: &[T]) -> i32 {
    let n = text.len().min(size as usize / size_of::<T>());
    // SAFETY: the caller's contract.
    unsafe {
        out.copy_from_nonoverlapping(text.as_ptr(), n);
        if !written.is_null() {
            written.write((n * size_of::<T>()) as u32);
        }
    }
    STATUS_SUCCESS
}

/// ANSI to UTF-16; what does not fit is cut without an error.
///
/// # Safety
/// `out` has room for `size` bytes, `text` holds `length`; `written` is null
/// or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlMultiByteToUnicodeN(out: *mut u16, size: u32, written: *mut u32, text: *const u8, length: u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { fill(out, size, written, &widened(core::slice::from_raw_parts(text, length as usize))) }
}

/// UTF-16 to ANSI; what does not fit is cut without an error.
///
/// # Safety
/// As [`RtlMultiByteToUnicodeN`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUnicodeToMultiByteN(out: *mut u8, size: u32, written: *mut u32, text: *const u16, length: u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let text: Vec<u8> = narrowed(core::slice::from_raw_parts(text, length as usize / 2)).collect();
        fill(out, size, written, &text)
    }
}

/// The bytes `length` bytes of ANSI text need as UTF-16.
///
/// # Safety
/// `size` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlMultiByteToUnicodeSize(size: *mut u32, _text: *const u8, length: u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { size.write(length * 2) };
    STATUS_SUCCESS
}

/// The bytes `length` bytes of UTF-16 text need as ANSI.
///
/// # Safety
/// `size` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUnicodeToMultiByteSize(size: *mut u32, _text: *const u16, length: u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { size.write(length / 2) };
    STATUS_SUCCESS
}

// ------------------------------------------------------------- case ----

#[unsafe(no_mangle)]
pub extern "system" fn RtlUpcaseUnicodeChar(c: u16) -> u16 {
    nls::upper(c)
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlDowncaseUnicodeChar(c: u16) -> u16 {
    nls::lower(c)
}

/// Writes `from`, each character through `map`, to `out`.
///
/// # Safety
/// As [`RtlAnsiStringToUnicodeString`].
unsafe fn mapped(out: *mut UnicodeString, from: *const UnicodeString, allocate: u8, map: fn(u16) -> u16) -> i32 {
    // SAFETY: the caller's contract; the buffer has room for the text.
    unsafe {
        let text: Vec<u16> = units(from).iter().map(|&c| map(c)).collect();
        if allocate != 0 {
            return create(out, &text, false);
        }
        let size = size_of_val(&text[..]);
        if size > usize::from((*out).maximum) {
            return STATUS_BUFFER_OVERFLOW;
        }
        (*out).buffer.copy_from_nonoverlapping(text.as_ptr(), text.len());
        (*out).length = size as u16;
    }
    STATUS_SUCCESS
}

/// # Safety
/// As [`RtlAnsiStringToUnicodeString`]; both may be the same.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUpcaseUnicodeString(out: *mut UnicodeString, from: *const UnicodeString, allocate: u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { mapped(out, from, allocate, nls::upper) }
}

/// # Safety
/// As [`RtlUpcaseUnicodeString`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDowncaseUnicodeString(out: *mut UnicodeString, from: *const UnicodeString, allocate: u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { mapped(out, from, allocate, nls::lower) }
}

/// The difference of the first characters that differ, or of the lengths.
///
/// # Safety
/// Both are strings.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCompareUnicodeString(a: *const UnicodeString, b: *const UnicodeString, any_case: u8) -> i32 {
    let key = |c: &u16| i32::from(if any_case != 0 { nls::upper(*c) } else { *c });
    // SAFETY: the caller's contract.
    let (a, b) = unsafe { (units(a), units(b)) };
    let differ = a.iter().zip(b).map(|(a, b)| key(a) - key(b)).find(|&d| d != 0);
    differ.unwrap_or(a.len() as i32 - b.len() as i32)
}

/// # Safety
/// Both are strings.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlEqualUnicodeString(a: *const UnicodeString, b: *const UnicodeString, any_case: u8) -> u8 {
    // SAFETY: the caller's contract.
    unsafe { (RtlCompareUnicodeString(a, b, any_case) == 0).into() }
}

/// Whether `b` begins with `a`.
///
/// # Safety
/// Both are strings.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlPrefixUnicodeString(a: *const UnicodeString, b: *const UnicodeString, any_case: u8) -> u8 {
    // SAFETY: the caller's contract; the beginning of `b` is in its buffer.
    unsafe {
        if (*a).length > (*b).length {
            return 0;
        }
        let beginning = UnicodeString { length: (*a).length, ..*b };
        RtlEqualUnicodeString(a, &beginning, any_case)
    }
}
