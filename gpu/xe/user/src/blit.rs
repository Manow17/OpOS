//! A list on the copy engine: rectangles of plain elements (volume 10, 2a:1360
//! on).
//!
//! The highest byte of depth with 24 bits goes along as it is, and stencil
//! does not go at all: the engine knows no tiles like its (2a:1361).

use crate::batch::{Batch, Block};
use crate::device::Shared;
use crate::forms::*;
use crate::layout::{TILE, Tile};
use crate::list::at;
use crate::moves::{self, Piece, Side, Written};
use crate::numbers::{COPY, Do, Keep, Numbers, copy, copy_word, reg};
use crate::surface::kind;
use alloc::vec::Vec;
use opos_gputypes::*;

/// Elements and rows of a rectangle at most: with what lies before it, less
/// than the 16,384 the engine counts to (10:39).
const SIDE: u64 = 8192;
/// Bytes from row to row at most.
const PITCH: u64 = 1 << 18;

/// What MI_FLUSH_DW writes when all before it is in memory.
#[derive(Clone, Copy)]
enum Write {
    Zero = 1,
    Time = 3,
}

struct Blits {
    batch: Batch,
    scrap: u64,
    /// The size of the last rectangle's elements; None: not known.
    depth: Option<u32>,
    written: Written,
    asked: bool,
}

/// One side of a rectangle.
struct Corner {
    base: u64,
    pitch: u32,
    tiled: bool,
    x: u32,
    y: u32,
}

/// Puts a list for the copy engine into memory.
pub fn translate(shared: &Shared, commands: &[Command]) -> Result<Block, Error> {
    let mut batch = Batch::new(shared);
    let scrap = batch.states.write(&[0; 16], 64)?;
    let mut b = Blits { batch, scrap, depth: None, written: Written::default(), asked: false };
    b.flush();
    for command in commands {
        b.run(command)?;
    }
    b.flush();
    b.batch.finish()
}

/// Waits until all before is in memory, and says so at `to`.
fn flush(batch: &mut Batch, what: Write, to: u64) {
    batch.put(&mi_flush_dw::FORM, |f| {
        f.set(mi_flush_dw::POST_SYNC_OPERATION, what as u32).set(mi_flush_dw::DESTINATION_ADDRESS, to);
    });
}

impl Blits {
    fn flush(&mut self) {
        flush(&mut self.batch, Write::Zero, self.scrap);
        self.written.clear();
        self.depth = None;
    }

    fn run(&mut self, command: &Command) -> Result<(), Error> {
        let mut pieces = Vec::new();
        let mut color = 0;
        match command {
            Command::FillBuffer { to, value } => {
                color = *value;
                moves::bytes(None, at(to), to.size, &mut pieces);
            }
            Command::CopyBuffer { from, to } => moves::bytes(Some(at(from)), at(to), to.size, &mut pieces),
            Command::CopyTexture { from, area, to, at } => moves::texture(from, area, to, *at, &mut pieces),
            Command::Upload { from, row, slice, to, area } => moves::upload(from, *row, *slice, to, area, &mut pieces),
            Command::Download { from, area, to, row, slice } => moves::download(from, area, to, *row, *slice, &mut pieces),
            Command::Barrier { .. } => self.flush(),
            Command::Predicate { from, equal_zero } => self.predicate(from.as_ref().map(at), *equal_zero),
            Command::QueryEnd { kind: QueryKind::Time, to } => {
                // Not to an address with bit 5 (2a:991), so not at once.
                let kept = self.batch.states.write(&[0; 16], 64)?;
                flush(&mut self.batch, Write::Time, kept);
                for half in [0, 4] {
                    copy_word(&mut self.batch, kept + half, at(to) + half);
                }
            }
            Command::Marker(_) => {}
            _ => return Err(Error::Invalid("a copy queue only copies")),
        }
        if pieces.is_empty() {
            return Ok(());
        }
        if pieces.iter().any(|p| self.written.meets(&p.to.seen(p.bytes, p.size))) {
            self.flush();
        }
        let over = self.asked.then(|| {
            self.flush();
            self.batch.jump(true)
        });
        for piece in &pieces {
            self.piece(piece, color)?;
        }
        if let Some(over) = over {
            // Whether it ran is not known.
            self.depth = None;
            let here = self.batch.here();
            self.batch.link(over, here);
        }
        Ok(())
    }

    /// Lets jumps over what follows ask whether it is to run.
    fn predicate(&mut self, from: Option<u64>, equal_zero: bool) {
        self.asked = from.is_some();
        let Some(from) = from else { return };
        self.flush();
        let mut n = Numbers { batch: &mut self.batch, base: COPY };
        n.load(0, from);
        n.is(1, 0);
        n.work(0, 0, Do::Or, 1, if equal_zero { Keep::Zero } else { Keep::NotZero });
        copy(n.batch, COPY, reg::COPY_RESULT);
    }

