//! The system sounds: what each is called, playing one, and whether they
//! are on. The shell plays them (for MessageBeep, which reaches it as the
//! shell hook's `HSHELL_OPOS_SOUND`, and for its own notifications) and
//! Settings turns them on and off.
//!
//! This is the seam alone: Phase 7 piece 20 fills it with the registry's
//! names (`HKCU\AppEvents\Schemes\Apps\.Default\<alias>\.Current`), the WAV
//! files of `C:\Windows\Media` and a thread that plays them. Until then
//! nothing plays and the sounds are off.

#![no_std]

/// A system sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// The default beep (MB_OK).
    Default,
    Asterisk,
    Exclamation,
    Hand,
    Question,
    /// A toast of the shell.
    Notification,
}

/// Its alias: the key under `HKCU\AppEvents\Schemes\Apps\.Default`, the
/// name PlaySound takes with SND_ALIAS.
pub fn alias(sound: &Sound) -> &'static str {
    match sound {
        Sound::Default => ".Default",
        Sound::Asterisk => "SystemAsterisk",
        Sound::Exclamation => "SystemExclamation",
        Sound::Hand => "SystemHand",
        Sound::Question => "SystemQuestion",
        Sound::Notification => "Notification.Default",
    }
}

/// Plays `sound` on a thread of its own and returns at once; false: the
/// sounds are off or it has none (always, until piece 20).
pub fn play(_sound: &Sound) -> bool {
    false
}

/// Whether the system sounds are on.
pub fn enabled() -> bool {
    false
}

/// Turns the system sounds on or off (nothing, until piece 20).
pub fn set_enabled(_on: bool) {}

/// The sound built in for an alias, a WAV file; winmm's PlaySound uses it
/// where OpOS is not installed and so has no `C:\Windows\Media`.
pub fn file(_alias: &str) -> Option<&'static [u8]> {
    None
}
