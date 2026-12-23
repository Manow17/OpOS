//! Host tests. They open no stream and write no registry: the settings
//! run on a map, and what the player gives its stream goes to a buffer.

use crate::player::{Clip, Tape};
use crate::settings::{MODIFIED, Source, Store, enabled, key, set_enabled, source};
use crate::{FILES, SOUNDS, Sound, alias, event, file, label};
use opos_winabi::sounds::{CURRENT, DIR, EVENTS, ORIGINAL, SCHEME_OFF, SCHEME_ON, SCHEMES};
use std::collections::BTreeMap;
use std::string::{String, ToString};
use std::vec::Vec;
use std::{format, vec};

// ----------------------------------------------------------- the table ----

#[test]
fn message_beeps_arguments() {
    let given = [0, 0x10, 0x20, 0x30, 0x40, 0x50, 0xFFFF_FFFF].map(Sound::of_beep);
    use Sound::*;
    assert_eq!(given, [Default, Hand, Question, Exclamation, Asterisk, Default, Default]);
}

#[test]
fn sounds_are_in_the_tables_order() {
    let aliases = [".Default", "SystemAsterisk", "SystemExclamation", "SystemHand", "SystemQuestion", "Notification.Default"];
    assert_eq!(SOUNDS.map(|s| alias(&s)), aliases);
    assert_eq!(label(&Sound::Hand), "Critical stop");
    for (i, s) in SOUNDS.iter().enumerate() {
        assert_eq!(*s as usize, i);
        assert!(core::ptr::eq(file(alias(s)).unwrap(), FILES[i]));
    }
}

#[test]
fn files_by_alias_in_any_case() {
    assert!(core::ptr::eq(file("SYSTEMDEFAULT").unwrap(), FILES[0]));
    assert!(core::ptr::eq(file("systemhand").unwrap(), FILES[3]));
    assert!(file("SystemStart").is_none());
    assert!(file("").is_none());
}

#[test]
fn files_built_in_are_the_tables_and_play() {
    for (e, built_in) in EVENTS.iter().zip(FILES) {
        let path = format!("{}/media/{}", env!("CARGO_MANIFEST_DIR"), e.file);
        assert!(std::fs::read(&path).unwrap() == built_in, "{} is not the file built in", e.file);
        assert!(Clip::new(built_in).is_some_and(|c| c.frames() != 0), "{} does not play", e.file);
    }
}

// -------------------------------------------------------- the settings ----

/// A registry that takes only so many changes.
struct Map {
    keys: BTreeMap<String, String>,
    changes: usize,
}

impl Store for Map {
    fn get(&self, path: &str) -> Option<String> {
        self.keys.get(path).cloned()
    }

    fn set(&mut self, path: &str, text: &str) -> bool {
        if self.changes == 0 {
            return false;
        }
        self.changes -= 1;
        self.keys.insert(path.to_string(), text.to_string());
        true
    }

    fn remove(&mut self, path: &str) {
        if self.changes != 0 {
            self.changes -= 1;
            self.keys.remove(path);
        }
    }
}

/// What the kernel puts into a new registry, with the user's own file for
/// one event and no sound for another.
fn chosen() -> Map {
    let mut keys = BTreeMap::new();
    for e in &EVENTS {
        for sub in [CURRENT, ORIGINAL] {
            keys.insert(key(e, sub), format!("{DIR}\\{}", e.file));
        }
    }
    keys.insert(SCHEMES.to_string(), SCHEME_ON.to_string());
    keys.insert(key(event(&Sound::Hand), CURRENT), "D:\\ouch.wav".to_string());
    keys.insert(key(event(&Sound::Question), CURRENT), String::new());
    Map { keys, changes: usize::MAX }
}

fn sources(map: &Map) -> Vec<Source> {
    SOUNDS.iter().map(|s| source(map, s)).collect()
}

