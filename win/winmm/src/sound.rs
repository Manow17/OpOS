//! PlaySound and sndPlaySound: WAV files, memory, resources and the
//! system sounds, one at a time in a process (`mmplay.c`).
//!
//! A synchronous sound plays on the caller's thread, and nothing stops it:
//! every later call that would play or stop a sound waits for its end. An
//! asynchronous one plays on a thread of winmm's own and is stopped by the
//! next sound, but not by a sound that cannot be found.

use crate::sys::{self, Lock, ThreadProc};
use crate::wave::{Playing, stream_format};
use alloc::vec::Vec;
use opos_winabi::sounds::DIR;

const SND_ASYNC: u32 = 0x1;
const SND_NODEFAULT: u32 = 0x2;
const SND_MEMORY: u32 = 0x4;
const SND_LOOP: u32 = 0x8;
const SND_NOSTOP: u32 = 0x10;
const SND_APPLICATION: u32 = 0x80;
const SND_FILENAME: u32 = 0x2_0000;
const SND_RESOURCE: u32 = 0x4_0004;
const SND_ALIAS_ID: u32 = 0x11_0000;
/// Every flag there is, with those that change nothing here: SND_PURGE,
/// SND_NOWAIT, SND_ALIAS, SND_SENTRY, SND_RING and SND_SYSTEM.
const VALID: u32 = 0x7F_20DF;

/// The longest name Windows takes.
const LONGEST_NAME: usize = 255;

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_RESOURCE_NAME_NOT_FOUND: u32 = 1814;

// ------------------------------------------------------- WAV files ----

/// A whole WAV file.
enum Sound {
    File(Vec<u8>),
    BuiltIn(&'static [u8]),
    /// The program's own memory, read while it plays: where it is, and how
    /// long it can be at most.
    Memory(usize, usize),
}

/// The two chunks that matter.
struct Parts<'a> {
    format: &'a [u8],
    data: &'a [u8],
}

impl Sound {
    fn place(&self) -> (*const u8, usize) {
        match self {
            Sound::File(bytes) => (bytes.as_ptr(), bytes.len()),
            Sound::BuiltIn(bytes) => (bytes.as_ptr(), bytes.len()),
            Sound::Memory(at, most) => (*at as *const u8, *most),
        }
    }

    /// The four bytes at `at`; `None` past the end.
    fn four(&self, at: usize) -> Option<[u8; 4]> {
        let (start, most) = self.place();
        if at.checked_add(4)? > most {
            return None;
        }
        // SAFETY: inside the file. In a program's memory, up to where its
        // own chunk sizes lead, which it promises to be there.
        Some(unsafe { start.add(at).cast::<[u8; 4]>().read_unaligned() })
    }

    fn is_wave(&self) -> bool {
        self.four(0) == Some(*b"RIFF") && self.four(8) == Some(*b"WAVE")
    }

    /// The chunk `id` at or after `at`: where its bytes are, and how many.
    /// As on Windows, chunks are not padded to an even length, and the RIFF
    /// size only limits how far others are skipped.
    fn chunk(&self, id: &[u8; 4], mut at: usize) -> Option<(usize, usize)> {
        let riff = u32::from_le_bytes(self.four(4)?) as usize;
        let most = self.place().1;
        if riff > most {
            return None;
        }
        loop {
            let size = u32::from_le_bytes(self.four(at + 4)?) as usize;
            let end = at + 8 + size;
            if self.four(at)? == *id {
                return (end <= most).then_some((at + 8, size));
            }
            if end >= riff {
                return None;
            }
            at = end;
        }
    }

