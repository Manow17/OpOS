//! The texts of MMSYSERR_*, WAVERR_* and MIDIERR_*, as
//! waveOutGetErrorText, waveInGetErrorText, midiOutGetErrorText and
//! midiInGetErrorText give them. The short ones are what Windows says;
//! where Windows gives several sentences of advice, ours say what
//! happened. `mmerrtext.c` compares the codes that have a text.

pub const MMSYSERR_NOERROR: u32 = 0;
pub const MMSYSERR_BADDEVICEID: u32 = 2;
pub const MMSYSERR_NOTENABLED: u32 = 3;
pub const MMSYSERR_INVALHANDLE: u32 = 5;
pub const MMSYSERR_NOMEM: u32 = 7;
pub const MMSYSERR_NOTSUPPORTED: u32 = 8;
pub const MMSYSERR_BADERRNUM: u32 = 9;
pub const MMSYSERR_INVALFLAG: u32 = 10;
pub const MMSYSERR_INVALPARAM: u32 = 11;
pub const WAVERR_BADFORMAT: u32 = 32;
pub const WAVERR_STILLPLAYING: u32 = 33;
pub const WAVERR_UNPREPARED: u32 = 34;

/// Which functions ask: each family knows its own codes besides the
/// common ones.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// waveOutGetErrorText, waveInGetErrorText
    Wave,
    /// midiOutGetErrorText, midiInGetErrorText
    Midi,
}

/// The text of `code`; `None` when Windows has none.
pub fn text(kind: Kind, code: u32) -> Option<&'static str> {
    Some(match (code, kind) {
        (0, _) => "The specified command was carried out.",
        (1, _) => "Undefined external error.",
        (2, _) => "A device ID has been used that is out of range for your system.",
        (3, _) => "The driver was not enabled.",
        (4, _) => "The device is in use by another program.",
        (5, _) => "The specified device handle is invalid.",
        (6, _) => "There is no driver installed on your system.",
        (7, _) => "There is not enough memory for this task.",
        (8, _) => "The device does not support this function.",
        (9, _) => "An error number was specified that is not defined in the system.",
        (10, _) => "An invalid flag was passed to a system function.",
        (11, _) => "An invalid parameter was passed to a system function.",
        (12, _) => "Handle being used simultaneously on another thread (eg callback).",
        (13, _) => "Specified alias not found in WIN.INI.",
        (14, _) => "The registry database is corrupt.",
        (15, _) => "The specified registry key was not found.",
        (16, _) => "The registry could not be opened or could not be read.",
        (17, _) => "The registry could not be written to.",
        (18, _) => "The specified registry key could not be deleted.",
        (19, _) => "The specified registry key value could not be found.",
        (20, _) => "The driver did not generate a valid OPEN callback.",
        (32, Kind::Wave) => "The device cannot play or record this format.",
        (33, Kind::Wave) => "The device still has data to play or record.",
        (34, Kind::Wave) => "The header was not prepared.",
        (35, Kind::Wave) => "The device can only be opened with WAVE_ALLOWSYNC.",
        (64, Kind::Midi) => "The header was not prepared.",
        (65, Kind::Midi) => "The device still has data to play.",
        (66, Kind::Midi) => "The MIDI mapper has no configuration.",
        (67, Kind::Midi) => "The device is busy sending data.",
        (68, Kind::Midi) => "The MIDI mapper names a device that is not installed.",
        (69, Kind::Midi) => "The MIDI configuration is damaged.",
        (70, Kind::Midi) => "This function cannot be used while the device is open in this mode.",
        (71, Kind::Midi) => "Driver condition - do not callback this input event",
        _ => return None,
    })
}

/// The W form of a GetErrorText function: its MMRESULT.
///
/// # Safety
/// `out` is null or has room for `size` characters.
pub unsafe fn give_w(kind: Kind, code: u32, out: *mut u16, size: u32) -> u32 {
    // SAFETY: the caller's promise.
    unsafe { give(kind, code, out, size) }
}

/// The A form. (The texts are ASCII, which every ANSI code page has.)
///
/// # Safety
/// `out` is null or has room for `size` bytes.
pub unsafe fn give_a(kind: Kind, code: u32, out: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's promise.
    unsafe { give(kind, code, out, size) }
}

/// Writes as much of the text as fits, with a zero. No room at all is no
/// error, whatever the other arguments are; an unknown code gives "".
unsafe fn give<C: From<u8>>(kind: Kind, code: u32, out: *mut C, size: u32) -> u32 {
    if size == 0 {
        return MMSYSERR_NOERROR;
    }
    if out.is_null() {
        return MMSYSERR_INVALPARAM;
    }
    let found = text(kind, code);
    let bytes = found.unwrap_or("").as_bytes();
    let n = bytes.len().min(size as usize - 1);
    for (i, &b) in bytes[..n].iter().chain(&[0]).enumerate() {
        // SAFETY: i <= n < size, the room the caller gave.
        unsafe { out.add(i).write_unaligned(C::from(b)) };
    }
    if found.is_some() { MMSYSERR_NOERROR } else { MMSYSERR_BADERRNUM }
}
