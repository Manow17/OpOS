//! `src/riff.rs` on the host, on files in memory: known files, random
//! trees of chunks written and read back, and damaged files, which may
//! give any answer but no panic and no endless loop.

#[path = "../src/riff.rs"]
mod riff;

use riff::*;

const DATA: u32 = fourcc(b"data");
const WAVE: u32 = fourcc(b"WAVE");

/// A file in memory that counts its calls: more than a walk through it
/// can need is an endless loop.
struct Memory {
    bytes: Vec<u8>,
    at: i32,
    calls: usize,
    /// Whether it tells its length, as files on a disk do.
    measured: bool,
}

impl Memory {
    fn new(bytes: &[u8]) -> Self {
        Self { bytes: bytes.to_vec(), at: 0, calls: 0, measured: false }
    }
    fn count(&mut self) {
        self.calls += 1;
        assert!(self.calls <= 100 + 16 * self.bytes.len(), "endless");
    }
}

impl Io for Memory {
    fn read(&mut self, to: &mut [u8]) -> i32 {
        self.count();
        let rest = self.bytes.get(self.at as usize..).unwrap_or(&[]);
        let n = rest.len().min(to.len());
        to[..n].copy_from_slice(&rest[..n]);
        self.at += n as i32;
        n as i32
    }
    fn write(&mut self, bytes: &[u8]) -> i32 {
        let (from, to) = (self.at as usize, self.at as usize + bytes.len());
        self.bytes.resize(self.bytes.len().max(to), 0);
        self.bytes[from..to].copy_from_slice(bytes);
        self.at = to as i32;
        self.count();
        bytes.len() as i32
    }
    fn seek(&mut self, offset: i32, from: Whence) -> i32 {
        self.count();
        let to = if from == Whence::Start { Some(offset) } else { self.at.checked_add(offset) };
        match to {
            Some(to @ 0..) => {
                self.at = to;
                to
            }
            _ => -1,
        }
    }
    fn length(&mut self) -> Option<u32> {
        self.measured.then_some(self.bytes.len() as u32)
    }
}

/// xorshift64.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }
}

fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = id.to_vec();
    v.extend((body.len() as u32).to_le_bytes());
    v.extend(body);
    if body.len() % 2 != 0 {
        v.push(0);
    }
    v
}

fn wave_file(chunks: &[Vec<u8>]) -> Vec<u8> {
    chunk(b"RIFF", &[b"WAVE".to_vec(), chunks.concat()].concat())
}

fn find(id: u32) -> Chunk {
    Chunk { id, ..Chunk::default() }
}

#[test]
fn known_file() {
    let list = [b"INFO".to_vec(), chunk(b"INAM", b"odd"), chunk(b"IART", b"even")].concat();
    let file = wave_file(&[chunk(b"fmt ", &[7; 16]), chunk(b"LIST", &list), chunk(b"odd ", b"x"), chunk(b"data", b"samples")]);
    let mut f = Memory::new(&file);
    let mut riff = Chunk::default();
    assert_eq!(descend(&mut f, &mut riff, None, 0), 0);
    assert_eq!(riff, Chunk { id: RIFF, size: file.len() as u32 - 8, kind: WAVE, data: 8, flags: 0 });
    assert_eq!(f.at, 12);

    let mut c = find(DATA);
    assert_eq!(descend(&mut f, &mut c, Some(&riff), MMIO_FINDCHUNK), 0);
    assert_eq!((c.size, c.kind, f.at), (7, 0, c.data as i32));
    assert_eq!(&f.bytes[f.at as usize..][..7], b"samples");
    assert_eq!(ascend(&mut f, &mut c, 0), 0);
    assert_eq!(f.at as usize, file.len());

    // Into the list and to its end, which is not the file's.
    assert_eq!(f.seek(12, Whence::Start), 12);
    let mut list = Chunk { kind: fourcc(b"INFO"), ..Chunk::default() };
    assert_eq!(descend(&mut f, &mut list, Some(&riff), MMIO_FINDLIST), 0);
    let mut inside = Vec::new();
    loop {
        let mut c = Chunk::default();
        if descend(&mut f, &mut c, Some(&list), 0) != 0 {
            break;
        }
        inside.push((c.id, c.size));
        assert_eq!(ascend(&mut f, &mut c, 0), 0);
    }
    assert_eq!(inside, [(fourcc(b"INAM"), 3), (fourcc(b"IART"), 4)]);
    assert_eq!(ascend(&mut f, &mut list, 0), 0);
    let mut c = Chunk::default();
    assert_eq!(descend(&mut f, &mut c, Some(&riff), 0), 0);
    assert_eq!(c.id, fourcc(b"odd "));

    // Not there, of another type, flags that do not exist.
    f.at = 0;
    assert_eq!(descend(&mut f, &mut find(1), None, MMIO_FINDCHUNK), MMIOERR_CHUNKNOTFOUND);
    f.at = 0;
    let mut avi = Chunk { kind: fourcc(b"AVI "), ..Chunk::default() };
    assert_eq!(descend(&mut f, &mut avi, None, MMIO_FINDRIFF), MMIOERR_CHUNKNOTFOUND);
    let mut c = find(DATA);
    assert_eq!(descend(&mut f, &mut c, None, 1), INVALID_FLAG);
    assert_eq!(c, find(DATA));
    assert_eq!(ascend(&mut f, &mut c, 1), INVALID_FLAG);
    assert_eq!(create(&mut f, &mut c, MMIO_FINDCHUNK), INVALID_FLAG);
}