    /// Finds the format and the samples; `None` when the file is no WAV
    /// file or not all of it is there.
    fn parts(&self) -> Option<Parts<'_>> {
        if !self.is_wave() {
            return None;
        }
        let (format, format_size) = self.chunk(b"fmt ", 12)?;
        let (data, data_size) = self.chunk(b"data", format + format_size)?;
        let start = self.place().0;
        // SAFETY: `chunk` found both inside the file, or in memory that the
        // program keeps until the sound has ended.
        unsafe {
            Some(Parts {
                format: core::slice::from_raw_parts(start.add(format), format_size),
                data: core::slice::from_raw_parts(start.add(data), data_size),
            })
        }
    }

    /// The sound for a thread of ours. As on Windows, up to 2 MiB of the
    /// program's memory are copied: they may be gone as soon as PlaySound
    /// returns. More than that must stay until the sound has ended. `None`
    /// without memory for the copy.
    fn kept(self) -> Option<Sound> {
        const COPIED: usize = 2 << 20;
        if !matches!(self, Sound::Memory(..)) {
            return Some(self);
        }
        // Up to the end of the samples. (What is no whole WAV file plays
        // nothing, and neither does an empty one.)
        let start = self.place().0;
        let size = self.parts().map_or(0, |p| p.data.as_ptr() as usize + p.data.len() - start as usize);
        if size >= COPIED {
            return Some(self);
        }
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size).ok()?;
        // SAFETY: `parts` found the last sample there.
        bytes.extend_from_slice(unsafe { core::slice::from_raw_parts(start, size) });
        // The file ends here now, so it must not say that it goes on.
        if let Some(riff) = bytes.get_mut(4..8) {
            let said = u32::from_le_bytes([riff[0], riff[1], riff[2], riff[3]]);
            riff.copy_from_slice(&said.min(u32::try_from(size).unwrap_or(u32::MAX)).to_le_bytes());
        }
        Some(Sound::File(bytes))
    }

    /// Plays it, again and again if `looped`, until it ends or the event
    /// `stop` is set. False when there is nothing to play or to play it on.
    fn play(&self, looped: bool, stop: usize) -> bool {
        const WAVE_FORMAT_PCM: u16 = 1;
        const WAVE_FORMAT_ADPCM: u16 = 2;
        let Some(Parts { format, data }) = self.parts() else {
            return false;
        };
        if format.len() < 16 {
            return false;
        }
        // A file may leave out cbSize, or give it and as many bytes after
        // it; PCM has none.
        let mut whole = [0u8; 18];
        let short = format.len().min(18);
        whole[..short].copy_from_slice(&format[..short]);
        let word = |at: usize| u16::from_le_bytes([whole[at], whole[at + 1]]);
        let (tag, frame) = (word(0), usize::from(word(12)));
        let format = if format.len() < 18 {
            whole[16..].fill(0);
            &whole[..]
        } else {
            let extra = usize::from(word(16));
            if format.len() != 18 + extra || (tag == WAVE_FORMAT_PCM && extra != 0) {
                return false;
            }
            format
        };
        if format[8..12] == [0; 4] || frame == 0 {
            return false;
        }
        if tag == WAVE_FORMAT_ADPCM {
            // The one place where a decoder's samples would take the place
            // of `format` and `data`.
            return false;
        }
        let Ok(format) = stream_format(format) else {
            return false;
        };
        let Some(mut playing) = Playing::open(&format) else {
            return false;
        };
        let data = &data[..data.len() - data.len() % frame];
        if data.is_empty() {
            return true;
        }
        if looped {
            while playing.play(data, stop) {}
        } else if playing.play(data, stop) {
            playing.finish(stop);
        }
        true
    }
}

// -------------------------------------------------- one at a time ----

struct Job {
    sound: Sound,
    looped: bool,
}

struct State {
    /// The asynchronous sound that plays next.
    next: Option<Job>,
    /// Whether the thread is there, and whether it plays.
    thread: bool,
    playing: bool,
    /// Callers that play a synchronous sound, or wait for their turn.
    callers: u32,
    /// The event that stops the asynchronous sound.
    stop: usize,
    /// An event that is never set, for the sounds nothing stops.
    never: usize,
}

static STATE: Lock<State> = Lock::new(State { next: None, thread: false, playing: false, callers: 0, stop: 0, never: 0 });

