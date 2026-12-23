//! The system sounds: which events have one, their files and where the
//! registry names them. Shared by the kernel (the registry's defaults, the
//! installer), `opos-sounds` and the sounds' generator.

/// Where the sounds' files lie on an installed system.
pub const DIR: &str = "C:\\Windows\\Media";
/// The same folder on the system volume, component by component.
pub const DIR_PARTS: [&str; 2] = ["Windows", "Media"];
/// The initrd carries each file under this prefix, with `_` for a space
/// (its names take no spaces).
pub const INITRD_PREFIX: &str = "Media/";

/// Below HKEY_CURRENT_USER: its default value names the scheme.
pub const SCHEMES: &str = "AppEvents\\Schemes";
/// The scheme with the sounds, and the one without any ("No Sounds").
pub const SCHEME_ON: &str = ".Default";
pub const SCHEME_OFF: &str = ".None";
/// Below HKEY_CURRENT_USER: a key for each event's alias. The default
/// value of its subkey [`CURRENT`] is the file played (empty: none), that
/// of [`ORIGINAL`] the file OpOS came with.
pub const EVENTS_KEY: &str = "AppEvents\\Schemes\\Apps\\.Default";
pub const CURRENT: &str = ".Current";
pub const ORIGINAL: &str = ".Default";

/// An event with a sound.
pub struct Event {
    /// Its name in the registry and for PlaySound.
    pub alias: &'static str,
    /// Its name for people.
    pub label: &'static str,
    /// Its file in [`DIR`].
    pub file: &'static str,
}

/// Every event, in the order of `opos_sounds::Sound`.
pub const EVENTS: [Event; 6] = [
    Event { alias: ".Default", label: "Default beep", file: "Windows Background.wav" },
    Event { alias: "SystemAsterisk", label: "Asterisk", file: "Windows Ding.wav" },
    Event { alias: "SystemExclamation", label: "Exclamation", file: "Windows Exclamation.wav" },
    Event { alias: "SystemHand", label: "Critical stop", file: "Windows Critical Stop.wav" },
    Event { alias: "SystemQuestion", label: "Question", file: "Windows Balloon.wav" },
    Event { alias: "Notification.Default", label: "Notification", file: "Windows Notify System Generic.wav" },
];
