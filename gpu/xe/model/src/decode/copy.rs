//! The copy engine's commands: the block copies and fills, and the two older
//! ones without a pattern (2a:1360 to 2a:1430). The rest are refused.

use super::*;

const fn blit(name: &'static str, place: &'static str, opcode: u32, words: u16) -> Command {
    Command::new(name, place, 0xFFC0_0000, 0x4000_0000 | opcode << 22, Words::Fixed { bits: 8, words }).on(COPY)
}

/// The destination of the block copy and the fast fill, words 1 to 6.
const TO: &[Field] = &[
    bits(0, 31, 30, "Destination Tiling").among(0x3), mocs(0, 27, 21, "Destination MOCS value"), bits(0, 17, 0, "Destination Pitch"),
    bits(1, 31, 16, "Destination Y1 Coordinate (Top)"), bits(1, 15, 0, "Destination X1 Coordinate (Left)"),
    bits(2, 31, 16, "Destination Y2 Coordinate (Bottom)"), bits(2, 15, 0, "Destination X2 Coordinate (Right)"),
    at(3, 63, 0, "Destination Base Address"), bits(5, 29, 16, "Destination Y offset"), bits(5, 13, 0, "Destination X offset"),
];
/// The destination of the others, from word 2.
const CORNERS: [Field; 5] = [
    bits(2, 31, 16, "Destination Y1 Coordinate (Top)"), bits(2, 15, 0, "Destination X1 Coordinate (Left)"),
    bits(3, 31, 16, "Destination Y2 Coordinate (Bottom)"), bits(3, 15, 0, "Destination X2 Coordinate (Right)"),
    at(4, 63, 0, "Destination Base Address"),
];

pub const COMMANDS: &[Command] = &[
    blit("XY_BLOCK_COPY_BLT", "2a:1360", 0x41, 12).body(TO).head(&[
        bits(0, 21, 19, "Color Depth").among(0x3F), bits(7, 31, 16, "Source Y1 Coordinate (Top)"), bits(7, 15, 0, "Source X1 Coordinate (Left)"),
        bits(8, 31, 30, "Source Tiling").among(0x3), mocs(8, 27, 21, "Source MOCS"), bits(8, 17, 0, "Source Pitch"),
        at(9, 63, 0, "Source Base Address"), bits(11, 29, 16, "Source Y offset"), bits(11, 13, 0, "Source X offset"),
    ]).check(rules::block_copy),
    blit("XY_FAST_COLOR_BLT", "2a:1367", 0x44, 11).body(TO).head(&[bits(0, 21, 19, "Color Depth").among(0x3F)])
        .group(224, 32, 0, &[bits(0, 31, 0, "Fill Color")]).check(rules::fast_color),
    blit("XY_FAST_COPY_BLT", "2a:1371", 0x42, 10).head(&[
        bits(0, 21, 20, "Source Tiling Method").among(0xD), bits(0, 14, 13, "Destination Tiling Method").among(0xD),
        flag(1, 31, "Tile Y Type for Source"), flag(1, 30, "Tile Y Type for Destination"), bits(1, 26, 24, "Color Depth").among(0x3B),
        loose(1, 23, 16), bits(1, 15, 0, "Destination Pitch"), CORNERS[0], CORNERS[1], CORNERS[2], CORNERS[3], CORNERS[4],
        bits(6, 31, 16, "Source Y1 Coordinate (Top)"), bits(6, 15, 0, "Source X1 Coordinate (Left)"), bits(7, 15, 0, "Source Pitch"),
        at(8, 63, 0, "Source Base Address"),
    ]).check(rules::fast_copy),
    blit("XY_COLOR_BLT", "2a:1365", 0x50, 7).head(&[
        bits(0, 21, 20, "32bpp Byte Mask"), flag(0, 11, "Tiling Enable"), flag(1, 30, "Clipping Enabled"), bits(1, 25, 24, "Color Depth"),
        bits(1, 23, 16, "Raster Operation"), bits(1, 15, 0, "Destination Pitch in DWords"),
        CORNERS[0], CORNERS[1], CORNERS[2], CORNERS[3], CORNERS[4], bits(6, 31, 0, "Solid Pattern Color"),
    ]).check(rules::color),
    blit("XY_SRC_COPY_BLT", "2a:1426", 0x53, 10).head(&[
        bits(0, 21, 20, "32bpp Byte Mask"), flag(0, 15, "Src Tiling Enable"), flag(0, 11, "Dest Tiling Enable"), flag(1, 30, "Clipping Enabled"),
        bits(1, 25, 24, "Color Depth"), bits(1, 23, 16, "Raster Operation"), bits(1, 15, 0, "Destination Pitch in DWords"),
        CORNERS[0], CORNERS[1], CORNERS[2], CORNERS[3], CORNERS[4], bits(6, 31, 16, "Source Y1 Coordinate (Top)"),
        bits(6, 15, 0, "Source X1 Coordinate (Left)"), bits(7, 15, 0, "Source Pitch (double word aligned) and in Dwords"), at(8, 63, 0, "Source Base Address"),
    ]).check(rules::source_copy),
];