/// Held by whoever plays. It is taken before `STATE`, never while that is
/// held.
static TURN: Lock<()> = Lock::new(());

impl State {
    /// Makes the events on first use; false if that fails.
    fn ready(&mut self) -> bool {
        for event in [&mut self.stop, &mut self.never] {
            if *event == 0 {
                // SAFETY: a nameless manual-reset event.
                *event = unsafe { sys::CreateEventW(0, 1, 0, core::ptr::null()) };
            }
        }
        self.stop != 0 && self.never != 0
    }

    fn interrupt(&mut self) {
        self.next = None;
        if self.stop != 0 {
            // SAFETY: our event.
            unsafe { sys::SetEvent(self.stop) };
        }
    }

    /// Starts the thread if a sound waits for one. While a caller has or
    /// awaits its turn that is left to the caller, at its end.
    fn start_thread(&mut self) -> bool {
        const PIN_FROM_ADDRESS: u32 = 1 | 4; // GET_MODULE_HANDLE_EX_FLAG_
        if self.next.is_none() || self.thread || self.callers != 0 {
            return true;
        }
        let mut module = 0;
        // SAFETY: an address in winmm and a valid out pointer (FreeLibrary
        // must not unmap the code of the thread); a thread of ours, whose
        // handle is not needed.
        unsafe {
            sys::GetModuleHandleExW(PIN_FROM_ADDRESS, run as ThreadProc as *const u16, &mut module);
            let thread = sys::CreateThread(0, 0, run, 0, 0, core::ptr::null_mut());
            if thread == 0 {
                self.next = None;
                return false;
            }
            sys::CloseHandle(thread);
        }
        self.thread = true;
        true
    }
}

/// The thread of the asynchronous sounds. It ends with the last of them, so
/// that it never keeps a process alive.
unsafe extern "system" fn run(_: usize) -> u32 {
    loop {
        let turn = TURN.lock();
        let mut state = STATE.lock();
        let job = if state.callers == 0 { state.next.take() } else { None };
        let Some(job) = job else {
            state.thread = false;
            return 0;
        };
        state.playing = true;
        let stop = state.stop;
        // SAFETY: our event; what was stopped before is over.
        unsafe { sys::ResetEvent(stop) };
        drop(state);
        job.sound.play(job.looped, stop);
        STATE.lock().playing = false;
        drop(turn);
    }
}

/// Whether a sound plays or is about to.
fn busy() -> bool {
    let state = STATE.lock();
    state.playing || state.next.is_some() || state.callers != 0
}

/// Stops the asynchronous sound, waits until a synchronous one of another
/// thread has ended, and does `what` (with the event that is never set)
/// before anything else plays.
fn in_turn(what: impl FnOnce(usize) -> bool) -> bool {
    let mut state = STATE.lock();
    if !state.ready() {
        return false;
    }
    state.callers += 1;
    state.interrupt();
    let never = state.never;
    drop(state);
    let turn = TURN.lock();
    let done = what(never);
    drop(turn);
    let mut state = STATE.lock();
    state.callers -= 1;
    state.start_thread();
    done
}

/// Plays a sound in place of the asynchronous one, without waiting.
fn in_background(job: Job) -> bool {
    let mut state = STATE.lock();
    if !state.ready() {
        return false;
    }
    state.interrupt();
    state.next = Some(job);
    state.start_thread()
}

// ------------------------------------------------- finding sounds ----

