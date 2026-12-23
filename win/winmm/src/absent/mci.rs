//! MCI, the media control interface: commands in plain words
//! (mciSendString) or as messages (mciSendCommand). No device type is
//! installed, so nothing ever opens; what is wrong with a command is said
//! in Windows's order.
//!
//! A device name that no device has gives "not open or not recognized".
//! The name `all` stands for every open device, that is, none: commands
//! that tell it something succeed, and those that ask it something fail.
//! For most of them the words after `all` are not checked.

use crate::errors::{self, Kind};
use crate::sys;

/// An MCIERR_* code.
type Error = u32;

const UNRECOGNIZED_KEYWORD: Error = 259;
const UNRECOGNIZED_COMMAND: Error = 261;
const INVALID_DEVICE_ID: Error = 257;
const INVALID_DEVICE_NAME: Error = 263;
const DEVICE_OPEN: Error = 265;
const MISSING_COMMAND_STRING: Error = 267;
const PARAM_OVERFLOW: Error = 268;
const MISSING_STRING_ARGUMENT: Error = 269;
const BAD_INTEGER: Error = 270;
const MISSING_PARAMETER: Error = 273;
const CANNOT_USE_ALL: Error = 279;
const EXTENSION_NOT_FOUND: Error = 281;
const OUTOFRANGE: Error = 282;
const FLAGS_NOT_COMPATIBLE: Error = 284;
const DEVICE_TYPE_REQUIRED: Error = 287;
const DUPLICATE_ALIAS: Error = 289;
const MISSING_DEVICE_NAME: Error = 292;
const NO_CLOSING_QUOTE: Error = 294;
const DUPLICATE_FLAGS: Error = 295;
const NULL_PARAMETER_BLOCK: Error = 297;
const NEW_REQUIRES_ALIAS: Error = 299;
const NOTIFY_ON_AUTO_OPEN: Error = 300;
const EXTRA_CHARACTERS: Error = 305;

/// MCI_ALL_DEVICE_ID
const ALL: u32 = u32::MAX;

/// The device types MCI has names for, from MCI_DEVTYPE_VCR (513) on, and
/// after them the modes a device can be in.
const TYPES: [&str; 11] = ["vcr", "videodisc", "overlay", "cdaudio", "dat", "scanner", "animation", "digitalvideo", "other", "waveaudio", "sequencer"];
const MODES: [&str; 7] = ["not ready", "stopped", "playing", "recording", "seeking", "paused", "open"];
const FIRST_TYPE: u32 = 513;

// ------------------------------------------------- command strings ----

/// The rest of a command string.
struct Words<'a>(&'a [u16]);

fn is_blank(c: u16) -> bool {
    c == u16::from(b' ') || c == u16::from(b'\t')
}

fn same(word: &[u16], ascii: &str) -> bool {
    word.len() == ascii.len() && word.iter().zip(ascii.bytes()).all(|(&c, b)| u8::try_from(c).is_ok_and(|c| c.eq_ignore_ascii_case(&b)))
}

impl<'a> Words<'a> {
    fn skip_blanks(&mut self) {
        let blanks = self.0.iter().take_while(|&&c| is_blank(c)).count();
        self.0 = &self.0[blanks..];
    }

    /// The next word up to a blank; empty at the end.
    fn word(&mut self) -> &'a [u16] {
        self.skip_blanks();
        let end = self.0.iter().position(|&c| is_blank(c)).unwrap_or(self.0.len());
        let (word, rest) = self.0.split_at(end);
        self.0 = rest;
        word
    }

    /// The next word, or a text in quotes, which may have blanks.
    fn text(&mut self) -> Result<&'a [u16], Error> {
        const QUOTE: u16 = b'"' as u16;
        self.skip_blanks();
        let Some((&QUOTE, inner)) = self.0.split_first() else {
            return Ok(self.word());
        };
        let end = inner.iter().position(|&c| c == QUOTE).ok_or(NO_CLOSING_QUOTE)?;
        let (text, rest) = (&inner[..end], &inner[end + 1..]);
        if rest.first().is_some_and(|&c| !is_blank(c)) {
            return Err(EXTRA_CHARACTERS);
        }
        self.0 = rest;
        Ok(text)
    }

    /// A number, or several with colons between them (a time).
    fn number(&mut self) -> Result<(), Error> {
        let word = self.word();
        let digits = word.strip_prefix(&[u16::from(b'-')]).unwrap_or(word);
        let good = |&c: &u16| (u16::from(b'0')..=u16::from(b':')).contains(&c);
        if !digits.is_empty() && digits.iter().all(good) { Ok(()) } else { Err(BAD_INTEGER) }
    }
}