#[test]
fn sizes_out_of_range() {
    // (size of a chunk whose data starts at 20, the answer)
    let cases = [
        (0xFFFF_FFFF, MMIOERR_CHUNKNOTFOUND),
        (0xFFFF_FFF8, MMIOERR_CHUNKNOTFOUND),
        (0xFFFF_FFEC, MMIOERR_CHUNKNOTFOUND),
        (0xFFFF_FFE0, MMIOERR_INVALIDFILE),
        (0x8000_0000, MMIOERR_INVALIDFILE),
        (0x7FFF_FFFF, MMIOERR_INVALIDFILE),
        (0x7FFF_FFEB, MMIOERR_INVALIDFILE),
        (0x7FFF_FFEA, MMIOERR_CHUNKNOTFOUND),
    ];
    for (size, answer) in cases {
        let mut file = [chunk(b"abcd", b"1234"), chunk(b"bbbb", b"5678"), chunk(b"cccc", b"")].concat();
        file[16..20].copy_from_slice(&u32::to_le_bytes(size));
        assert_eq!(descend(&mut Memory::new(&file), &mut find(1), None, MMIO_FINDCHUNK), answer, "{size:#x}");
    }
    // A chunk left at a position before the file, or past 2 GB.
    let mut f = Memory::new(&[]);
    assert_eq!(ascend(&mut f, &mut Chunk { size: 0xFFFF_FFF0, data: 3, ..Chunk::default() }, 0), MMIOERR_INVALIDFILE);
    assert_eq!(ascend(&mut f, &mut Chunk { size: 0x7FFF_FFFF, data: 3, ..Chunk::default() }, 0), MMIOERR_INVALIDFILE);
    assert_eq!(ascend(&mut f, &mut Chunk { size: 0xFFFF_FFFF, data: 3, ..Chunk::default() }, 0), 0);
    assert_eq!(f.at, 3);
    // One that was created, left before its own start.
    f.at = 4;
    assert_eq!(ascend(&mut f, &mut Chunk { data: 8, flags: MMIO_DIRTY, ..Chunk::default() }, 0), MMIOERR_CANNOTWRITE);
}

#[test]
fn chunks_outside() {
    let file = [vec![0; 18], chunk(b"abcd", b"0123456789")].concat();
    let first = |f: &mut Memory, parent: Option<&Chunk>| {
        f.at = 18;
        let mut c = Chunk::default();
        (descend(f, &mut c, parent, 0), c.size)
    };
    // (where a parent's bytes start, how many, the answer)
    let cases = [
        (17, 100, 0),
        (18, 100, 0),
        (19, 100, MMIOERR_CHUNKNOTFOUND),
        (500, 100, MMIOERR_CHUNKNOTFOUND),
        (0, 18, MMIOERR_CHUNKNOTFOUND),
        (0, 19, 0),
        (10, u32::MAX, MMIOERR_CHUNKNOTFOUND),
        (0, u32::MAX, 0),
    ];
    for (data, size, answer) in cases {
        let parent = Chunk { data, size, ..Chunk::default() };
        assert_eq!(first(&mut Memory::new(&file), Some(&parent)), (answer, 10), "{size} at {data}");
    }
    // Cut off inside the chunk: the rest of the file, if that is known.
    for n in 26..=file.len() {
        let mut f = Memory::new(&file[..n]);
        assert_eq!(first(&mut f, None), (0, 10));
        f.measured = true;
        assert_eq!(first(&mut f, None), (0, n as u32 - 26));
    }
    for (size, answer) in [(0xFFFF_FFE5, (0, 10)), (0xFFFF_FFE6, (MMIOERR_CHUNKNOTFOUND, 0xFFFF_FFE6))] {
        let mut f = Memory::new(&file);
        f.bytes[22..26].copy_from_slice(&u32::to_le_bytes(size));
        f.measured = true;
        assert_eq!(first(&mut f, None), answer);
    }
}

/// A tree of chunks: an id and bytes, or a type and chunks.
#[derive(PartialEq, Debug)]
enum Tree {
    Leaf(u32, Vec<u8>),
    Form(u32, u32, Vec<Tree>),
}

fn grow(r: &mut Random, depth: usize) -> Tree {
    let mut letter = || (b'a' + r.below(26) as u8) as u32;
    let id = letter() | letter() << 8 | letter() << 16 | letter() << 24;
    if depth == 0 || r.below(3) == 0 {
        return Tree::Leaf(id, (0..r.below(40)).map(|_| r.below(256) as u8).collect());
    }
    Tree::Form(if r.below(2) == 0 { LIST } else { RIFF }, id, (0..r.below(6)).map(|_| grow(r, depth - 1)).collect())
}