enum Found {
    Sound(Sound),
    /// A system sound that the user has switched off.
    Silence,
    /// A file, but no WAV file, or not all of it.
    Broken,
    Missing,
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn same(text: &[u16], ascii: &str) -> bool {
    text.len() == ascii.len() && text.iter().zip(ascii.bytes()).all(|(&a, b)| u8::try_from(a).is_ok_and(|a| a.eq_ignore_ascii_case(&b)))
}

/// An environment variable; empty when it is not set.
fn variable(name: &str) -> Vec<u16> {
    let name = sys::zero_ended(&utf16(name));
    // SAFETY: a zero-terminated name; the length is asked for first.
    unsafe {
        let size = sys::GetEnvironmentVariableW(name.as_ptr(), core::ptr::null_mut(), 0);
        let mut text = alloc::vec![0u16; size as usize];
        let n = sys::GetEnvironmentVariableW(name.as_ptr(), text.as_mut_ptr(), size);
        // (Another thread may have made it longer meanwhile.)
        text.truncate(if n < size { n as usize } else { 0 });
        text
    }
}

/// The directory and the name, without its ending, of the program's file.
fn program() -> (Vec<u16>, Vec<u16>) {
    let mut path = alloc::vec![0u16; 1024];
    // SAFETY: a buffer of that many characters.
    let n = unsafe { sys::GetModuleFileNameW(0, path.as_mut_ptr(), path.len() as u32) };
    path.truncate(n as usize);
    let slash = path.iter().rposition(|&c| c == u16::from(b'\\')).unwrap_or(0);
    let mut name = path.split_off(slash);
    if let Some(dot) = name.iter().rposition(|&c| c == u16::from(b'.')) {
        name.truncate(dot);
    }
    if !name.is_empty() {
        name.remove(0); // the backslash
    }
    (path, name)
}

fn exists(path: &[u16]) -> bool {
    let path = sys::zero_ended(path);
    // SAFETY: a zero-terminated path.
    unsafe { sys::GetFileAttributesW(path.as_ptr()) != u32::MAX }
}

/// Looks for a file in the current directory, the program's, Windows's, the
/// system's and those of the PATH; ".wav" may be missing.
fn find_file(name: &[u16]) -> Option<Vec<u16>> {
    let slash = |c: u16| c == u16::from(b'\\') || c == u16::from(b'/');
    let last = name.iter().rposition(|&c| slash(c)).map_or(0, |i| i + 1);
    let bare = !name[last..].contains(&u16::from(b'.'));
    let try_in = |directory: &[u16]| {
        let mut path = directory.to_vec();
        if !path.is_empty() && !path.last().is_some_and(|&c| slash(c)) {
            path.push(u16::from(b'\\'));
        }
        path.extend_from_slice(name);
        if exists(&path) {
            return Some(path);
        }
        path.extend(".wav".encode_utf16());
        (bare && exists(&path)).then_some(path)
    };
    if let Some(path) = try_in(&[]) {
        return Some(path);
    }
    let absolute = name.first().is_some_and(|&c| slash(c)) || name.get(1) == Some(&u16::from(b':'));
    if absolute {
        return None;
    }
    let windows = variable("SystemRoot");
    let mut system = windows.clone();
    system.extend("\\System32".encode_utf16());
    let path = variable("PATH");
    let listed = path.split(|&c| c == u16::from(b';')).map(|d| match d {
        [first, inner @ .., last] if *first == u16::from(b'"') && last == first => inner,
        _ => d,
    });
    [&program().0[..], &windows[..], &system[..]].into_iter().chain(listed).filter(|d| !d.is_empty()).find_map(try_in)
}

/// Reads a file whole.
fn load(path: &[u16]) -> Found {
    const GENERIC_READ: u32 = 0x8000_0000;
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    let path = sys::zero_ended(path);
    // SAFETY: a zero-terminated path.
    let file = unsafe { sys::CreateFileW(path.as_ptr(), GENERIC_READ, SHARE_ALL, 0, OPEN_EXISTING, 0, 0) };
    if file == sys::INVALID_HANDLE_VALUE {
        return Found::Missing;
    }
    let mut size = 0i64;
    let mut bytes: Vec<u8> = Vec::new();
    // SAFETY: our handle; every read goes into the room reserved, and only
    // what was read counts.
    unsafe {
        sys::GetFileSizeEx(file, &mut size);
        if usize::try_from(size).is_ok_and(|size| bytes.try_reserve_exact(size).is_ok()) {
            while (bytes.len() as i64) < size {
                let want = (size - bytes.len() as i64).min(1 << 24) as u32;
                let mut done = 0;
                let ok = sys::ReadFile(file, bytes.as_mut_ptr().add(bytes.len()), want, &mut done, 0);
                if ok == 0 || done == 0 {
                    break;
                }
                bytes.set_len(bytes.len() + done as usize);
            }
        }
        sys::CloseHandle(file);
    }
    let sound = Sound::File(bytes);
    if sound.parts().is_some() { Found::Sound(sound) } else { Found::Broken }
}

/// The system sound `alias`, the program's own first if `own`; `None` when
/// there is no such alias.
fn system_sound(alias: &[u16], own: bool) -> Option<Found> {
    if alias.contains(&u16::from(b'\\')) {
        return None;
    }
    let default = utf16(".Default");
    let alias = if same(alias, "SystemDefault") { &default[..] } else { alias };
    let schemes = [own.then(|| program().1), Some(default.clone())];
    for scheme in schemes.into_iter().flatten() {
        let mut key = utf16("AppEvents\\Schemes\\Apps\\");
        key.extend_from_slice(&scheme);
        key.push(u16::from(b'\\'));
        key.extend_from_slice(alias);
        key.extend("\\.Current".encode_utf16());
        let Some(mut file) = sys::user_string(&key, &[]) else {
            continue;
        };
        if file.is_empty() {
            return Some(Found::Silence);
        }
        // A name alone is one of the system's sounds, as for MessageBeep
        // (`source` in desktop/sounds/src/settings.rs).
        if !file.contains(&u16::from(b'\\')) {
            file.splice(..0, DIR.encode_utf16().chain([u16::from(b'\\')]));
        }
        if let Some(found @ Found::Sound(_)) = find_file(&file).map(|path| load(&path)) {
            return Some(found);
        }
    }
    // OpOS's own, for a system that is not installed.
    let alias = alloc::string::String::from_utf16_lossy(alias);
    opos_sounds::file(&alias).map(|bytes| Found::Sound(Sound::BuiltIn(bytes)))
}

/// What a name stands for: a system sound, or else a file.
fn named(name: &[u16], flags: u32) -> Found {
    let own = flags & SND_APPLICATION != 0;
    if flags & SND_FILENAME == 0 {
        if let Some(found) = system_sound(name, own) {
            return found;
        }
    }
    let found = match find_file(name) {
        Some(path) => load(&path),
        None => {
            // SAFETY: only sets this thread's error.
            unsafe { sys::SetLastError(ERROR_FILE_NOT_FOUND) };
            Found::Missing
        }
    };
    if matches!(found, Found::Missing) && flags & SND_NODEFAULT == 0 {
        return system_sound(&utf16(".Default"), own).unwrap_or(found);
    }
    found
}

/// The alias of one of SND_ALIAS_ID's numbers: two characters, the first in
/// the low byte.
fn alias_of(id: usize) -> Option<&'static str> {
    let id = u16::try_from(id).ok()?;
    Some(match &id.to_le_bytes() {
        b"S*" => "SystemAsterisk",
        b"S?" => "SystemQuestion",
        b"SH" => "SystemHand",
        b"SE" => "SystemExit",
        b"SS" => "SystemStart",
        b"SW" => "SystemWelcome",
        b"S!" => "SystemExclamation",
        b"SD" => "SystemDefault",
        _ => return None,
    })
}

