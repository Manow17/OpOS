//! What an input method would do: compose text, offer candidates, tell
//! about itself. OpOS has none, so the texts are empty, the lists have
//! nothing in them and no layout has a file or a name.
//!
//! Measured on Windows 11 with a layout that has no input method either
//! (win/tests/c/immctx.c): text given to compose is taken and gone, and the
//! ends of a composition (complete, convert, cancel) succeed with nothing to
//! end; every layout has the properties 0x90000 and is one of an input
//! method for ImmIsIME. Unlike there, no window of the class `IME` belongs
//! to a program's: ImmGetDefaultIMEWnd is null, as on Windows once a thread
//! has called ImmDisableIME.

use crate::context::{read, write};
use crate::sys::fail;

/// GCS_*: every part of a composition that can be asked for.
const PARTS: [u32; 11] = [0x1, 0x2, 0x4, 0x8, 0x10, 0x20, 0x80, 0x100, 0x200, 0x400, 0x800];
const GCS_RESULTCLAUSE: u32 = 0x1000;
const IMM_ERROR_GENERAL: i32 = -2;

/// SCS_SETSTR, SCS_CHANGEATTR, SCS_CHANGECLAUSE and the reconversion ones.
const SET_PARTS: [u32; 5] = [0x9, 0x12, 0x24, 0x1_0000, 0x2_0000];

const NI_COMPOSITIONSTR: u32 = 0x15;
const CPS_COMPLETE: u32 = 1;
const CPS_CONVERT: u32 = 2;
const CPS_CANCEL: u32 = 4;

const IGP_PROPERTY: u32 = 4;
/// IME_PROP_AT_CARET and IME_PROP_UNICODE.
const PROPERTIES: u32 = 0x9_0000;

const VK_PROCESSKEY: u32 = 0xE5;
const ERROR_CALL_NOT_IMPLEMENTED: u32 = 120;

/// The length of a part of a composition: none has anything in it.
fn part(context: usize, which: u32) -> i32 {
    match read(context, |_| ()) {
        Some(()) if which != GCS_RESULTCLAUSE && !PARTS.contains(&which) => IMM_ERROR_GENERAL,
        _ => 0,
    }
}

/// ImmGetCompositionStringW: 0 bytes.
#[unsafe(no_mangle)]
pub extern "system" fn ImmGetCompositionStringW(context: usize, which: u32, _to: *mut u16, _size: u32) -> i32 {
    part(context, which)
}

/// ImmGetCompositionStringA: 0 bytes.
#[unsafe(no_mangle)]
pub extern "system" fn ImmGetCompositionStringA(context: usize, which: u32, _to: *mut u8, _size: u32) -> i32 {
    part(context, which)
}

/// ImmSetCompositionStringW: taken by no input method.
#[unsafe(no_mangle)]
pub extern "system" fn ImmSetCompositionStringW(context: usize, which: u32, _text: *const u16, _size: u32, _reading: *const u16, _reading_size: u32) -> i32 {
    write(context, |_| SET_PARTS.contains(&which)).unwrap_or(false).into()
}

/// ImmSetCompositionStringA: taken by no input method.
#[unsafe(no_mangle)]
pub extern "system" fn ImmSetCompositionStringA(context: usize, which: u32, _text: *const u8, _size: u32, _reading: *const u8, _reading_size: u32) -> i32 {
    write(context, |_| SET_PARTS.contains(&which)).unwrap_or(false).into()
}

/// ImmNotifyIME: a composition ends, whether there is one or not; there are
/// no candidates to do anything with.
#[unsafe(no_mangle)]
pub extern "system" fn ImmNotifyIME(context: usize, action: u32, index: u32, _value: u32) -> i32 {
    let ends = action == NI_COMPOSITIONSTR && matches!(index, CPS_COMPLETE | CPS_CONVERT | CPS_CANCEL);
    (read(context, |_| ()).is_some() && ends).into()
}

