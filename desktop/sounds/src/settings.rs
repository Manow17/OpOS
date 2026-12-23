//! The sounds' settings, in the registry as Windows has them: the scheme
//! (off is Windows's "No Sounds", `.None`) and each event's file in its
//! key `.Current`, with OpOS's own in `.Default`.
//!
//! PlaySound reads `.Current` and not the scheme, so turning sounds off
//! empties every `.Current`. What it held waits in `.Modified` until they
//! are on again. An event the user chose no sound for has a `.Modified`
//! that is there and empty, which is how it stays silent afterwards.
//!
//! The scheme's name is written once every event is done, so a change cut
//! short is not taken as made, and making it again completes it. (That is
//! why `.Modified` is kept even for an event with OpOS's own file: without
//! it, a `.Current` emptied by the first try would look like a choice.)

use crate::{Sound, event, sys};
use alloc::format;
use alloc::string::String;
use opos_winabi::sounds::{CURRENT, DIR, EVENTS, EVENTS_KEY, Event, ORIGINAL, SCHEME_OFF, SCHEME_ON, SCHEMES};

/// The subkey that keeps what an event plays while sounds are off.
pub const MODIFIED: &str = ".Modified";

/// The default values of keys: the user's registry, or the tests' map.
pub trait Store {
    fn get(&self, path: &str) -> Option<String>;
    /// Makes the key if need be; whether the value was set.
    fn set(&mut self, path: &str, text: &str) -> bool;
    /// Deletes the key.
    fn remove(&mut self, path: &str);
}

/// HKEY_CURRENT_USER.
pub struct User;

impl Store for User {
    fn get(&self, path: &str) -> Option<String> {
        sys::text(path)
    }

    fn set(&mut self, path: &str, text: &str) -> bool {
        sys::set_text(path, text)
    }

    fn remove(&mut self, path: &str) {
        sys::delete_key(path);
    }
}

/// Where an event's sound comes from.
#[derive(PartialEq, Eq, Debug)]
pub enum Source {
    /// Sounds are off, or this event has none.
    Nothing,
    BuiltIn,
    /// This file, or the one built in if it cannot be played.
    File(String),
}

/// The path of an event's subkey.
pub fn key(event: &Event, sub: &str) -> String {
    format!("{EVENTS_KEY}\\{}\\{sub}", event.alias)
}

/// The file OpOS gives the event.
fn original(store: &impl Store, event: &Event) -> String {
    store.get(&key(event, ORIGINAL)).unwrap_or_else(|| format!("{DIR}\\{}", event.file))
}

pub fn enabled(store: &impl Store) -> bool {
    store.get(SCHEMES).is_none_or(|s| !s.eq_ignore_ascii_case(SCHEME_OFF))
}

pub fn source(store: &impl Store, sound: &Sound) -> Source {
    if !enabled(store) {
        return Source::Nothing;
    }
    match store.get(&key(event(sound), CURRENT)) {
        None => Source::BuiltIn,
        Some(path) if path.is_empty() => Source::Nothing,
        Some(path) if path.contains('\\') => Source::File(path),
        Some(name) => Source::File(format!("{DIR}\\{name}")),
    }
}

/// Turns sounds on or off; nothing is written if they are so already.
/// False if the registry took only part of it: the scheme is as before.
pub fn set_enabled(store: &mut impl Store, on: bool) -> bool {
    match on {
        on if on == enabled(store) => true,
        true => restore(store),
        false => silence(store),
    }
}

fn silence(store: &mut impl Store) -> bool {
    EVENTS.iter().all(|e| {
        let choice = store.get(&key(e, CURRENT)).unwrap_or_else(|| original(store, e));
        // Empty with the choice kept: a change that was cut short.
        let kept = choice.is_empty() && store.get(&key(e, MODIFIED)).is_some();
        (kept || store.set(&key(e, MODIFIED), &choice)) && store.set(&key(e, CURRENT), "")
    }) && store.set(SCHEMES, SCHEME_OFF)
}

fn restore(store: &mut impl Store) -> bool {
    let done = EVENTS.iter().all(|e| {
        // A file named since they went off is the newer choice.
        if store.get(&key(e, CURRENT)).is_some_and(|c| !c.is_empty()) {
            return true;
        }
        let choice = store.get(&key(e, MODIFIED)).unwrap_or_else(|| original(store, e));
        store.set(&key(e, CURRENT), &choice)
    }) && store.set(SCHEMES, SCHEME_ON);
    // Only now: until the scheme is set, a second try needs them.
    if done {
        for e in &EVENTS {
            store.remove(&key(e, MODIFIED));
        }
    }
    done
}
