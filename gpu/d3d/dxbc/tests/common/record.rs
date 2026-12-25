//! Reads the judge's files: the world every shader sees, and case by case a
//! shader and what WARP made of it.
//!
//! `tests/data` has a selection, packed. `OPOS_DXBC_WARP=<folder>` takes
//! others: all that the judge wrote into that folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// By kind (`b`, `t`, `u`, `c`, `o`, `d`, `i`, `s`) and number.
pub type Chunks = BTreeMap<(char, u8), Vec<u8>>;

pub struct Case {
    pub name: String,
    pub samples: u32,
    pub inexact: bool,
    pub code: Vec<u8>,
    pub chunks: Chunks,
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Vec<u8> {
        let (part, rest) = self.0.split_at(n);
        self.0 = rest;
        part.to_vec()
    }

    fn word(&mut self) -> usize {
        u32::from_le_bytes(self.take(4).try_into().unwrap()) as usize
    }

    fn chunk(&mut self, to: &mut Chunks) {
        let head = self.take(4);
        let size = self.word();
        to.insert((head[0].into(), head[1]), self.take(size));
    }
}

fn file(name: &str) -> Vec<u8> {
    if let Some(folder) = std::env::var_os("OPOS_DXBC_WARP") {
        return std::fs::read(PathBuf::from(folder).join(format!("{name}.bin"))).expect("the judge's file");
    }
    unpack(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/data/{name}.z")))
}

/// What `windows/pack.py` packed.
pub fn unpack(file: &Path) -> Vec<u8> {
    let packed = std::fs::read(file).expect("a recording of WARP");
    let (size, packed) = packed.split_at(4);
    let mut all = vec![0; u32::from_le_bytes(size.try_into().unwrap()) as usize];
    assert_eq!(opos_inflate::inflate::zlib(packed, &mut all), Ok(all.len()));
    all
}

pub fn world() -> Chunks {
    world_of(&file("world"))
}

pub fn world_of(bytes: &[u8]) -> Chunks {
    let mut r = Reader(bytes);
    let mut all = Chunks::new();
    while !r.0.is_empty() {
        r.chunk(&mut all);
    }
    all
}

const STAGES: [&str; 6] = ["ps", "vs", "gs", "hs", "ds", "cs"];

pub fn cases() -> Vec<Case> {
    cases_of(&file("records"))
}

pub fn cases_of(bytes: &[u8]) -> Vec<Case> {
    let mut r = Reader(bytes);
    let mut all = Vec::new();
    while !r.0.is_empty() {
        assert_eq!(r.take(4), b"CASE");
        let length = r.take(2);
        let name = String::from_utf8(r.take(usize::from(length[0]) | usize::from(length[1]) << 8)).unwrap();
        let head = r.take(4);
        let size = r.word();
        let code = r.take(size);
        let mut chunks = Chunks::new();
        (0..r.word()).for_each(|_| r.chunk(&mut chunks));
        all.push(Case { name: format!("{} {name}", STAGES[usize::from(head[0])]), samples: head[1].into(), inexact: head[2] != 0, code, chunks });
    }
    all
}