macro_rules! nothing {
    ($($(#[$doc:meta])* $name:ident($($argument:ident: $t:ty),*) -> $r:ty = $answer:expr;)*) => {$(
        $(#[$doc])*
        #[unsafe(no_mangle)]
        pub extern "system" fn $name($($argument: $t),*) -> $r {
            $answer
        }
    )*};
}

nothing! {
    /// ImmGetCandidateListW: no list of candidates is there.
    ImmGetCandidateListW(context: usize, _number: u32, _to: usize, _size: u32) -> u32 = empty(context);
    /// ImmGetCandidateListA: no list of candidates is there.
    ImmGetCandidateListA(context: usize, _number: u32, _to: usize, _size: u32) -> u32 = empty(context);
    /// ImmGetGuideLineW: no message for the user.
    ImmGetGuideLineW(context: usize, _which: u32, _to: usize, _size: u32) -> u32 = empty(context);
    /// ImmGetGuideLineA: no message for the user.
    ImmGetGuideLineA(context: usize, _which: u32, _to: usize, _size: u32) -> u32 = empty(context);
    /// ImmGetImeMenuItemsW: the menu has no items.
    ImmGetImeMenuItemsW(context: usize, _flags: u32, _kind: u32, _parent: usize, _menu: usize, _size: u32) -> u32 = empty(context);
    /// ImmGetImeMenuItemsA: the menu has no items.
    ImmGetImeMenuItemsA(context: usize, _flags: u32, _kind: u32, _parent: usize, _menu: usize, _size: u32) -> u32 = empty(context);
    /// ImmGetConversionListW: nothing to convert to.
    ImmGetConversionListW(_layout: usize, context: usize, _source: *const u16, _to: usize, _size: u32, _flag: u32) -> u32 = empty(context);
    /// ImmGetConversionListA: nothing to convert to.
    ImmGetConversionListA(_layout: usize, context: usize, _source: *const u8, _to: usize, _size: u32, _flag: u32) -> u32 = empty(context);
    /// ImmGetIMEFileNameW: a layout without an input method has no file.
    ImmGetIMEFileNameW(_layout: usize, _to: *mut u16, _size: u32) -> u32 = 0;
    /// ImmGetIMEFileNameA: a layout without an input method has no file.
    ImmGetIMEFileNameA(_layout: usize, _to: *mut u8, _size: u32) -> u32 = 0;
    /// ImmGetDescriptionW: a layout without an input method has no name.
    ImmGetDescriptionW(_layout: usize, _to: *mut u16, _size: u32) -> u32 = 0;
    /// ImmGetDescriptionA: a layout without an input method has no name.
    ImmGetDescriptionA(_layout: usize, _to: *mut u8, _size: u32) -> u32 = 0;
    /// ImmIsIME: yes, as Windows says of every layout.
    ImmIsIME(_layout: usize) -> i32 = 1;
    /// ImmGetProperty: what Windows says of a layout without an input method.
    ImmGetProperty(_layout: usize, which: u32) -> u32 = if which == IGP_PROPERTY { PROPERTIES } else { 0 };
    /// ImmGetDefaultIMEWnd: no input method has a window.
    ImmGetDefaultIMEWnd(_window: usize) -> usize = 0;
    /// ImmGetVirtualKey: the key an input method took, which has no other
    /// number.
    ImmGetVirtualKey(_window: usize) -> u32 = VK_PROCESSKEY;
    /// ImmDisableIME: there is none for any thread, so that is so already.
    ImmDisableIME(_thread: u32) -> i32 = 1;
    /// ImmDisableLegacyIME: there is none, so that is so already.
    ImmDisableLegacyIME() -> i32 = 1;
    /// ImmDisableTextFrameService: there is none, so that is so already.
    ImmDisableTextFrameService(_thread: u32) -> i32 = 1;
    /// ImmConfigureIMEW: nothing to configure.
    ImmConfigureIMEW(_layout: usize, _window: usize, _mode: u32, _data: usize) -> i32 = 0;
    /// ImmConfigureIMEA: nothing to configure.
    ImmConfigureIMEA(_layout: usize, _window: usize, _mode: u32, _data: usize) -> i32 = 0;
    /// ImmEscapeW: no input method, so none that supports anything.
    ImmEscapeW(_layout: usize, _context: usize, _escape: u32, _data: usize) -> isize = 0;
    /// ImmEscapeA: no input method, so none that supports anything.
    ImmEscapeA(_layout: usize, _context: usize, _escape: u32, _data: usize) -> isize = 0;
    /// ImmSimulateHotKey: no hot key does anything.
    ImmSimulateHotKey(_window: usize, _key: u32) -> i32 = 0;
    /// ImmInstallIMEW: input methods cannot be installed.
    ImmInstallIMEW(_file: *const u16, _text: *const u16) -> usize = fail(ERROR_CALL_NOT_IMPLEMENTED) as usize;
    /// ImmInstallIMEA: input methods cannot be installed.
    ImmInstallIMEA(_file: *const u8, _text: *const u8) -> usize = fail(ERROR_CALL_NOT_IMPLEMENTED) as usize;
    /// ImmRegisterWordW: there is no dictionary.
    ImmRegisterWordW(_layout: usize, _reading: *const u16, _style: u32, _word: *const u16) -> i32 = 0;
    /// ImmRegisterWordA: there is no dictionary.
    ImmRegisterWordA(_layout: usize, _reading: *const u8, _style: u32, _word: *const u8) -> i32 = 0;
    /// ImmUnregisterWordW: there is no dictionary.
    ImmUnregisterWordW(_layout: usize, _reading: *const u16, _style: u32, _word: *const u16) -> i32 = 0;
    /// ImmUnregisterWordA: there is no dictionary.
    ImmUnregisterWordA(_layout: usize, _reading: *const u8, _style: u32, _word: *const u8) -> i32 = 0;
    /// ImmIsUIMessageW: whether a message is one for the input method's window.
    ImmIsUIMessageW(_window: usize, message: u32, _w: usize, _l: isize) -> i32 = is_for_window(message).into();
    /// ImmIsUIMessageA: whether a message is one for the input method's window.
    ImmIsUIMessageA(_window: usize, message: u32, _w: usize, _l: isize) -> i32 = is_for_window(message).into();
}

/// 0, and the error for a context that does not exist.
fn empty(context: usize) -> u32 {
    read(context, |_| ());
    0
}

/// WM_IME_STARTCOMPOSITION to WM_IME_COMPOSITION, WM_IME_SETCONTEXT,
/// WM_IME_NOTIFY, WM_IME_COMPOSITIONFULL, WM_IME_SELECT and 0x287.
fn is_for_window(message: u32) -> bool {
    matches!(message, 0x10D..=0x10F | 0x281 | 0x282 | 0x284 | 0x285 | 0x287)
}

/// The number of lists of candidates, always 0; the size of all of them.
///
/// # Safety
/// `count` is null or writable.
unsafe fn no_lists(context: usize, count: *mut u32) -> u32 {
    if !count.is_null() {
        // SAFETY: the caller's pointer.
        unsafe { count.write(0) };
    }
    empty(context)
}

/// ImmGetCandidateListCountW: none.
///
/// # Safety
/// `count` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImmGetCandidateListCountW(context: usize, count: *mut u32) -> u32 {
    // SAFETY: the caller's pointer.
    unsafe { no_lists(context, count) }
}

/// ImmGetCandidateListCountA: none.
///
/// # Safety
/// `count` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImmGetCandidateListCountA(context: usize, count: *mut u32) -> u32 {
    // SAFETY: the caller's pointer.
    unsafe { no_lists(context, count) }
}