enum Takes {
    Nothing,
    Text,
    Number,
}

/// The parameters a command has: bit n for the nth it knows, and the texts
/// of the first ones (the lists begin with those that take a text).
struct Parameters<'a> {
    given: u32,
    texts: [&'a [u16]; 2],
}

impl Parameters<'_> {
    fn has(&self, n: usize) -> bool {
        self.given & (1 << n) != 0
    }
}

/// Reads the parameters after a device name. A word that is not known is an
/// error, unless `lenient`.
fn parameters<'a>(words: &mut Words<'a>, known: &[(&str, Takes)], lenient: bool) -> Result<Parameters<'a>, Error> {
    let mut found = Parameters { given: 0, texts: [&[]; 2] };
    loop {
        let word = words.word();
        if word.is_empty() {
            return Ok(found);
        }
        let Some(n) = known.iter().position(|(name, _)| same(word, name)) else {
            if lenient {
                continue;
            }
            return Err(UNRECOGNIZED_KEYWORD);
        };
        match known[n].1 {
            Takes::Nothing => {}
            Takes::Number => words.number()?,
            Takes::Text => {
                words.skip_blanks();
                if words.0.is_empty() {
                    return Err(MISSING_STRING_ARGUMENT);
                }
                found.texts[n] = words.text()?;
            }
        }
        if found.has(n) {
            return Err(DUPLICATE_FLAGS);
        }
        found.given |= 1 << n;
    }
}

/// `open`: `new` (a file to be recorded) needs an alias to be known by.
fn open(device: &[u16], words: &mut Words<'_>) -> Result<(), Error> {
    const ALIAS: usize = 0;
    const KNOWN: [(&str, Takes); 5] =
        [("alias", Takes::Text), ("type", Takes::Text), ("shareable", Takes::Nothing), ("wait", Takes::Nothing), ("notify", Takes::Nothing)];
    let found = parameters(words, &KNOWN, true)?;
    Err(if same(device, "all") {
        CANNOT_USE_ALL
    } else if same(device, "new") {
        if found.has(ALIAS) { INVALID_DEVICE_NAME } else { NEW_REQUIRES_ALIAS }
    } else if same(found.texts[ALIAS], "all") {
        DUPLICATE_ALIAS
    } else {
        INVALID_DEVICE_NAME
    })
}

/// `sysinfo`: how many devices there are of a type or in all, and their
/// names. `size` is the room for the answer, "0".
fn sysinfo(device: &[u16], words: &mut Words<'_>, size: u32) -> Result<(), Error> {
    const QUANTITY: usize = 0;
    const NAME: usize = 1;
    const INSTALLNAME: usize = 2;
    const KNOWN: [(&str, Takes); 6] = [
        ("quantity", Takes::Nothing),
        ("name", Takes::Number),
        ("installname", Takes::Nothing),
        ("open", Takes::Nothing),
        ("wait", Takes::Nothing),
        ("notify", Takes::Nothing),
    ];
    /// Windows wants room for any number.
    const NUMBER_CHARS: u32 = 12;
    let found = parameters(words, &KNOWN, false)?;
    let all = same(device, "all");
    if found.has(INSTALLNAME) {
        Err(if all { CANNOT_USE_ALL } else { INVALID_DEVICE_NAME })
    } else if found.has(QUANTITY) && found.has(NAME) {
        Err(FLAGS_NOT_COMPATIBLE)
    } else if !all && !TYPES.iter().any(|name| same(device, name)) {
        Err(DEVICE_TYPE_REQUIRED)
    } else if found.has(NAME) {
        Err(OUTOFRANGE)
    } else if !found.has(QUANTITY) {
        Err(MISSING_PARAMETER)
    } else if size < NUMBER_CHARS {
        Err(PARAM_OVERFLOW)
    } else {
        Ok(())
    }
}

