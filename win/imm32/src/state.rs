//! What a context remembers: whether the input method is open, its mode,
//! where and in which font the text is composed.
//!
//! Measured on Windows 11 without an input method (win/tests/c/immctx.c):
//! all of it can be set and is given back; a place that was not set yet
//! cannot be read; the font starts as the system's; a list of candidates has
//! a number below 4. A null context fails without an error where something
//! is read and with ERROR_INVALID_HANDLE where it is written. Windows sends
//! no WM_IME_NOTIFY for these to a window that is not in front; here they
//! are never sent.

use crate::context::{read, write};
use crate::sys::*;
use opos_shelltext::{from_ansi, to_ansi};

/// IME_CMODE_NATIVE and IME_SMODE_PHRASEPREDICT, what Windows starts with.
const CONVERSION: u32 = 0x1;
const SENTENCE: u32 = 0x8;
const CANDIDATE_WINDOWS: usize = 4;
const SYSTEM_FONT: i32 = 13;

/// LOGFONTW, and where its face name is in it and in LOGFONTA.
type Font = [u8; 92];
type NarrowFont = [u8; 60];
const FACE: usize = 28;

/// COMPOSITIONFORM: style, point, rectangle.
type CompositionForm = [i32; 7];
/// CANDIDATEFORM: number, style, point, rectangle.
type CandidateForm = [i32; 8];
/// POINT.
type Point = [i32; 2];

pub struct State {
    open: bool,
    conversion: u32,
    sentence: u32,
    composition: Option<CompositionForm>,
    candidates: [Option<CandidateForm>; CANDIDATE_WINDOWS],
    status: Option<Point>,
    font: Option<Font>,
}

impl State {
    pub const fn new() -> State {
        State { open: false, conversion: CONVERSION, sentence: SENTENCE, composition: None, candidates: [None; CANDIDATE_WINDOWS], status: None, font: None }
    }
}

/// Stores a context's fact, if there is one, for the caller.
///
/// # Safety
/// `to` is null or writable.
unsafe fn give<T>(to: *mut T, fact: Option<T>) -> i32 {
    match fact {
        Some(fact) if !to.is_null() => {
            // SAFETY: the caller's pointer.
            unsafe { to.write_unaligned(fact) };
            1
        }
        _ => 0,
    }
}

/// Reads a structure of the caller's.
///
/// # Safety
/// `from` is null or readable.
unsafe fn take<T>(from: *const T) -> Option<T> {
    // SAFETY: the caller's pointer.
    if from.is_null() { None } else { Some(unsafe { from.read_unaligned() }) }
}

/// ImmGetOpenStatus.
#[unsafe(no_mangle)]
pub extern "system" fn ImmGetOpenStatus(context: usize) -> i32 {
    read(context, |s| s.open).unwrap_or(false).into()
}

/// ImmSetOpenStatus.
#[unsafe(no_mangle)]
pub extern "system" fn ImmSetOpenStatus(context: usize, open: i32) -> i32 {
    write(context, |s| s.open = open != 0).is_some().into()
}

/// ImmGetConversionStatus.
///
/// # Safety
/// The pointers are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImmGetConversionStatus(context: usize, conversion: *mut u32, sentence: *mut u32) -> i32 {
    let modes = read(context, |s| (s.conversion, s.sentence));
    // SAFETY: the caller's pointers.
    unsafe {
        give(conversion, modes.map(|m| m.0));
        give(sentence, modes.map(|m| m.1));
    }
    modes.is_some().into()
}

/// ImmSetConversionStatus.
#[unsafe(no_mangle)]
pub extern "system" fn ImmSetConversionStatus(context: usize, conversion: u32, sentence: u32) -> i32 {
    write(context, |s| (s.conversion, s.sentence) = (conversion, sentence)).is_some().into()
}

/// ImmGetCompositionWindow.
///
/// # Safety
/// `form` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImmGetCompositionWindow(context: usize, form: *mut CompositionForm) -> i32 {
    // SAFETY: the caller's pointer.
    unsafe { give(form, read(context, |s| s.composition).flatten()) }
}

