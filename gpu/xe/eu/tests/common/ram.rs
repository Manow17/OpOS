//! Memory for batches and messages, from address 0 on.
#![allow(dead_code)]

use opos_xe::Frames;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub struct Ram(Vec<AtomicU64>);

impl Ram {
    pub fn new(bytes: usize) -> Ram {
        Ram((0..bytes.div_ceil(8)).map(|_| AtomicU64::new(0)).collect())
    }

    pub fn put(&self, at: u64, bytes: &[u8]) {
        for (n, b) in bytes.iter().enumerate() {
            let at = at + n as u64;
            let shift = at % 8 * 8;
            let old = self.0[at as usize / 8].load(Relaxed);
            self.0[at as usize / 8].store(old & !(0xff << shift) | u64::from(*b) << shift, Relaxed);
        }
    }

    pub fn words(&self, at: u64, words: &[u32]) {
        for (n, w) in words.iter().enumerate() {
            self.put(at + n as u64 * 4, &w.to_le_bytes());
        }
    }

    pub fn get(&self, at: u64, count: usize) -> Vec<u8> {
        (at..at + count as u64).map(|a| (self.0[a as usize / 8].load(Relaxed) >> (a % 8 * 8)) as u8).collect()
    }

    pub fn word(&self, at: u64) -> u32 {
        u32::from_le_bytes(self.get(at, 4).try_into().unwrap())
    }
}

impl Frames for Ram {
    fn take(&self) -> Option<u64> {
        None
    }
    fn give(&self, _: u64) {}
    fn read(&self, address: u64) -> u64 {
        assert_eq!(address % 8, 0);
        self.0.get(address as usize / 8).map_or(0, |w| w.load(Relaxed))
    }
    fn write(&self, address: u64, value: u64) {
        assert_eq!(address % 8, 0);
        // Like the engine's addresses, more than there is memory behind.
        if let Some(word) = self.0.get(address as usize / 8) {
            word.store(value, Relaxed);
        }
    }
    fn flush(&self, _: u64, _: u64) {}
    fn now(&self) -> u64 {
        0
    }
}