/// Carries out a command string: whether its answer is "0" (or nothing).
fn command(text: &[u16], size: u32) -> Result<bool, Error> {
    const COMMANDS: [&str; 16] =
        ["break", "capability", "close", "info", "load", "open", "pause", "play", "record", "resume", "save", "seek", "set", "status", "stop", "sysinfo"];
    let mut words = Words(text);
    let name = words.text()?;
    if name.is_empty() {
        return Err(MISSING_COMMAND_STRING);
    }
    let device = words.text()?;
    if device.is_empty() {
        return Err(MISSING_DEVICE_NAME);
    }
    let Some(name) = COMMANDS.into_iter().find(|known| same(name, known)) else {
        return Err(UNRECOGNIZED_COMMAND);
    };
    let all = same(device, "all");
    match name {
        "sysinfo" => sysinfo(device, &mut words, size).map(|()| true),
        "open" => open(device, &mut words).map(|()| false),
        "status" | "info" | "capability" if all => Err(CANNOT_USE_ALL),
        "close" | "stop" | "pause" | "resume" if all => {
            parameters(&mut words, &[("wait", Takes::Nothing), ("notify", Takes::Nothing)], false)?;
            Ok(false)
        }
        _ if all => Ok(false),
        "close" | "break" => Err(INVALID_DEVICE_NAME),
        // These would open the device for their own time only.
        _ => loop {
            match words.word() {
                [] => return Err(INVALID_DEVICE_NAME),
                word if same(word, "notify") => return Err(NOTIFY_ON_AUTO_OPEN),
                _ => {}
            }
        },
    }
}

/// mciSendString for both kinds of characters.
///
/// # Safety
/// `out` is null or has room for `size` characters.
unsafe fn send<C: From<u8>>(text: &[u16], out: *mut C, size: u32) -> Error {
    let room = if out.is_null() { 0 } else { size };
    let result = command(text, room);
    let answer: &[u8] = if result == Ok(true) { b"0" } else { b"" };
    // SAFETY: the caller's buffer. (Room for "0" was checked.)
    unsafe { give(answer, out, room) };
    result.err().unwrap_or(0)
}