    fn piece(&mut self, p: &Piece, color: u32) -> Result<(), Error> {
        let sides = || p.from.iter().chain([&p.to]);
        // Single samples lie apart in every row.
        if sides().any(|s| s.tile == Tile::W || s.cells > 1) {
            return Err(Error::Unsupported);
        }
        let mut p = *p;
        if p.size[0] > SIDE && p.size[1] == 1 && p.size[2] == 1 && sides().all(|s| s.tile == Tile::Linear) {
            // One long row: many short ones.
            let (long, rows) = (SIDE * u64::from(p.bytes), p.size[0] / SIDE);
            let rest = Piece { size: [p.size[0] % SIDE, 1, 1], ..p.moved([rows * SIDE, 0, 0]) };
            p.size = [SIDE, rows, 1];
            p.from.iter_mut().chain([&mut p.to]).for_each(|s| s.row = long);
            if rest.size[0] != 0 {
                self.piece(&rest, color)?;
            }
        }
        let wide = |s: &Side| s.tile == Tile::Linear && (s.row > PITCH || s.row == 0);
        let rows = if p.from.iter().chain([&p.to]).any(wide) { 1 } else { SIDE };
        for z in 0..p.size[2] {
            for y in (0..p.size[1]).step_by(rows as usize) {
                for x in (0..p.size[0]).step_by(SIDE as usize) {
                    let size = [(p.size[0] - x).min(SIDE), (p.size[1] - y).min(rows)].map(|s| s as u32);
                    let from = p.from.map(|s| corner(&s, p.bytes, [x, y, z], size));
                    self.rectangle(from, &corner(&p.to, p.bytes, [x, y, z], size), p.bytes, size, color);
                }
            }
        }
        Ok(())
    }

    fn rectangle(&mut self, from: Option<Corner>, to: &Corner, bytes: u32, [w, h]: [u32; 2], color: u32) {
        if self.depth != Some(bytes) {
            // The manual wants this before the size changes (2a:1360).
            flush(&mut self.batch, Write::Zero, self.scrap);
            self.depth = Some(bytes);
        }
        let code = if bytes == 16 { 5 } else { bytes.ilog2() };
        let kind = kind(mocs::CACHED);
        let Some(from) = from else {
            use xy_fast_color_blt as b;
            let at = self.batch.put(&b::FORM, |f| {
                f.set(b::COLOR_DEPTH, code).set(b::DESTINATION_PITCH, to.pitch).set(b::DESTINATION_MOCS_VALUE, kind);
                f.set(b::DESTINATION_X1_COORDINATE, to.x).set(b::DESTINATION_Y1_COORDINATE, to.y);
                f.set(b::DESTINATION_X2_COORDINATE, to.x + w).set(b::DESTINATION_Y2_COORDINATE, to.y + h).set(b::DESTINATION_BASE_ADDRESS, to.base);
            });
            self.batch.words[at + 7] = color;
            return;
        };
        use xy_block_copy_blt as b;
        self.batch.put(&b::FORM, |f| {
            f.set(b::COLOR_DEPTH, code).set(b::DESTINATION_PITCH, to.pitch).set(b::DESTINATION_MOCS_VALUE, kind).set(b::DESTINATION_TILING, u32::from(to.tiled));
            f.set(b::DESTINATION_X1_COORDINATE, to.x).set(b::DESTINATION_Y1_COORDINATE, to.y);
            f.set(b::DESTINATION_X2_COORDINATE, to.x + w).set(b::DESTINATION_Y2_COORDINATE, to.y + h).set(b::DESTINATION_BASE_ADDRESS, to.base);
            f.set(b::SOURCE_X1_COORDINATE, from.x).set(b::SOURCE_Y1_COORDINATE, from.y).set(b::SOURCE_PITCH, from.pitch);
            f.set(b::SOURCE_MOCS, kind).set(b::SOURCE_TILING, u32::from(from.tiled)).set(b::SOURCE_BASE_ADDRESS, from.base);
        });
    }
}

/// Where a rectangle of `size` elements begins, from a near and well aligned
/// address on.
fn corner(s: &Side, bytes: u32, [x, y, z]: [u64; 3], size: [u32; 2]) -> Corner {
    let u = s.first[0] + x * u64::from(bytes);
    let v = (s.first[2] + z) * s.slice;
    if s.tile == Tile::Linear {
        let address = s.base + v + (s.first[1] + y) * s.row + u;
        // For single rows any pitch does that the row fits in.
        let row = if size[1] == 1 { (u64::from(size[0]) * u64::from(bytes) + 64).next_multiple_of(64) } else { s.row };
        return Corner { base: address & !63, pitch: row as u32 - 1, tiled: false, x: (address & 63) as u32 / bytes, y: 0 };
    }
    let [across, down] = s.tile.sides();
    let v = v + s.first[1] + y;
    let base = s.base + (v >> down) * (s.row << down) + (u >> across) * TILE;
    // Tiles' rows are told in words.
    let inside = |n: u64, bits: u32| (n & ((1 << bits) - 1)) as u32;
    Corner { base, pitch: (s.row / 4) as u32 - 1, tiled: true, x: inside(u, across) / bytes, y: inside(v, down) }
}
