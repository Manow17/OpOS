//! RIFF files, without the system: a tree of chunks, each an id (a
//! FOURCC: four characters), a 32-bit size and that many bytes, padded to
//! an even length. RIFF and LIST chunks start with a second FOURCC, their
//! type, and hold chunks.
//!
//! The walking is what mmioDescend, mmioAscend and mmioCreateChunk do, on
//! any [`Io`]. Positions are LONGs, as in Windows: a chunk that would end
//! past 2 GB, or before it begins, is an error.

/// "RIFF" and the like as a number: the first character is the low byte.
pub const fn fourcc(text: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*text)
}

pub const RIFF: u32 = fourcc(b"RIFF");
pub const LIST: u32 = fourcc(b"LIST");

pub const MMIOERR_CANNOTWRITE: u32 = 262;
pub const MMIOERR_CANNOTSEEK: u32 = 263;
pub const MMIOERR_CHUNKNOTFOUND: u32 = 265;
pub const MMIOERR_INVALIDFILE: u32 = 272;
pub const INVALID_FLAG: u32 = 10; // MMSYSERR_INVALFLAG

pub const MMIO_FINDCHUNK: u32 = 0x10;
pub const MMIO_FINDRIFF: u32 = 0x20;
pub const MMIO_FINDLIST: u32 = 0x40;
pub const MMIO_CREATERIFF: u32 = 0x20;
pub const MMIO_CREATELIST: u32 = 0x40;
/// In MMIOINFO: the buffer has bytes to write. In MMCKINFO: the chunk's
/// size may have to be written when it is left.
pub const MMIO_DIRTY: u32 = 0x1000_0000;

/// Where a seek counts from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Whence {
    Start,
    Here,
}

/// An open file. Each function returns -1 when it fails.
pub trait Io {
    /// Reads up to `to.len()` bytes; how many there were.
    fn read(&mut self, to: &mut [u8]) -> i32;
    /// Writes; how many bytes it took.
    fn write(&mut self, bytes: &[u8]) -> i32;
    /// Moves; the new position.
    fn seek(&mut self, offset: i32, from: Whence) -> i32;
    /// How long the file is, if chunks have to end inside it.
    fn length(&mut self) -> Option<u32>;
}

/// MMCKINFO.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Chunk {
    pub id: u32,
    pub size: u32,
    /// The type of a RIFF or LIST chunk.
    pub kind: u32,
    /// Where the chunk's bytes start: after its size.
    pub data: u32,
    pub flags: u32,
}

const _: () = assert!(size_of::<Chunk>() == 20);

impl Chunk {
    /// The position after the chunk and its pad byte; negative when the
    /// sum leaves the range of a LONG.
    fn end(&self) -> i32 {
        (self.data as i32).wrapping_add(self.size as i32).wrapping_add((self.size & 1) as i32)
    }
}

/// mmioDescend: reads chunk headers from the current position on until
/// one is wanted. `chunk` says what to look for and gets the last header
/// read, found or not (a part of it where the file ends inside).
pub fn descend(file: &mut impl Io, chunk: &mut Chunk, parent: Option<&Chunk>, flags: u32) -> u32 {
    if flags & !(MMIO_FINDCHUNK | MMIO_FINDRIFF | MMIO_FINDLIST) != 0 {
        return INVALID_FLAG;
    }
    // 0 stands for any id or type; only the last two look at the type.
    let (id, kind) = if flags & MMIO_FINDCHUNK != 0 {
        (chunk.id, 0)
    } else if flags & MMIO_FINDRIFF != 0 {
        (RIFF, chunk.kind)
    } else if flags & MMIO_FINDLIST != 0 {
        (LIST, chunk.kind)
    } else {
        (0, 0)
    };
    chunk.flags = 0;
    loop {
        let mut head = (chunk.id as u64 | (chunk.size as u64) << 32).to_le_bytes();
        let read = file.read(&mut head);
        let head = u64::from_le_bytes(head);
        (chunk.id, chunk.size) = (head as u32, (head >> 32) as u32);
        if read != 8 {
            return MMIOERR_CHUNKNOTFOUND;
        }
        chunk.data = file.seek(0, Whence::Here) as u32;
        let start = chunk.data.wrapping_sub(8);
        if parent.is_some_and(|p| start < p.data || start >= p.data.wrapping_add(p.size)) {
            return MMIOERR_CHUNKNOTFOUND;
        }
        // The last chunk of a file that was cut off is as long as what is
        // left of it.
        if let Some(length) = file.length() {
            let Some(end) = chunk.data.checked_add(chunk.size) else { return MMIOERR_CHUNKNOTFOUND };
            let Some(rest) = length.checked_sub(chunk.data) else { return MMIOERR_CHUNKNOTFOUND };
            if end > length {
                chunk.size = rest;
            }
        }
        if chunk.id == RIFF || chunk.id == LIST {
            let mut bytes = chunk.kind.to_le_bytes();
            let read = file.read(&mut bytes);
            chunk.kind = u32::from_le_bytes(bytes);
            if read != 4 {
                return MMIOERR_CHUNKNOTFOUND;
            }
        } else {
            chunk.kind = 0;
        }
        if (id == 0 || id == chunk.id) && (kind == 0 || kind == chunk.kind) {
            return 0;
        }
        // Only ever forwards, so that a hostile size cannot make it turn
        // in circles.
        let bare = (chunk.data as i32).wrapping_add(chunk.size as i32);
        if bare < 0 || chunk.end() < 0 {
            return MMIOERR_INVALIDFILE;
        }
        if bare < chunk.data as i32 {
            return MMIOERR_CHUNKNOTFOUND;
        }
        if file.seek(chunk.end(), Whence::Start) == -1 {
            return MMIOERR_CANNOTSEEK;
        }
    }
}