#[test]
fn where_a_sound_comes_from() {
    let mut map = Map { keys: BTreeMap::new(), changes: usize::MAX };
    let current = key(event(&Sound::Asterisk), CURRENT);
    let mut with = |text: &str| {
        map.set(&current, text);
        source(&map, &Sound::Asterisk)
    };
    assert_eq!(with("C:\\a b.wav"), Source::File("C:\\a b.wav".to_string()));
    assert_eq!(with("ding.wav"), Source::File("C:\\Windows\\Media\\ding.wav".to_string()));
    assert_eq!(with(""), Source::Nothing);
    // An empty registry: on, with the files built in.
    assert!(enabled(&map));
    assert_eq!(source(&map, &Sound::Hand), Source::BuiltIn);
    map.set(SCHEMES, ".none");
    assert!(!enabled(&map));
    assert_eq!(source(&map, &Sound::Hand), Source::Nothing);
}

#[test]
fn off_and_on_give_back_what_was_chosen() {
    let mut map = chosen();
    let before = map.keys.clone();
    // On twice changes nothing.
    assert!(set_enabled(&mut map, true));
    assert_eq!(map.keys, before);

    assert!(set_enabled(&mut map, false));
    assert_eq!(map.get(SCHEMES).as_deref(), Some(SCHEME_OFF));
    assert!(EVENTS.iter().all(|e| map.get(&key(e, CURRENT)).as_deref() == Some("")));
    // What each played is kept, "no sound" too.
    let kept = |s: Sound| map.get(&key(event(&s), MODIFIED));
    assert_eq!(kept(Sound::Hand).as_deref(), Some("D:\\ouch.wav"));
    assert_eq!(kept(Sound::Question).as_deref(), Some(""));
    assert_eq!(kept(Sound::Default).as_deref(), Some("C:\\Windows\\Media\\Windows Background.wav"));
    // Off twice changes nothing.
    let off = map.keys.clone();
    assert!(set_enabled(&mut map, false));
    assert_eq!(map.keys, off);

    assert!(set_enabled(&mut map, true));
    assert_eq!(map.keys, before);
}

#[test]
fn a_file_named_while_off_stays() {
    let mut map = chosen();
    set_enabled(&mut map, false);
    map.set(&key(event(&Sound::Hand), CURRENT), "D:\\newer.wav");
    set_enabled(&mut map, true);
    assert_eq!(source(&map, &Sound::Hand), Source::File("D:\\newer.wav".to_string()));
}

#[test]
fn an_empty_registry_goes_off_and_on() {
    let mut map = Map { keys: BTreeMap::new(), changes: usize::MAX };
    set_enabled(&mut map, false);
    assert!(sources(&map).iter().all(|s| *s == Source::Nothing));
    set_enabled(&mut map, true);
    let own = |s: &Sound| Source::File(format!("{DIR}\\{}", event(s).file));
    assert_eq!(sources(&map), SOUNDS.iter().map(own).collect::<Vec<_>>());
}

#[test]
fn a_change_cut_short_loses_nothing() {
    let before = sources(&chosen());
    for changes in 0..40 {
        // Off, cut short; then off and on in full.
        let mut map = chosen();
        map.changes = changes;
        let done = set_enabled(&mut map, false);
        assert_eq!(done, !enabled(&map));
        map.changes = usize::MAX;
        set_enabled(&mut map, false);
        set_enabled(&mut map, true);
        assert_eq!(sources(&map), before, "off after {changes} changes");

        // On, cut short; then on in full, and off and on once more.
        set_enabled(&mut map, false);
        map.changes = changes;
        let done = set_enabled(&mut map, true);
        assert_eq!(done, enabled(&map));
        map.changes = usize::MAX;
        set_enabled(&mut map, true);
        assert_eq!(sources(&map), before, "on after {changes} changes");
        set_enabled(&mut map, false);
        set_enabled(&mut map, true);
        assert_eq!(sources(&map), before, "again, on after {changes} changes");
    }
}

// ---------------------------------------------------------- the player ----