/// Writes as much of an ASCII text as fits, and a zero.
///
/// # Safety
/// `out` has room for `size` characters, or `size` is 0.
unsafe fn give<C: From<u8>>(text: &[u8], out: *mut C, size: u32) {
    if size == 0 {
        return;
    }
    let n = text.len().min(size as usize - 1);
    for (i, &c) in text[..n].iter().chain(&[0]).enumerate() {
        // SAFETY: i <= n < size.
        unsafe { out.add(i).write_unaligned(C::from(c)) };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mciSendStringA(text: *const u8, out: *mut u8, size: u32, _window: usize) -> u32 {
    // SAFETY: the caller's string and buffer.
    unsafe {
        let mut text = sys::widen(text);
        text.pop(); // its zero
        send(&text, out, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mciSendStringW(text: *const u16, out: *mut u16, size: u32, _window: usize) -> u32 {
    // SAFETY: the caller's string and buffer. (A copy: both may be the same.)
    unsafe { send(&sys::wide(text).to_vec(), out, size) }
}

/// Whether a command string worked. (Windows also shows a message box when
/// it did not.)
#[unsafe(no_mangle)]
pub unsafe extern "system" fn mciExecute(text: *const u8) -> i32 {
    // SAFETY: the caller's string; no buffer.
    i32::from(unsafe { mciSendStringA(text, core::ptr::null_mut(), 0, 0) } == 0)
}

// ------------------------------------------------ command messages ----

/// Whether a pointer is to the string "all".
///
/// # Safety
/// `text` is null or a zero-terminated string.
unsafe fn is_all(text: usize, ansi: bool) -> bool {
    // SAFETY: the caller's promise.
    unsafe {
        if ansi {
            let text = sys::widen(text as *const u8);
            same(&text[..text.len() - 1], "all")
        } else {
            same(sys::wide(text as *const u16), "all")
        }
    }
}

/// MCI_OPEN, with an MCI_OPEN_PARMS.
///
/// # Safety
/// `block` is null or that structure, with strings of the kind `ansi` says.
unsafe fn open_message(flags: u32, block: *const u8, ansi: bool) -> Error {
    const MCI_OPEN_ELEMENT: u32 = 0x200;
    const MCI_OPEN_ALIAS: u32 = 0x400;
    const MCI_OPEN_TYPE_ID: u32 = 0x1000;
    const MCI_OPEN_TYPE: u32 = 0x2000;
    if block.is_null() {
        return NULL_PARAMETER_BLOCK;
    }
    if flags & (MCI_OPEN_ELEMENT | MCI_OPEN_TYPE_ID | MCI_OPEN_TYPE) == 0 {
        return MISSING_PARAMETER;
    }
    // SAFETY: the structure's three strings, behind 12 bytes (it is packed).
    // Only those that the flags name are read.
    unsafe {
        let field = |n: usize| block.add(12 + 8 * n).cast::<usize>().read_unaligned();
        let (kind, element) = (field(0), field(1));
        if flags & MCI_OPEN_ALIAS != 0 && is_all(field(2), ansi) {
            DUPLICATE_ALIAS
        } else if flags & MCI_OPEN_TYPE_ID != 0 {
            let known = (kind as u32 & 0xFFFF).wrapping_sub(FIRST_TYPE) < TYPES.len() as u32;
            if known { INVALID_DEVICE_NAME } else { EXTENSION_NOT_FOUND }
        } else if flags & MCI_OPEN_TYPE != 0 {
            if is_all(kind, ansi) { DEVICE_OPEN } else { INVALID_DEVICE_NAME }
        } else if element == 0 {
            INVALID_DEVICE_NAME
        } else {
            // No file name ending belongs to a device type.
            EXTENSION_NOT_FOUND
        }
    }
}

/// MCI_SYSINFO, with an MCI_SYSINFO_PARMS.
///
/// # Safety
/// `block` is null or that structure.
unsafe fn sysinfo_message(id: u32, flags: u32, block: *const u8) -> Error {
    const MCI_SYSINFO_QUANTITY: u32 = 0x100;
    const MCI_SYSINFO_NAME: u32 = 0x400;
    const MCI_SYSINFO_INSTALLNAME: u32 = 0x800;
    if block.is_null() {
        return NULL_PARAMETER_BLOCK;
    }
    // SAFETY: the fields of the structure, which is packed.
    let (out, size, kind) = unsafe {
        let dword = |at: usize| block.add(at).cast::<u32>().read_unaligned();
        (block.add(8).cast::<*mut u32>().read_unaligned(), dword(16), dword(24))
    };
    if out.is_null() || size == 0 {
        PARAM_OVERFLOW
    } else if flags & MCI_SYSINFO_INSTALLNAME != 0 {
        if id == ALL { CANNOT_USE_ALL } else { INVALID_DEVICE_NAME }
    } else if flags & (MCI_SYSINFO_QUANTITY | MCI_SYSINFO_NAME) == 0 {
        MISSING_PARAMETER
    } else if id != ALL && kind == 0 {
        DEVICE_TYPE_REQUIRED
    } else if flags & MCI_SYSINFO_NAME != 0 {
        OUTOFRANGE
    } else if size < 4 {
        PARAM_OVERFLOW
    } else {
        // SAFETY: the caller's buffer of `size` bytes.
        unsafe { out.write_unaligned(0) };
        0
    }
}

/// mciSendCommand for both kinds of strings.
///
/// # Safety
/// `block` is what the message wants.
unsafe fn message(id: u32, message: u32, flags: usize, block: usize, ansi: bool) -> Error {
    const MCI_OPEN: u32 = 0x803;
    const MCI_SYSINFO: u32 = 0x810;
    /// Played a system sound once, and still never fails. OpOS plays none.
    const MCI_SOUND: u32 = 0x812;
    // SAFETY: the caller's structure.
    unsafe {
        match message {
            MCI_OPEN => open_message(flags as u32, block as *const u8, ansi),
            MCI_SYSINFO => sysinfo_message(id, flags as u32, block as *const u8),
            MCI_SOUND => 0,
            _ if id == ALL => 0,
            _ => INVALID_DEVICE_ID,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mciSendCommandA(id: u32, code: u32, flags: usize, block: usize) -> u32 {
    // SAFETY: the caller's structure.
    unsafe { message(id, code, flags, block, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mciSendCommandW(id: u32, code: u32, flags: usize, block: usize) -> u32 {
    // SAFETY: the caller's structure.
    unsafe { message(id, code, flags, block, false) }
}

// ---------------------------------------------------------- errors ----

/// The text of an MCI error, or of what MCI answers with a number: OpOS's
/// own wording.
fn text(code: u32) -> Option<&'static str> {
    Some(match code {
        0..=63 => return errors::text(Kind::Wave, code),
        64..=255 => return errors::text(Kind::Midi, code),
        INVALID_DEVICE_ID => "There is no open MCI device with this number.",
        UNRECOGNIZED_KEYWORD => "The command has a word that MCI does not know.",
        UNRECOGNIZED_COMMAND => "MCI does not know this command.",
        262 => "The device does not work. Check that it is connected and switched on.",
        INVALID_DEVICE_NAME => "The device is not open, or MCI does not know it.",
        264 => "There is not enough memory for this command.",
        DEVICE_OPEN => "The device name is already used as an alias. Use another alias.",
        266 => "The device's driver could not be loaded.",
        MISSING_COMMAND_STRING => "There is no command.",
        PARAM_OVERFLOW => "The answer does not fit into the buffer.",
        MISSING_STRING_ARGUMENT => "The command needs a text after one of its words.",
        BAD_INTEGER => "The command needs a whole number after one of its words.",
        271 => "The device's driver gave an answer of an unknown kind.",
        272 => "The device's driver has a problem.",
        MISSING_PARAMETER => "The command needs another word that says what to do.",
        274 => "The device cannot do this.",
        275 => "The file was not found. Check its name and path.",
        276 => "The device is not ready.",
        277 => "MCI could not start. Restart the computer.",
        278 => "The device's driver has reported an error.",
        CANNOT_USE_ALL => "This command cannot be used with \"all\".",
        280 => "Several devices reported errors. Give the command to each one to see them.",
        EXTENSION_NOT_FOUND => "No device type belongs to this kind of file.",
        OUTOFRANGE => "The number is out of range.",
        FLAGS_NOT_COMPATIBLE => "These words cannot be used together.",
        286 => "The file was not saved. Check the free space on the disk.",
        DEVICE_TYPE_REQUIRED => "The device type is missing or not one that MCI knows.",
        288 => "The device is being closed. Try again in a moment.",
        DUPLICATE_ALIAS => "The alias is already used. Use another alias.",
        290 => "The value after one of the command's words is not one that it takes.",
        291 => "Open the device with \"shareable\" to use it more than once.",
        MISSING_DEVICE_NAME => "The command names no device.",
        293 => "The value is not right for the present time format.",
        NO_CLOSING_QUOTE => "A closing quotation mark is missing.",
        DUPLICATE_FLAGS => "A word occurs twice in the command.",
        296 => "The device cannot play this file. It may be damaged.",
        NULL_PARAMETER_BLOCK => "The command came without its parameters.",
        298 => "The file has no name yet. Give one to save it.",
        NEW_REQUIRES_ALIAS => "A new file needs an alias.",
        NOTIFY_ON_AUTO_OPEN => "\"notify\" cannot be used with a device that is opened for one command.",
        301 => "This device takes no file name.",
        302 => "These commands cannot follow one another like this.",
        303 => "This command needs the device to be opened first.",
        304 => "The file name is missing.",
        EXTRA_CHARACTERS => "There is something right after a closing quotation mark.",
        306 => "The device is not installed.",
        307 => "The disc drive cannot be read.",
        308 => "The disc drive cannot be set up.",
        309 => "The drive cannot be changed.",
        310 => "The device or driver name is too long.",
        311 => "The device or driver name is too long for its number.",
        312 => "The command needs a value after one of its words.",
        320 => "All wave devices that can play this format are in use.",
        321 => "The chosen wave device for playing is in use.",
        322 => "All wave devices that can record this format are in use.",
        323 => "The chosen wave device for recording is in use.",
        324 => "Any wave device may be used for playing.",
        325 => "Any wave device may be used for recording.",
        326 => "No wave device can play this format.",
        327 => "The chosen wave device cannot play this format.",
        328 => "No wave device can record this format.",
        329 => "The chosen wave device cannot record this format.",
        336 => "The song's time format cannot be changed to this one.",
        337 => "The MIDI port is in use.",
        338 => "The MIDI port does not exist.",
        339 => "The MIDI mapper names a device that is not installed.",
        340 => "The MIDI port has an error.",
        341 => "All multimedia timers are in use.",
        342 => "No MIDI port is chosen.",
        343 => "There is no MIDI device.",
        346 => "There is no window for the picture.",
        347 => "The window for the picture could not be created.",
        348 => "The file could not be read.",
        349 => "The file could not be written.",
        350 => "The device has no identity to tell.",
        _ => {
            let n = code.checked_sub(FIRST_TYPE)? as usize;
            return TYPES.iter().chain(&MODES).nth(n).copied();
        }
    })
}

/// mciGetErrorString for both kinds of characters. Only the low word of the
/// code counts. No room at all is no failure. (Windows then writes past the
/// buffer's end; here nothing is written.)
///
/// # Safety
/// `out` is null or has room for `size` characters.
unsafe fn error_string<C: From<u8>>(code: u32, out: *mut C, size: u32) -> i32 {
    if out.is_null() {
        return 0;
    }
    let found = text(code & 0xFFFF);
    // SAFETY: the caller's buffer.
    unsafe { give(found.unwrap_or("").as_bytes(), out, size) };
    i32::from(found.is_some() && size != 1)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mciGetErrorStringA(code: u32, out: *mut u8, size: u32) -> i32 {
    // SAFETY: the caller's buffer.
    unsafe { error_string(code, out, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mciGetErrorStringW(code: u32, out: *mut u16, size: u32) -> i32 {
    // SAFETY: the caller's buffer.
    unsafe { error_string(code, out, size) }
}

// ----------------------------------------------- what devices have ----

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mciGetDeviceIDA(name: *const u8) -> u32 {
    // SAFETY: the caller's string.
    if unsafe { is_all(name as usize, true) } { ALL } else { 0 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mciGetDeviceIDW(name: *const u16) -> u32 {
    // SAFETY: the caller's string.
    if unsafe { is_all(name as usize, false) } { ALL } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "system" fn mciGetDeviceIDFromElementIDA(_element: u32, _kind: *const u8) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn mciGetDeviceIDFromElementIDW(_element: u32, _kind: *const u16) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn mciGetCreatorTask(_id: u32) -> usize {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn mciSetYieldProc(_id: u32, _procedure: usize, _data: u32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn mciGetYieldProc(_id: u32, _data: *mut u32) -> usize {
    0
}

// ----------------------------------------- what MCI's drivers call ----

/// Tells a window how a command ended.
#[unsafe(no_mangle)]
pub extern "system" fn mciDriverNotify(window: usize, id: u32, status: u32) -> i32 {
    const MM_MCINOTIFY: u32 = 0x3B9;
    i32::from(sys::post_message(window, MM_MCINOTIFY, status as usize, id as isize))
}

#[unsafe(no_mangle)]
pub extern "system" fn mciDriverYield(_id: u32) -> u32 {
    0
}

/// (No table is ever loaded.)
#[unsafe(no_mangle)]
pub extern "system" fn mciLoadCommandResource(_module: usize, _name: *const u16, _kind: u32) -> u32 {
    u32::MAX
}

#[unsafe(no_mangle)]
pub extern "system" fn mciFreeCommandResource(_table: u32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn mciGetDriverData(_id: u32) -> usize {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn mciSetDriverData(_id: u32, _data: usize) -> i32 {
    0
}