/// A resource of type "WAVE" or "SOUND".
///
/// # Safety
/// `name` is a resource's name (of the kind `ansi` says) or its number.
unsafe fn resource(module: usize, name: usize, ansi: bool) -> Option<Sound> {
    // SAFETY: the loader checks the module; names and types end in a zero.
    unsafe {
        let find = |ty: &[u8; 6]| {
            if ansi {
                sys::FindResourceA(module, name, ty.as_ptr() as usize)
            } else {
                sys::FindResourceW(module, name, ty.map(u16::from).as_ptr() as usize)
            }
        };
        let mut entry = find(b"WAVE\0\0");
        if entry == 0 {
            entry = find(b"SOUND\0");
        }
        if entry == 0 {
            return None;
        }
        let size = sys::SizeofResource(module, entry) as usize;
        let bytes = sys::LockResource(sys::LoadResource(module, entry));
        (!bytes.is_null()).then_some(Sound::Memory(bytes as usize, size))
    }
}

/// PlaySound for both kinds of names.
///
/// # Safety
/// `name` is null or what `flags` say: a zero-terminated string, a WAV file
/// in memory, or a number.
unsafe fn play(name: usize, ansi: bool, module: usize, flags: u32) -> bool {
    let is = |all: u32| flags & all == all;
    if flags & !VALID != 0 {
        return false;
    }
    let fail = |error: u32| {
        // SAFETY: only sets this thread's error.
        unsafe { sys::SetLastError(error) };
        false
    };
    let mut text = None;
    if name != 0 && !is(SND_MEMORY) && !is(SND_ALIAS_ID) {
        // SAFETY: a string, by the caller's promise.
        let mut wide = unsafe { if ansi { sys::widen(name as *const u8) } else { sys::wide(name as *const u16).to_vec() } };
        if ansi {
            wide.pop(); // its zero
        }
        if wide.len() > LONGEST_NAME {
            return fail(ERROR_INSUFFICIENT_BUFFER);
        }
        text = Some(wide);
    }
    if is(SND_NOSTOP) && busy() {
        return false;
    }
    let found = if is(SND_RESOURCE) {
        // SAFETY: a resource's name, by the caller's promise.
        match unsafe { resource(module, name, ansi) } {
            Some(sound) => Found::Sound(sound),
            None => return false,
        }
    } else if name == 0 {
        if is(SND_ASYNC) {
            STATE.lock().interrupt();
            return true;
        }
        return in_turn(|_| true);
    } else if is(SND_MEMORY) {
        Found::Sound(Sound::Memory(name, isize::MAX as usize))
    } else if let Some(text) = text {
        if text.is_empty() {
            return true;
        }
        named(&text, flags)
    } else {
        match alias_of(name) {
            Some(alias) => named(&utf16(alias), flags),
            None => return fail(ERROR_RESOURCE_NAME_NOT_FOUND),
        }
    };
    match found {
        Found::Sound(sound) if is(SND_ASYNC) => sound.is_wave() && sound.kept().is_some_and(|sound| in_background(Job { sound, looped: is(SND_LOOP) })),
        // (Without SND_ASYNC, SND_LOOP plays the sound once.)
        Found::Sound(sound) => in_turn(|never| sound.play(false, never)),
        Found::Silence => true,
        // An asynchronous call does not tell.
        Found::Broken | Found::Missing => is(SND_ASYNC),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PlaySoundA(name: *const u8, module: usize, flags: u32) -> i32 {
    // SAFETY: the caller's name.
    i32::from(unsafe { play(name as usize, true, module, flags) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PlaySoundW(name: *const u16, module: usize, flags: u32) -> i32 {
    // SAFETY: the caller's name.
    i32::from(unsafe { play(name as usize, false, module, flags) })
}

/// PlaySoundA by its name of old (Windows also exports it as number 2).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PlaySound(name: *const u8, module: usize, flags: u32) -> i32 {
    // SAFETY: the caller's name.
    i32::from(unsafe { play(name as usize, true, module, flags) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn sndPlaySoundA(name: *const u8, flags: u32) -> i32 {
    // SAFETY: the caller's name.
    i32::from(unsafe { play(name as usize, true, 0, flags) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn sndPlaySoundW(name: *const u16, flags: u32) -> i32 {
    // SAFETY: the caller's name.
    i32::from(unsafe { play(name as usize, false, 0, flags) })
}