/// A PCM file of 16-bit samples, its header saying whatever it is told.
fn wav(channels: u16, rate: u32, data: &[u8]) -> Vec<u8> {
    let frame = channels.wrapping_mul(2);
    let mut f = Vec::new();
    f.extend(b"RIFF");
    f.extend((36 + data.len() as u32).to_le_bytes());
    f.extend(b"WAVEfmt ");
    f.extend(16u32.to_le_bytes());
    f.extend(1u16.to_le_bytes());
    f.extend(channels.to_le_bytes());
    f.extend(rate.to_le_bytes());
    f.extend(rate.wrapping_mul(u32::from(frame)).to_le_bytes());
    f.extend(frame.to_le_bytes());
    f.extend(16u16.to_le_bytes());
    f.extend(b"data");
    f.extend((data.len() as u32).to_le_bytes());
    f.extend(data);
    f
}

fn samples(bytes: &[u8]) -> Vec<i16> {
    bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
}

#[test]
fn files_outside_a_streams_limits_are_refused() {
    let data = [1u8; 64];
    assert!(Clip::new(&wav(2, 48_000, &data)).is_some_and(|c| c.frames() == 16));
    for (channels, rate) in [(0, 48_000), (9, 48_000), (u16::MAX, 48_000), (2, 0), (2, 999), (2, 200_001), (2, u32::MAX)] {
        assert!(Clip::new(&wav(channels, rate, &data)).is_none(), "{channels} channels at {rate} Hz");
    }
    // Cut anywhere, a file gives whole frames or nothing.
    let whole = wav(2, 48_000, &data);
    for len in 0..whole.len() {
        if let Some(clip) = Clip::new(&whole[..len]) {
            let mut out = [0u8; 80];
            assert_eq!(Tape::new(&clip).put(&mut out), clip.frames());
        }
    }
}

#[test]
fn a_tape_gives_the_clip_as_it_is() {
    let data: Vec<u8> = (0..=255).collect();
    let file = wav(2, 8_000, &data);
    let clip = Clip::new(&file).unwrap();
    let mut tape = Tape::new(&clip);
    let mut got = Vec::new();
    // Room that ends within a frame takes whole frames only.
    for room in [0, 3, 10, 101, 400] {
        let mut out = vec![0u8; room];
        let n = tape.put(&mut out);
        got.extend_from_slice(&out[..n * 4]);
    }
    assert_eq!(got, data);
    assert_eq!((tape.next, tape.end), (64, 64));
}

#[test]
fn a_cut_fades_to_silence_in_5_ms() {
    let data: Vec<u8> = (0..1000).flat_map(|_| 20_000i16.to_le_bytes()).collect();
    let file = wav(1, 8_000, &data);
    let clip = Clip::new(&file).unwrap();
    assert_eq!(clip.fade(), 40);
    let mut tape = Tape::new(&clip);
    let mut out = vec![0u8; 200];
    assert_eq!(tape.put(&mut out), 100);
    tape.cut();
    // Cutting it again does not start the fade anew.
    let mut faded = Vec::new();
    for _ in 0..5 {
        let mut out = vec![0u8; 20];
        let n = tape.put(&mut out);
        faded.extend(samples(&out[..n * 2]));
        tape.cut();
    }
    assert_eq!(faded.len(), 40);
    assert_eq!(faded[39], 0);
    let mut last = 20_000;
    for s in faded {
        assert!((400..=600).contains(&(last - s)), "a step from {last} to {s}");
        last = s;
    }
    assert_eq!(tape.put(&mut out), 0);
}

#[test]
fn a_cut_near_the_end_adds_nothing() {
    let file = wav(1, 8_000, &[1; 60]);
    let clip = Clip::new(&file).unwrap();
    let mut tape = Tape::new(&clip);
    let mut out = [0u8; 40];
    assert_eq!(tape.put(&mut out), 20);
    tape.cut();
    assert_eq!(tape.put(&mut out), 10);
    assert_eq!(tape.put(&mut out), 0);
}
