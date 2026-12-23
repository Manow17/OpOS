//! Beep: a tone of a given pitch and length, played while the call waits.
//!
//! winmm plays it (its `OpOSBeep`), loaded on the first beep as kernel32
//! must not import it. Where it cannot be played Beep still waits as long:
//! programs pace themselves with it.

use crate::error::{ERROR_INVALID_PARAMETER, SetLastError};
use crate::process::{GetProcAddress, LoadLibraryW};
use crate::sync::Sleep;

/// The pitches Beep takes, in hertz.
const PITCHES: core::ops::RangeInclusive<u32> = 37..=32_767;

const WINMM: [u16; 10] = {
    let (text, mut name, mut i) = (*b"winmm.dll\0", [0; 10], 0);
    while i < name.len() {
        name[i] = text[i] as u16;
        i += 1;
    }
    name
};

type Play = extern "system" fn(u32, u32) -> i32;

#[unsafe(no_mangle)]
pub extern "system" fn Beep(frequency: u32, duration: u32) -> i32 {
    if !PITCHES.contains(&frequency) {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let played = match LoadLibraryW(WINMM.as_ptr()) {
        0 => 0,
        winmm => match GetProcAddress(winmm, c"OpOSBeep".as_ptr().cast()) {
            0 => 0,
            play => {
                // SAFETY: winmm's export has this signature.
                let play: Play = unsafe { core::mem::transmute(play) };
                play(frequency, duration)
            }
        },
    };
    if played == 0 {
        Sleep(duration);
    }
    1
}