/// ImmSetCompositionWindow.
///
/// # Safety
/// `form` is null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImmSetCompositionWindow(context: usize, form: *const CompositionForm) -> i32 {
    // SAFETY: the caller's pointer.
    let Some(form) = (unsafe { take(form) }) else { return 0 };
    write(context, |s| s.composition = Some(form)).is_some().into()
}

/// ImmGetCandidateWindow.
///
/// # Safety
/// `form` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImmGetCandidateWindow(context: usize, number: u32, form: *mut CandidateForm) -> i32 {
    let found = read(context, |s| s.candidates.get(number as usize).copied().flatten()).flatten();
    // SAFETY: the caller's pointer.
    unsafe { give(form, found) }
}

/// ImmSetCandidateWindow.
///
/// # Safety
/// `form` is null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImmSetCandidateWindow(context: usize, form: *const CandidateForm) -> i32 {
    // SAFETY: the caller's pointer.
    let Some(form) = (unsafe { take(form) }) else { return 0 };
    let set = |s: &mut State| usize::try_from(form[0]).ok().and_then(|n| s.candidates.get_mut(n)).map(|place| *place = Some(form));
    write(context, set).flatten().is_some().into()
}

/// ImmGetStatusWindowPos.
///
/// # Safety
/// `point` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImmGetStatusWindowPos(context: usize, point: *mut Point) -> i32 {
    // SAFETY: the caller's pointer.
    unsafe { give(point, read(context, |s| s.status).flatten()) }
}

/// ImmSetStatusWindowPos.
///
/// # Safety
/// `point` is null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImmSetStatusWindowPos(context: usize, point: *const Point) -> i32 {
    // SAFETY: the caller's pointer.
    let Some(point) = (unsafe { take(point) }) else { return 0 };
    write(context, |s| s.status = Some(point)).is_some().into()
}

/// The context's font, the system's if it was not set; None for no context.
fn font_of(context: usize) -> Option<Font> {
    read(context, |s| s.font)?.or_else(|| {
        let mut font = [0; size_of::<Font>()];
        // SAFETY: a stock font and a LOGFONTW to fill.
        let n = unsafe { GetObjectW(GetStockObject(SYSTEM_FONT), font.len() as i32, font.as_mut_ptr()) };
        (n != 0).then_some(font)
    })
}

/// ImmGetCompositionFontW.
///
/// # Safety
/// `font` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImmGetCompositionFontW(context: usize, font: *mut Font) -> i32 {
    // SAFETY: the caller's pointer.
    unsafe { give(font, font_of(context)) }
}

/// ImmGetCompositionFontA.
///
/// # Safety
/// `font` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImmGetCompositionFontA(context: usize, font: *mut NarrowFont) -> i32 {
    let narrow = |wide: Font| {
        let mut out = [0; size_of::<NarrowFont>()];
        out[..FACE].copy_from_slice(&wide[..FACE]);
        for (to, unit) in out[FACE..].iter_mut().zip(wide[FACE..].chunks_exact(2)) {
            *to = to_ansi(&[u16::from_le_bytes([unit[0], unit[1]])])[0];
        }
        out
    };
    // SAFETY: the caller's pointer.
    unsafe { give(font, font_of(context).map(narrow)) }
}

/// ImmSetCompositionFontW.
///
/// # Safety
/// `font` is null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImmSetCompositionFontW(context: usize, font: *const Font) -> i32 {
    // SAFETY: the caller's pointer.
    let Some(font) = (unsafe { take(font) }) else { return 0 };
    write(context, |s| s.font = Some(font)).is_some().into()
}

/// ImmSetCompositionFontA.
///
/// # Safety
/// `font` is null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImmSetCompositionFontA(context: usize, font: *const NarrowFont) -> i32 {
    // SAFETY: the caller's pointer.
    let Some(narrow) = (unsafe { take(font) }) else { return 0 };
    let mut wide = [0; size_of::<Font>()];
    wide[..FACE].copy_from_slice(&narrow[..FACE]);
    // The name ends at its NUL; what is behind it means nothing.
    let name = narrow[FACE..].split(|&c| c == 0).next().unwrap_or(&[]);
    for (to, unit) in wide[FACE..].chunks_exact_mut(2).zip(from_ansi(name)) {
        to.copy_from_slice(&unit.to_le_bytes());
    }
    write(context, |s| s.font = Some(wide)).is_some().into()
}
