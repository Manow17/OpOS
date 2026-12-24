//! The copy engine's commands: rectangles from one surface to another, and of
//! one colour.

use super::state::address;
use crate::memory::Memory;
use crate::state::surface::{Surface, Tile, bits};
use opos_gputypes::{Error, Format};

const BLOCK_COPY: u32 = 0x41;
const FAST_COPY: u32 = 0x42;
const FAST_COLOR: u32 = 0x44;

/// The pixel at a surface's corner and the ones it reaches.
struct Side {
    surface: Surface,
    corner: [u32; 2],
}

/// Two signed halves, x below y. Before the surface's start is an error.
fn pair(word: u32) -> Result<[u32; 2], Error> {
    let [x, y] = [word as i16, (word >> 16) as i16];
    match (x.try_into(), y.try_into()) {
        (Ok(x), Ok(y)) => Ok([x, y]),
        _ => Err(Error::Invalid("a copy that begins outside its surface")),
    }
}

/// A format of so many bytes; its numbers are of no matter here.
fn plain(depth: u32) -> Result<Format, Error> {
    use Format::*;
    [R8Uint, R16Uint, R32Uint, Rg32Uint, Rgb32Uint, Rgba32Uint].get(depth as usize).copied().ok_or(Error::Invalid("a copy of a reserved depth"))
}

/// Bytes from row to row: a tiled surface gives a quarter of them.
fn surface(base: u64, pitch: u32, tile: Tile, format: Format) -> Result<Surface, Error> {
    let pitch = if tile == Tile::Linear { pitch } else { pitch * 4 };
    let whole = if tile == Tile::Linear { opos_texture::bytes(format) } else { 128 };
    if pitch == 0 || pitch % whole != 0 || tile != Tile::Linear && base % 64 != 0 {
        return Err(Error::Invalid("a copy from or to a surface of a wrong pitch or place"));
    }
    Ok(Surface::plain(base, pitch, tile, format))
}

/// A side of a block copy: its tiling and pitch, its place, and an offset
/// that all of its pixels have.
fn side(first: u32, format: Format, place: [u32; 2], offset: u32, corner: u32) -> Result<Side, Error> {
    let tile = match bits(first, 31, 30) {
        0 => Tile::Linear,
        1 if format != Format::Rgb32Uint => Tile::Y,
        _ => return Err(Error::Unsupported),
    };
    let surface = surface(address(place[0], place[1]), bits(first, 17, 0) + 1, tile, format)?;
    let [x, y] = pair(corner)?;
    let by = [bits(offset, 13, 0), bits(offset, 29, 16)];
    if tile == Tile::Linear && by != [0; 2] {
        return Err(Error::Invalid("an offset in a copy's linear surface"));
    }
    Ok(Side { surface, corner: [x + by[0], y + by[1]] })
}

/// Does a command of the 2D kind.
pub fn run(w: &[u32], memory: &Memory) -> Result<(), Error> {
    let short = Error::Invalid("a copy of a wrong length");
    match bits(w[0], 28, 22) {
        BLOCK_COPY => {
            let &[head, to, from_xy, to_xy, low, high, offset, source_xy, from, source_low, source_high, source_offset] = w else { return Err(short) };
            let format = plain(bits(head, 21, 19))?;
            let to = side(to, format, [low, high], offset, from_xy)?;
            let from = side(from, format, [source_low, source_high], source_offset, source_xy)?;
            copy(&from, &to, size(from_xy, to_xy)?, memory)
        }
        FAST_COPY => {
            let &[head, how, from_xy, to_xy, low, high, source_xy, pitch, source_low, source_high] = w else { return Err(short) };
            let format = plain([0, 1, 9, 2, 3, 5, 9, 9][bits(how, 26, 24) as usize])?;
            let tile = |code, newer| match (code, newer) {
                (0, _) => Ok(Tile::Linear),
                (2, 0) => Ok(Tile::Y),
                _ => Err(Error::Unsupported),
            };
            let to = surface(address(low, high), bits(how, 15, 0), tile(bits(head, 14, 13), bits(how, 30, 30))?, format)?;
            let from = surface(address(source_low, source_high), bits(pitch, 15, 0), tile(bits(head, 21, 20), bits(how, 31, 31))?, format)?;
            let (to, from) = (Side { surface: to, corner: pair(from_xy)? }, Side { surface: from, corner: pair(source_xy)? });
            if [&to, &from].iter().any(|s| s.corner[0] * opos_texture::bytes(format) % 16 != 0) {
                return Err(Error::Invalid("a fast copy that does not begin at sixteen bytes"));
            }
            copy(&from, &to, size(from_xy, to_xy)?, memory)
        }
        FAST_COLOR => {
            let &[head, to, from_xy, to_xy, low, high, offset, ref color @ ..] = w else { return Err(short) };
            let color: [u32; 4] = color.try_into().map_err(|_| short)?;
            let format = plain(bits(head, 21, 19))?;
            let to = side(to, format, [low, high], offset, from_xy)?;
            let mut bytes = [0; 16];
            bytes.as_chunks_mut::<4>().0.iter_mut().zip(color).for_each(|(to, word)| *to = word.to_le_bytes());
            each(size(from_xy, to_xy)?, |x, y| memory.write(to.address(x, y), &bytes[..to.bytes()]));
            Ok(())
        }
        _ => Err(Error::Unsupported),
    }
}

impl Side {
    fn address(&self, x: u32, y: u32) -> u64 {
        self.surface.address([self.corner[0] + x, self.corner[1] + y], 0, 0, 0)
    }

    fn bytes(&self) -> usize {
        self.surface.bytes() as usize
    }
}

/// From the first pixel to the one behind the last.
fn size(from: u32, to: u32) -> Result<[u32; 2], Error> {
    let ([x0, y0], [x1, y1]) = (pair(from)?, pair(to)?);
    if x1 <= x0 || y1 <= y0 {
        return Err(Error::Invalid("a copy of nothing"));
    }
    Ok([x1 - x0, y1 - y0])
}

fn each([width, height]: [u32; 2], mut work: impl FnMut(u32, u32)) {
    (0..height).for_each(|y| (0..width).for_each(|x| work(x, y)));
}

fn copy(from: &Side, to: &Side, size: [u32; 2], memory: &Memory) -> Result<(), Error> {
    let mut pixel = [0; 16];
    let pixel = &mut pixel[..to.bytes()];
    each(size, |x, y| {
        memory.read(from.address(x, y), pixel);
        memory.write(to.address(x, y), pixel);
    });
    Ok(())
}