fn write_tree(f: &mut Memory, tree: &Tree, r: &mut Random) {
    // The size is a guess, right or wrong, that `ascend` corrects.
    let mut c = Chunk { size: r.below(20) as u32, ..Chunk::default() };
    match tree {
        Tree::Leaf(id, bytes) => {
            c.id = *id;
            assert_eq!(create(f, &mut c, 0), 0);
            assert_eq!(f.write(bytes), bytes.len() as i32);
        }
        Tree::Form(id, kind, inside) => {
            c.kind = *kind;
            assert_eq!(create(f, &mut c, if *id == RIFF { MMIO_CREATERIFF } else { MMIO_CREATELIST }), 0);
            inside.iter().for_each(|t| write_tree(f, t, r));
        }
    }
    assert_eq!(ascend(f, &mut c, 0), 0);
    assert_eq!(f.at as usize, f.bytes.len());
}

fn read_trees(f: &mut Memory, parent: Option<&Chunk>) -> Vec<Tree> {
    let mut trees = Vec::new();
    loop {
        let mut c = Chunk::default();
        if descend(f, &mut c, parent, 0) != 0 {
            return trees;
        }
        trees.push(if c.id == RIFF || c.id == LIST {
            Tree::Form(c.id, c.kind, read_trees(f, Some(&c)))
        } else {
            let mut bytes = vec![0; c.size as usize];
            assert_eq!(f.read(&mut bytes), c.size as i32);
            Tree::Leaf(c.id, bytes)
        });
        assert_eq!(ascend(f, &mut c, 0), 0);
    }
}

#[test]
fn random_trees_come_back() {
    let mut r = Random(0x9E37_79B9_7F4A_7C15);
    for _ in 0..2000 {
        let trees: Vec<Tree> = (0..1 + r.below(3)).map(|_| grow(&mut r, 4)).collect();
        let mut f = Memory::new(&[]);
        trees.iter().for_each(|t| write_tree(&mut f, t, &mut r));
        assert_eq!(f.bytes.len() % 2, 0);
        (f.at, f.calls) = (0, 0);
        assert_eq!(read_trees(&mut f, None), trees);
    }
}

#[test]
fn damaged_files() {
    let mut r = Random(0xD1B5_4A32_D192_ED03);
    for _ in 0..20_000 {
        let mut f = Memory::new(&[]);
        write_tree(&mut f, &grow(&mut r, 3), &mut r);
        let mut bytes = f.bytes;
        for _ in 0..1 + r.below(6) {
            let at = r.below(bytes.len());
            match r.below(4) {
                0 => bytes[at] = r.below(256) as u8,
                1 => bytes[at] = [0, 0x7F, 0x80, 0xFF][r.below(4)],
                2 => bytes[at..].iter_mut().take(4).for_each(|b| *b = 0xFF),
                _ => bytes.truncate(at.max(1)),
            }
        }
        for flags in [0, MMIO_FINDCHUNK, MMIO_FINDRIFF, MMIO_FINDLIST] {
            let mut f = Memory::new(&bytes);
            f.measured = r.below(2) == 0;
            let (mut parent, mut c) = (None, Chunk { id: 1, kind: 1, ..Chunk::default() });
            // Down as far as it goes, leaving some chunks on the way.
            while f.calls < 200 && descend(&mut f, &mut c, parent.as_ref(), flags) == 0 {
                if r.below(2) == 0 {
                    ascend(&mut f, &mut c, 0);
                } else {
                    parent = Some(c);
                }
            }
        }
    }
}

#[test]
fn fourccs() {
    assert_eq!(code(b""), fourcc(b"    "));
    assert_eq!(code(b"ab"), fourcc(b"ab  "));
    assert_eq!(code(b"a b\0cd"), fourcc(b"a b "));
    assert_eq!(code(b"abcdef"), fourcc(b"abcd"));
    assert_eq!(fourcc(b"RIFF"), 0x4646_4952);
}

#[test]
fn extensions() {
    let cases = [
        ("file.xyz", None),
        ("file.xyz+element", Some("xyz")),
        ("folder.xyz\\file+element", None),
        ("folder.xyz/file+element", None),
        ("c.xyz:file+element", None),
        ("a.xyz+b\\c", Some("xyz")),
        ("a.xyz+b/c+d", Some("xyz")),
        ("a.abc+b.xyz+c", Some("xyz")),
        ("a.abc.xyz+c", Some("xyz")),
        ("a.xyz+b.abc", Some("xyz")),
        ("a.xyz++c", Some("xyz")),
        ("a.+c", Some("")),
        ("a+c", None),
        ("+", None),
        ("", None),
    ];
    for (name, found) in cases {
        let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(extension(&wide(name)).map(<[u16]>::to_vec), found.map(wide), "{name}");
    }
}
