//! Commands and their states on the way into the GPU's memory.
//!
//! Commands grow in one row and get their place at the end; what they name is
//! written into memory at once, so that its address is known. Only commands
//! that name other commands wait for the end ([`Batch::link`]).

use crate::forms;
use crate::device::Shared;
use crate::place::{Piece, Pool};
use crate::words::{Fill, Form, put};
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::Error;

/// Bytes taken at once for small things.
const CHUNK: u64 = 0x4000;
/// Bytes behind a batch that the engine may read (2a:966).
const AHEAD: usize = 512;

/// Memory for many small things that all live as long as a batch.
pub struct Chunks {
    pool: Arc<Pool>,
    /// What the next ones come from, and how much of it is used.
    open: Option<(Piece, u64)>,
    kept: Vec<Piece>,
}

impl Chunks {
    fn new(pool: &Arc<Pool>) -> Chunks {
        Chunks { pool: pool.clone(), open: None, kept: Vec::new() }
    }

    /// The piece `size` bytes are in now, and where.
    pub fn take(&mut self, size: u64, align: u64) -> Result<(&Piece, u64), Error> {
        let align = align.max(64);
        if size >= CHUNK {
            let piece = self.pool.take(size, align)?;
            return Ok((self.kept.push_mut(piece), 0));
        }
        let place = |(piece, used): &(Piece, u64)| (piece.address() + used).next_multiple_of(align) - piece.address();
        let at = match &self.open {
            Some(open) if place(open) + size <= CHUNK => place(open),
            _ => {
                let piece = self.pool.take(CHUNK, align)?;
                self.kept.extend(self.open.replace((piece, 0)).map(|o| o.0));
                0
            }
        };
        let (piece, used) = self.open.as_mut().expect("opened above");
        *used = at + size;
        Ok((piece, at))
    }

    /// Writes words and returns their address.
    pub fn write(&mut self, words: &[u32], align: u64) -> Result<u64, Error> {
        let (piece, at) = self.take(4 * words.len() as u64, align)?;
        piece.write_words(at, words);
        Ok(piece.address() + at)
    }

    /// Memory for the caller to write, who gives it back to `keep`.
    pub fn piece(&self, size: u64, align: u64) -> Result<Piece, Error> {
        self.pool.take(size, align)
    }

    pub fn keep(&mut self, piece: Piece) {
        self.kept.push(piece);
    }

    fn all(self) -> impl Iterator<Item = Piece> {
        self.kept.into_iter().chain(self.open.map(|o| o.0))
    }
}

pub struct Batch {
    pub words: Vec<u32>,
    /// Two words that take the address of a word.
    links: Vec<(usize, usize)>,
    pub states: Chunks,
    pub views: Chunks,
}

/// A finished batch in memory.
pub struct Block {
    pub address: u64,
    pub bytes: u64,
    _pieces: Vec<Piece>,
}

impl Batch {
    pub fn new(shared: &Shared) -> Batch {
        Batch { words: Vec::new(), links: Vec::new(), states: Chunks::new(&shared.states), views: Chunks::new(&shared.views) }
    }

    /// Where the next command will be, in words.
    pub fn here(&self) -> usize {
        self.words.len()
    }

    /// Adds a command and returns where it is.
    pub fn put(&mut self, form: &Form, fill: impl FnOnce(&mut Fill)) -> usize {
        put(&mut self.words, form, fill)
    }

    /// Lets two words from `at` on hold the address of the word `to`.
    pub fn link(&mut self, at: usize, to: usize) {
        self.links.push((at, to));
    }

    /// Adds a jump, and returns which words take where to (`link`). `asked`:
    /// only if the engine's second result says so (2a:971).
    pub fn jump(&mut self, asked: bool) -> usize {
        use forms::mi_batch_buffer_start as s;
        1 + self.put(&s::FORM, |f| {
            f.on(&[s::ADDRESS_SPACE_INDICATOR]).set(s::PREDICATION_ENABLE, u32::from(asked));
        })
    }

    /// Ends the batch and puts it into memory.
    pub fn finish(mut self) -> Result<Block, Error> {
        self.put(&forms::mi_batch_buffer_end::FORM, |_| ());
        // Eight bytes at a time (8:15).
        self.words.resize(self.words.len().next_multiple_of(2), 0);
        let bytes = 4 * self.words.len();
        let piece = self.states.pool.take((bytes + AHEAD) as u64, 64)?;
        let address = piece.address();
        for &(at, to) in &self.links {
            let to = address + 4 * to as u64;
            self.words[at] = to as u32;
            self.words[at + 1] = (to >> 32) as u32;
        }
        piece.write_words(0, &self.words);
        piece.write(bytes as u64, &[0; AHEAD]);
        let pieces = self.states.all().chain(self.views.all()).chain([piece]).collect();
        Ok(Block { address, bytes: bytes as u64, _pieces: pieces })
    }
}
