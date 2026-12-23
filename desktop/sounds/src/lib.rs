//! The system sounds: what the shell plays for MessageBeep and for
//! notifications, and what Settings turns on and off.
//!
//! * [`play`] starts a sound on a thread of its own and returns at once;
//!   a newer sound takes the place of the one that plays (`player`).
//! * Which file an event plays, and whether sounds are on, is in the
//!   registry where Windows has it, so PlaySound's aliases follow the same
//!   settings (`settings`; the names are in `opos_winabi::sounds`).
//! * [`file`] gives the sounds built in: what plays where the registry or
//!   the disk has none. winmm.dll uses this part only.
//!
//! `no_std` with `alloc`; the program that links it brings the allocator.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

mod player;
mod settings;
mod sys;
#[cfg(test)]
mod tests;

use opos_winabi::sounds::{EVENTS, Event};

/// An event with a sound, in the order of [`EVENTS`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sound {
    Default,
    Asterisk,
    Exclamation,
    Hand,
    Question,
    Notification,
}

pub const SOUNDS: [Sound; 6] = [Sound::Default, Sound::Asterisk, Sound::Exclamation, Sound::Hand, Sound::Question, Sound::Notification];

/// The files built in, in the order of [`EVENTS`].
static FILES: [&[u8]; EVENTS.len()] = [
    include_bytes!("../media/Windows Background.wav"),
    include_bytes!("../media/Windows Ding.wav"),
    include_bytes!("../media/Windows Exclamation.wav"),
    include_bytes!("../media/Windows Critical Stop.wav"),
    include_bytes!("../media/Windows Balloon.wav"),
    include_bytes!("../media/Windows Notify System Generic.wav"),
];

impl Sound {
    /// The sound of MessageBeep's argument (an `MB_ICON*`; 0, 0xFFFFFFFF
    /// and whatever else there is give the default beep).
    pub fn of_beep(kind: u32) -> Sound {
        match kind {
            0x10 => Sound::Hand,
            0x20 => Sound::Question,
            0x30 => Sound::Exclamation,
            0x40 => Sound::Asterisk,
            _ => Sound::Default,
        }
    }
}

fn event(sound: &Sound) -> &'static Event {
    static ALL: [Event; SOUNDS.len()] = EVENTS;
    &ALL[*sound as usize]
}

fn built_in(sound: &Sound) -> &'static [u8] {
    FILES[*sound as usize]
}

/// The sound's name in the registry and for PlaySound.
pub fn alias(sound: &Sound) -> &'static str {
    event(sound).alias
}

/// The sound's name for people.
pub fn label(sound: &Sound) -> &'static str {
    event(sound).label
}

/// Plays the sound on a thread of its own, in place of the one that plays,
/// and returns at once. False if sounds are off, the event has none or no
/// thread could be made.
pub fn play(sound: &Sound) -> bool {
    settings::source(&settings::User, sound) != settings::Source::Nothing && player::request(*sound)
}

/// Whether the user has the system sounds on.
pub fn enabled() -> bool {
    settings::enabled(&settings::User)
}

/// Turns the system sounds on or off, for PlaySound's aliases too.
pub fn set_enabled(on: bool) {
    settings::set_enabled(&mut settings::User, on);
}

/// The WAV file built in for a PlaySound alias, in any case;
/// "SystemDefault" is ".Default" too.
pub fn file(alias: &str) -> Option<&'static [u8]> {
    let alias = if alias.eq_ignore_ascii_case("SystemDefault") { ".Default" } else { alias };
    EVENTS.iter().position(|e| e.alias.eq_ignore_ascii_case(alias)).map(|i| FILES[i])
}
