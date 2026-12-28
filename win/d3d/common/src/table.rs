//! A map by hash that forgets what nobody uses.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::cell::Cell;
use core::hash::{Hash, Hasher};

/// Below so many entries nothing is ever forgotten.
const LEAST: usize = 2048;

/// Keys to values. Whenever it has doubled, the entries go that `idle` names and
/// that nobody asked for since the time before, so that a program that makes
/// new things for ever does not fill the memory, and one that goes on with old
/// ones keeps them.
pub struct Table<K, V> {
    entries: BTreeMap<u64, Vec<Entry<K, V>>>,
    count: usize,
    /// How many entries it takes to look for idle ones.
    sweep: usize,
    idle: fn(&K, &V) -> bool,
}

struct Entry<K, V> {
    key: K,
    value: V,
    asked: Cell<bool>,
}

impl<K: Hash + Eq, V> Table<K, V> {
    pub fn new(idle: fn(&K, &V) -> bool) -> Table<K, V> {
        Table { entries: BTreeMap::new(), count: 0, sweep: LEAST, idle }
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        let entry = self.entries.get(&hash(key))?.iter().find(|e| e.key == *key)?;
        entry.asked.set(true);
        Some(&entry.value)
    }

    /// What is there for `key`, else `make`'s.
    pub fn get_or(&mut self, key: &K, make: impl FnOnce() -> V) -> &V
    where
        K: Clone,
    {
        if self.count >= self.sweep && self.get(key).is_none() {
            self.forget();
        }
        let same = self.entries.entry(hash(key)).or_default();
        let at = same.iter().position(|e| e.key == *key).unwrap_or_else(|| {
            same.push(Entry { key: key.clone(), value: make(), asked: Cell::default() });
            self.count += 1;
            same.len() - 1
        });
        same[at].asked.set(true);
        &same[at].value
    }

    pub fn remove(&mut self, key: &K) {
        let at = hash(key);
        if let Some(same) = self.entries.get_mut(&at) {
            let before = same.len();
            same.retain(|e| e.key != *key);
            self.count -= before - same.len();
            if same.is_empty() {
                self.entries.remove(&at);
            }
        }
    }

    fn forget(&mut self) {
        let idle = self.idle;
        self.entries.retain(|_, same| {
            same.retain(|e| e.asked.take() || !idle(&e.key, &e.value));
            !same.is_empty()
        });
        self.count = self.entries.values().map(Vec::len).sum();
        self.sweep = (self.count * 2).max(LEAST);
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.count
    }
}

/// Multiplies and turns, eight bytes at a time. Keys are compared besides.
struct Mix(u64);

impl Mix {
    fn add(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(23) ^ word).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
}

impl Hasher for Mix {
    fn write(&mut self, bytes: &[u8]) {
        for some in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..some.len()].copy_from_slice(some);
            self.add(u64::from_le_bytes(word));
        }
    }
    fn write_u8(&mut self, v: u8) {
        self.add(v.into());
    }
    fn write_u32(&mut self, v: u32) {
        self.add(v.into());
    }
    fn write_u64(&mut self, v: u64) {
        self.add(v);
    }
    fn write_usize(&mut self, v: usize) {
        self.add(v as u64);
    }
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
    }
}

pub fn hash(key: &impl Hash) -> u64 {
    let mut mix = Mix(0);
    key.hash(&mut mix);
    mix.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_forgets_only_what_is_idle() {
        let mut t: Table<u32, u32> = Table::new(|_, v| *v % 2 == 0);
        for i in 0..100_000 {
            assert_eq!(*t.get_or(&i, || i), i);
            assert_eq!(*t.get_or(&i, || panic!("it is there")), i);
        }
        assert!((0..100_000).filter(|i| i % 2 == 1).all(|i| t.get(&i) == Some(&i)));
        assert!(t.len() < 100_000);
        t.remove(&1);
        assert_eq!(t.get(&1), None);
        // What is asked for again and again stays, idle or not.
        for i in 200_000..300_000 {
            t.get_or(&i, || i * 2);
            assert_eq!(*t.get_or(&500_000, || i * 2), 400_000);
        }
    }

    #[test]
    fn small_numbers_have_hashes_of_their_own() {
        let mut all: Vec<u64> = (0..100_000_u32).map(|i| hash(&(i % 317, i / 317))).collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 100_000);
    }
}
