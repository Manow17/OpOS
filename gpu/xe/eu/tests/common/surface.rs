//! RENDER_SURFACE_STATE by hand.
#![allow(dead_code)]

use opos_xe_eu::state::surface::Tile;

/// Red, green, blue and alpha as they are.
pub const SELECT: u32 = 4 << 25 | 5 << 22 | 6 << 19 | 7 << 16;

pub struct Image {
    pub format: u32,
    pub tile: u32,
    pub size: [u32; 2],
    pub pitch: u32,
    pub slice: u32,
    pub layers: u32,
    pub mips: u32,
}

pub fn image(i: &Image, base: u64) -> [u32; 16] {
    let array = u32::from(i.layers > 1);
    let mut w = [0; 16];
    w[0] = 1 << 29 | array << 28 | i.format << 18 | 1 << 16 | 1 << 14 | i.tile << 12;
    w[1] = 1 << 31 | i.slice / 4;
    w[2] = (i.size[1] - 1) << 16 | (i.size[0] - 1);
    w[3] = (i.layers - 1) << 21 | (i.pitch - 1);
    w[4] = (i.layers - 1) << 7;
    w[5] = i.mips - 1;
    w[7] = SELECT;
    w[8] = base as u32;
    w
}

/// Where the stencil of a place in the buffer lies: the manual's own formulas
/// for tiles by W and by Y (volume 5, page 113), `pitch` in bytes.
pub fn stencil(tile: Tile, pitch: u32, x: u32, y: u32) -> u64 {
    let at = match tile {
        Tile::W => {
            let (across, down) = (x % 64, y % 64);
            let block = 64 * 8 * (across / 8) + 64 * (down / 8);
            let inside = 32 * (down / 4 % 2) + 16 * (across / 4 % 2) + 8 * (down / 2 % 2) + 4 * (across / 2 % 2) + 2 * (down % 2) + across % 2;
            pitch / 64 * 4096 * (y / 64) + 4096 * (x / 64) + block + inside
        }
        Tile::Y => pitch / 128 * 4096 * (y / 32) + 4096 * (x / 128) + 32 * 16 * (x % 128 / 16) + y % 32 * 16 + x % 16,
        _ => panic!("a stencil that is not in tiles by W or Y"),
    };
    at.into()
}