/// mmioAscend: moves behind a chunk. One that was created
/// ([`MMIO_DIRTY`]) ends at the current position: it gets its pad byte,
/// and its size is written again when it was another.
pub fn ascend(file: &mut impl Io, chunk: &mut Chunk, flags: u32) -> u32 {
    if flags != 0 {
        return INVALID_FLAG;
    }
    if chunk.flags & MMIO_DIRTY != 0 {
        let here = file.seek(0, Whence::Here);
        if here == -1 {
            return MMIOERR_CANNOTSEEK;
        }
        let size = here.wrapping_sub(chunk.data as i32);
        if size < 0 || (size & 1 != 0 && file.write(&[0]) != 1) {
            return MMIOERR_CANNOTWRITE;
        }
        if size as u32 == chunk.size {
            return 0;
        }
        chunk.size = size as u32;
        if file.seek((chunk.data as i32).wrapping_sub(4), Whence::Start) == -1 {
            return MMIOERR_CANNOTSEEK;
        }
        if file.write(&chunk.size.to_le_bytes()) != 4 {
            return MMIOERR_CANNOTWRITE;
        }
    }
    if chunk.end() < 0 || (chunk.end() as u32) < chunk.data {
        return MMIOERR_INVALIDFILE;
    }
    if file.seek(chunk.end(), Whence::Start) == -1 {
        return MMIOERR_CANNOTSEEK;
    }
    0
}

/// mmioCreateChunk: writes a chunk's header at the current position, with
/// the size `chunk` has now ([`ascend`] corrects it).
pub fn create(file: &mut impl Io, chunk: &mut Chunk, flags: u32) -> u32 {
    if flags & !(MMIO_CREATERIFF | MMIO_CREATELIST) != 0 {
        return INVALID_FLAG;
    }
    let here = file.seek(0, Whence::Here);
    if here == -1 {
        return MMIOERR_CANNOTSEEK;
    }
    chunk.data = here.wrapping_add(8) as u32;
    if flags & MMIO_CREATERIFF != 0 {
        chunk.id = RIFF;
    } else if flags & MMIO_CREATELIST != 0 {
        chunk.id = LIST;
    }
    let mut head = [0; 12];
    head[..4].copy_from_slice(&chunk.id.to_le_bytes());
    head[4..8].copy_from_slice(&chunk.size.to_le_bytes());
    head[8..].copy_from_slice(&chunk.kind.to_le_bytes());
    let head = &head[..if flags == 0 { 8 } else { 12 }];
    if file.write(head) != head.len() as i32 {
        return MMIOERR_CANNOTWRITE;
    }
    chunk.flags = MMIO_DIRTY;
    0
}

/// mmioStringToFOURCC: the first four characters, spaces where there are
/// fewer.
pub fn code(text: &[u8]) -> u32 {
    let mut four = *b"    ";
    for (to, &c) in four.iter_mut().zip(text.iter().take_while(|&&c| c != 0)) {
        *to = c;
    }
    fourcc(&four)
}

/// The extension that names a file's I/O procedure: the one before the
/// last '+' that has one, as "xyz" in "folder\file.xyz+element".
pub fn extension(name: &[u16]) -> Option<&[u16]> {
    let mut plus = None;
    for (i, &c) in name.iter().enumerate().rev() {
        match (u8::try_from(c), plus) {
            (Ok(b'+'), _) => plus = Some(i),
            (Ok(b'\\' | b'/' | b':'), _) => plus = None,
            (Ok(b'.'), Some(end)) => return name.get(i + 1..end),
            _ => {}
        }
    }
    None
}
