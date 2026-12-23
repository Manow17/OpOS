//! What `windows/warp.cpp` recorded on Windows, and the numbers it was given:
//! both sides make them with the same generator.
//!
//! The files in `warp/` hold hashes where the bits must be equal. To see which
//! values differ, run `warp dump <folder>` on Windows and the tests with
//! `OPOS_WARP_DUMP=<folder>`.
#![allow(dead_code)] // each test file uses its part

use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct Record {
    parts: HashMap<String, Vec<u8>>,
    /// Every value is there, not hashes and halves.
    pub whole: bool,
}

impl Record {
    pub fn open(file: &str) -> Record {
        let dump = std::env::var_os("OPOS_WARP_DUMP").map(PathBuf::from);
        let whole = dump.is_some();
        let folder = dump.unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("warp"));
        let bytes = std::fs::read(folder.join(file)).expect("a recording of WARP");
        let mut parts = HashMap::new();
        let mut rest = &bytes[..];
        let take = |rest: &mut &[u8]| {
            let (length, after) = rest.split_at(4);
            let (part, after) = after.split_at(u32::from_le_bytes(length.try_into().unwrap()) as usize);
            *rest = after;
            part.to_vec()
        };
        while !rest.is_empty() {
            let name = String::from_utf8(take(&mut rest)).unwrap();
            parts.insert(name, take(&mut rest));
        }
        Record { parts, whole }
    }

    pub fn has(&self, name: &str) -> bool {
        self.parts.contains_key(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.parts.keys().map(String::as_str)
    }

    pub fn bytes(&self, name: &str) -> &[u8] {
        &self.parts[name]
    }

    /// Four halves an item.
    pub fn halves(&self, name: &str) -> Vec<[f32; 4]> {
        let half = |b: &[u8]| f32::from_bits(opos_texture::load(opos_gputypes::Format::R16Float, b)[0]);
        self.parts[name].as_chunks::<8>().0.iter().map(|c| core::array::from_fn(|i| half(&c[i * 2..]))).collect()
    }

    /// Four floats an item.
    pub fn floats(&self, name: &str) -> Vec<[f32; 4]> {
        self.parts[name].as_chunks::<16>().0.iter().map(|c| words(c)).map(|w| w.map(f32::from_bits)).collect()
    }

    /// Compares items of `item` bytes with those recorded as a hash for each
    /// `piece` bytes. Gives what differs, in words.
    pub fn compare(&self, name: &str, mine: &[u8], item: usize, piece: usize) -> Result<(), String> {
        let theirs = &self.parts[name];
        if self.whole {
            let wrong: Vec<usize> =
                (0..mine.len() / item).filter(|i| mine[i * item..][..item] != theirs[i * item..][..item]).collect();
            if wrong.is_empty() {
                return Ok(());
            }
            let mut text = format!("{name}: {} of {} differ", wrong.len(), mine.len() / item);
            for &i in wrong.iter().take(6) {
                text += &format!("\n  {i}: {} here, {} in WARP", show(&mine[i * item..][..item]), show(&theirs[i * item..][..item]));
            }
            return Err(text);
        }
        let wrong: Vec<usize> = mine
            .chunks(piece)
            .zip(theirs.as_chunks::<8>().0)
            .enumerate()
            .filter(|(_, (mine, theirs))| hash(mine) != u64::from_le_bytes(**theirs))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(mine.len().div_ceil(piece) * 8, theirs.len(), "{name}: another length");
        if wrong.is_empty() { Ok(()) } else { Err(format!("{name}: pieces {wrong:?} differ")) }
    }
}

fn show(bytes: &[u8]) -> String {
    bytes.chunks(4).map(|w| w.iter().rev().map(|b| format!("{b:02x}")).collect::<String>()).collect::<Vec<_>>().join(" ")
}

pub fn words(bytes: &[u8; 16]) -> [u32; 4] {
    core::array::from_fn(|i| u32::from_le_bytes(bytes[i * 4..][..4].try_into().unwrap()))
}

fn hash(bytes: &[u8]) -> u64 {
    bytes.as_chunks::<4>().0.iter().fold(0xcbf2_9ce4_8422_2325, |h, w| {
        (h ^ u32::from_le_bytes(*w) as u64).wrapping_mul(0x100_0000_01b3)
    })
}

/// splitmix64, as in `windows/warp.h`.
pub struct Random(pub u64);

impl Random {
    pub fn word(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ z >> 31) >> 32) as u32
    }

    pub fn below(&mut self, n: u32) -> u32 {
        (self.word() as u64 * n as u64 >> 32) as u32
    }

    pub fn between(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * ((self.word() >> 16) as f32 / 65536.0)
    }

    pub fn bytes(&mut self, count: usize) -> Vec<u8> {
        (0..count.div_ceil(4)).flat_map(|_| self.word().to_le_bytes()).take(count).collect()
    }
}

/// One NaN stands for all.
pub fn one_nan(v: u32) -> u32 {
    if v & 0x7fff_ffff > 0x7f80_0000 { 0x7fc0_0000 } else { v }
}

pub fn flat(values: impl IntoIterator<Item = [u32; 4]>) -> Vec<u8> {
    values.into_iter().flatten().flat_map(|v| one_nan(v).to_le_bytes()).collect()
}

/// Fails with everything that went wrong.
pub fn all(results: impl IntoIterator<Item = Result<(), String>>) {
    let wrong: Vec<String> = results.into_iter().filter_map(Result::err).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
