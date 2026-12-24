//! What a thread's messages do, each beside plain Rust: buffers, atomics,
//! texels through tiles, samplers, the URB, colours and places in a pixel.

mod common;
#[path = "common/ram.rs"]
mod ram;
#[path = "common/surface.rs"]
mod surface;

use common::*;
use opos_gputypes::Error;
use opos_xe_eu::memory::Memory;
use opos_xe_eu::message::{Bases, Outputs, Pixels, Seat, Table, World};
use opos_xe_eu::state::surface::{STENCIL, Surface, Tile};
use opos_xe_eu::textures::Textures;
use opos_xe_isa::{Num, Operand};
use ram::Ram;
use surface::{Image, SELECT, image};

/// The binding table; each surface's state is at 0x1000 + 64 n.
const TABLE: u64 = 0x800;
const DATA: u64 = 0x10000;
const PORT: u8 = 10;
const PORT1: u8 = 12;

fn ram() -> Ram {
    let ram = Ram::new(0x100000);
    for n in 0..8 {
        ram.words(TABLE + n * 4, &[0x1000 + 64 * n as u32]);
    }
    ram
}

/// A buffer's state: `pitch` bytes an element.
fn buffer(ram: &Ram, n: u64, format: u32, base: u64, count: u32, pitch: u32) {
    let last = count - 1;
    ram.words(0x1000 + 64 * n, &[4 << 29 | format << 18, 0, last & 127 | (last >> 7 & 0x3fff) << 16, (last >> 21) << 21 | (pitch - 1), 0, 0, 0, SELECT, base as u32, 0]);
}

/// A message by itself: its registers go to r10, its answer comes to r60.
struct Ask {
    unit: u8,
    words: [u32; 2],
    lanes: u32,
    sent: Vec<[u32; 8]>,
    answers: u32,
}

fn ask(ram: &Ram, seat: &mut Seat, a: Ask) -> Result<Vec<[u32; 8]>, Error> {
    let memory = Memory::new(ram);
    let textures = Textures::new();
    let bases = Bases { general_size: 1 << 32, ..Bases::default() };
    let world = World { memory: &memory, textures: &textures, bases, table: Table::new(TABLE as u32, None, false, 0), samplers: 0x2000 };
    let mut registers = fresh();
    registers[60..90].fill([0xee; 32]);
    let words = |r: &[u32; 8]| -> [u8; 32] { r.map(u32::to_le_bytes).as_flattened().try_into().unwrap() };
    for (n, r) in a.sent.iter().enumerate() {
        registers[10 + n] = words(r);
    }
    let i = send(a.unit, 16, Operand::whole(60), 0, [(10, 1), (0, 0)]);
    let length = a.sent.len() as u32;
    world.send(seat, &i, [a.words[0] | length << 25 | a.answers << 20, a.words[1]], &mut registers, a.lanes)?;
    let out = |r: &[u8; 32]| core::array::from_fn(|n| u32::from_le_bytes(r[n * 4..][..4].try_into().unwrap()));
    Ok(registers[60..60 + a.answers as usize].iter().map(out).collect())
}

/// Data port messages without anything of the thread's.
fn port(ram: &Ram, unit: u8, descriptor: u32, lanes: u32, sent: &[[u32; 8]], answers: u32) -> Result<Vec<[u32; 8]>, Error> {
    ask(ram, &mut Seat::default(), Ask { unit, words: [descriptor, 0], lanes, sent: sent.to_vec(), answers })
}

const RAW: u32 = 0x1ff;
const NOT: u32 = 0xeeee_eeee;

#[test]
fn a_raw_buffer_by_words() {
    let ram = ram();
    buffer(&ram, 0, RAW, DATA, 64, 1);
    ram.words(DATA, &core::array::from_fn::<u32, 32, _>(|n| 100 + n as u32));
    // Untyped read, eight slots, x and z: y and w are masked out.
    let read = 1 << 14 | 2 << 12 | 0b1010 << 8;
    let at = [0, 4, 16, 48, 52, 56, 60, 64];
    let got = port(&ram, PORT1, read, 0b1111_0111, &[at], 2).unwrap();
    // The third slot does not run; what lies behind the 64 bytes reads as 0,
    // word by word.
    assert_eq!(got[0], [100, 101, 104, NOT, 113, 114, 115, 0]);
    assert_eq!(got[1], [102, 103, 106, NOT, 115, 0, 0, 0]);
    // Sixteen slots: two registers a channel.
    let got = port(&ram, PORT1, 1 << 14 | 1 << 12 | 0b1110 << 8, 0xffff, &[at, at.map(|a| a + 4)], 2).unwrap();
    assert_eq!(got[1], [101, 102, 105, 113, 114, 115, 0, 0]);
    // Written, but not behind the end.
    let write = 9 << 14 | 2 << 12 | 0b1100 << 8;
    port(&ram, PORT1, write, 0xff, &[[0, 8, 16, 24, 32, 40, 60, 64], [1; 8], [2; 8]], 0).unwrap();
    let words: Vec<u32> = (0..18).map(|n| ram.word(DATA + n * 4)).collect();
    assert_eq!(words, [1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 112, 113, 114, 1, 116, 117]);
    // An address between words, a buffer with a format, a wrong length.
    assert!(port(&ram, PORT1, read, 1, &[[2; 8]], 2).is_err());
    assert!(port(&ram, PORT1, read, 1, &[at], 3).is_err());
    buffer(&ram, 0, 0xd7, DATA, 64, 4);
    assert!(port(&ram, PORT1, read, 1, &[at], 2).is_err());
}

#[test]
fn an_answer_on_the_message_itself() {
    let ram = ram();
    buffer(&ram, 0, RAW, DATA, 256, 1);
    ram.words(DATA, &core::array::from_fn::<u32, 64, _>(|n| n as u32 * 4));
    let memory = Memory::new(&ram);
    let textures = Textures::new();
    let world = World { memory: &memory, textures: &textures, bases: Bases::default(), table: Table::new(TABLE as u32, None, false, 0), samplers: 0 };
    let mut registers = fresh();
    put(&mut registers, 60, Num::Ud, &core::array::from_fn::<u64, 16, _>(|n| 252 - 4 * n as u64));
    let i = send(PORT1, 16, Operand::whole(59), 0, [(60, 2), (0, 0)]);
    world.send(&mut Seat::default(), &i, [1 << 14 | 1 << 12 | 0b1100 << 8 | 2 << 25 | 4 << 20, 0], &mut registers, 0xffff).unwrap();
    let got = get(&registers, 59, Num::Ud, 1, 16);
    assert_eq!(got, (0..16).map(|n| 252 - 4 * n).collect::<Vec<_>>());
}

#[test]
fn bytes_and_shared_memory() {
    let ram = ram();
    let mut shared: Vec<u8> = (0..64).collect();
    let mut seat = Seat { shared: &mut shared, ..Seat::default() };
    // Byte scattered, of bytes, half words and words, in shared memory (254).
    for (code, size) in [(0u32, 1usize), (1, 2), (2, 4)] {
        let at = [0u32, 5, 9, 17, 33, 60, 63, 64];
        let a = Ask { unit: PORT, words: [4 << 14 | code << 10 | 254, 0], lanes: 0xff, sent: vec![at], answers: 1 };
        let got = ask(&ram, &mut seat, a).unwrap();
        let want = at.map(|a| if a as usize + size > 64 { 0 } else { (0..size).map(|n| (a + n as u32) << (8 * n)).sum() });
        assert_eq!(got[0], want, "{size}");
    }
    let write = Ask { unit: PORT, words: [0xc << 14 | 1 << 10 | 254, 0], lanes: 0b101, sent: vec![[1, 2, 7, 0, 0, 0, 0, 0], [0xaabbccdd; 8]], answers: 0 };
    ask(&ram, &mut seat, write).unwrap();
    assert_eq!(shared[..10], [0, 0xdd, 0xcc, 3, 4, 5, 6, 0xdd, 0xcc, 9]);
}

#[test]
fn blocks_of_constants() {
    let ram = ram();
    buffer(&ram, 1, RAW, DATA, 256, 1);
    ram.words(DATA, &core::array::from_fn::<u32, 64, _>(|n| n as u32));
    let head = |at| [0, 0, at, 0, 0, 0, 0, 0];
    // Four owords from the second on; owords count.
    let got = port(&ram, 9, 1 << 19 | 3 << 8 | 1, 0, &[head(1)], 2).unwrap();
    assert_eq!(got.as_flattened(), (4..20).collect::<Vec<u32>>());
    // The same by bytes, and one oword into a register's upper half.
    let got = port(&ram, PORT, 1 << 19 | 1 << 14 | 1 << 8 | 1, 0, &[head(12)], 1).unwrap();
    assert_eq!(got[0], [NOT, NOT, NOT, NOT, 3, 4, 5, 6]);
    assert!(port(&ram, 9, 3 << 8 | 1, 0, &[head(1)], 2).is_err(), "a block has a header");
}

#[test]
fn scratch_memory_and_whole_addresses() {
    let ram = ram();
    // Two registers written at 64 and read back; lanes that do not run stay.
    let mut head = [0; 8];
    head[3] = 0; // 1 KB
    head[5] = DATA as u32;
    let scratch = |write: u32| 1 << 19 | 1 << 18 | write << 17 | 1 << 12 | 2;
    port(&ram, PORT, scratch(1), 0xfff0, &[head, [7; 8], [8; 8]], 0).unwrap();
    assert_eq!(ram.word(DATA + 64), 0);
    let got = port(&ram, PORT, scratch(0), 0xffff, &[head], 2).unwrap();
    assert_eq!(got, [[0, 0, 0, 0, 7, 7, 7, 7], [8; 8]]);

    // Four words from whole addresses, eight slots in two registers.
    let at: Vec<[u32; 8]> = (0..2).map(|r| core::array::from_fn(|n| if n % 2 == 0 { DATA as u32 + 16 * (r * 4 + n as u32 / 2) } else { 0 })).collect();
    let data = [[1; 8], [2; 8], [3; 8], [4; 8]];
    port(&ram, PORT1, 0x19 << 14 | 2 << 12 | 255, 0xff, &[&at[..], &data[..]].concat(), 0).unwrap();
    assert_eq!(port(&ram, PORT1, 0x11 << 14 | 2 << 12 | 255, 0xff, &at, 4).unwrap(), data);
    // Not from two regions of 4 GiB, unless a slot does not run.
    let mut two = at.clone();
    two[1][7] = 1;
    assert!(port(&ram, PORT1, 0x11 << 14 | 2 << 12 | 255, 0xff, &two, 4).is_err());
    assert!(port(&ram, PORT1, 0x11 << 14 | 2 << 12 | 255, 0x7f, &two, 4).is_ok());
    assert!(port(&ram, PORT1, 0x10 << 14 | 2 << 8 | 255, 0xff, &two, 2).is_err());
    // Behind the last address, and one that is none: nothing is there (9:605).
    for high in [!0, 0x4000_0000] {
        let end: Vec<[u32; 8]> = (0..2).map(|_| core::array::from_fn(|n| if n % 2 == 0 { -8i32 as u32 } else { high })).collect();
        assert_eq!(port(&ram, PORT1, 0x11 << 14 | 2 << 12 | 255, 0xff, &end, 4).unwrap(), [[0; 8]; 4]);
    }
    let nowhere: Vec<[u32; 8]> = (0..2).map(|_| core::array::from_fn(|n| if n % 2 == 0 { DATA as u32 } else { 0x4000_0000 })).collect();
    assert_eq!(port(&ram, PORT1, 0x11 << 14 | 2 << 12 | 255, 0xff, &nowhere, 4).unwrap(), [[0; 8]; 4]);
    // Long numbers, scattered.
    let got = port(&ram, PORT1, 0x10 << 14 | 2 << 8 | 255, 0xff, &at, 2).unwrap();
    assert_eq!(got, [[1, 2, 1, 2, 1, 2, 1, 2]; 2]);
}

#[test]
fn atomics_as_plain_rust() {
    let ram = ram();
    buffer(&ram, 0, RAW, DATA, 64, 1);
    let mut dice = Dice(5);
    let plain = |op: u32, old: u32, a: u32, b: u32| match op {
        1 => old & a,
        2 => old | a,
        3 => old ^ a,
        4 => a,
        5 => old.wrapping_add(1),
        6 | 15 => old.wrapping_sub(1),
        7 => old.wrapping_add(a),
        8 => old.wrapping_sub(a),
        9 => a.wrapping_sub(old),
        10 => (old as i32).max(a as i32) as u32,
        11 => (old as i32).min(a as i32) as u32,
        12 => old.max(a),
        13 => old.min(a),
        14 => if old == a { b } else { old },
        _ => unreachable!(),
    };
    for round in 0..40 {
        for op in 1..16 {
            let mut next = || dice.next() as u32;
            let (first, a, b) = (next(), next(), next());
            let first = if round % 2 == 0 { a } else { first };
            ram.words(DATA + 8, &[first]);
            // All eight slots at one word, one after another.
            let sources = match op {
                5 | 6 | 15 => 0,
                14 => 2,
                _ => 1,
            };
            let sent: Vec<[u32; 8]> = [[8; 8], [a; 8], [b; 8]][..1 + sources].to_vec();
            // Bit 12 set says eight slots here.
            let got = port(&ram, PORT1, 2 << 14 | 1 << 13 | 1 << 12 | op << 8, 0xff, &sent, 1).unwrap();
            let mut now = first;
            for was in got[0] {
                let next = plain(op, now, a, b);
                assert_eq!(was, if op == 15 { next } else { now }, "operation {op}");
                now = next;
            }
            assert_eq!(ram.word(DATA + 8), now);
        }
    }
    // Floats: the number wins over what is none.
    let nan = f32::NAN.to_bits();
    for (op, old, a, want) in [(1, 1.0f32.to_bits(), 2.0f32.to_bits(), 2.0f32), (2, 1.0f32.to_bits(), 2.0f32.to_bits(), 1.0), (1, nan, 2.0f32.to_bits(), 2.0), (2, 3.0f32.to_bits(), nan, 3.0)] {
        ram.words(DATA, &[old]);
        port(&ram, PORT1, 0x1b << 14 | 1 << 12 | op << 8, 1, &[[0; 8], [a; 8]], 0).unwrap();
        assert_eq!(f32::from_bits(ram.word(DATA)), want);
    }
    // Behind the end nothing changes and 0 comes back.
    let got = port(&ram, PORT1, 2 << 14 | 1 << 13 | 1 << 12 | 7 << 8, 1, &[[64; 8], [1; 8]], 1).unwrap();
    assert_eq!((got[0][0], ram.word(DATA + 64)), (0, 0));
}

/// "Tiling algorithm": where the byte at (`x`, `y`) lies.
fn tiled(tile: u32, pitch: u32, x: u32, y: u32) -> u64 {
    let (x, y, pitch) = (u64::from(x), u64::from(y), u64::from(pitch));
    match tile {
        0 => y * pitch + x,
        // 512 bytes by 8 rows, row after row.
        2 => (y / 8 * (pitch / 512) + x / 512) * 4096 + y % 8 * 512 + x % 512,
        // 128 bytes by 32 rows, columns of 16 bytes.
        _ => (y / 32 * (pitch / 128) + x / 128) * 4096 + x % 128 / 16 * 512 + y % 32 * 16 + x % 16,
    }
}

#[test]
fn a_texel_s_place_in_every_tiling() {
    for tile in [0, 2, 3] {
        let i = Image { format: 0xc7, tile, size: [300, 100], pitch: 1536, slice: 160, layers: 3, mips: 3 };
        let s = Surface::parse(&image(&i, DATA)).unwrap();
        for (x, y) in [(0, 0), (1, 0), (0, 1), (4, 9), (127, 31), (128, 32), (299, 99)] {
            assert_eq!(s.address([x, y], 0, 0, 0), DATA + tiled(tile, 1536, x * 4, y), "{tile} {x} {y}");
            // Layers a slice's rows apart; the second mip below the first,
            // whose 100 rows are whole fours; the third beside it.
            assert_eq!(s.address([x, y], 2, 0, 0), DATA + tiled(tile, 1536, x * 4, y + 320));
            let (x, y) = (x / 4, y / 4);
            assert_eq!(s.address([x, y], 0, 1, 0), DATA + tiled(tile, 1536, x * 4, y + 100));
            assert_eq!(s.address([x, y], 0, 2, 0), DATA + tiled(tile, 1536, (x + 152) * 4, y + 100));
        }
    }
}

/// 3DSTATE_STENCIL_BUFFER: 200 by 150 pixels in rows of `pitch` bytes.
fn stencil_buffer(pitch: u32, samples: u32) -> Surface {
    let words = [1 << 29 | 1 << 28 | (pitch - 1), DATA as u32, 0, 149 << 17 | 199 << 1, 0, 0, 160 / 4];
    Surface::depth(&words, true, samples).unwrap().0
}

#[test]
fn a_stencil_s_place_in_both_tilings() {
    let made = stencil_buffer(256, 1);
    assert_eq!(made.tile, STENCIL);
    for tile in [Tile::W, Tile::Y] {
        let s = Surface { tile, ..made };
        for (x, y) in (0..150).flat_map(|y| (0..200).map(move |x| (x, y))) {
            assert_eq!(s.address([x, y], 0, 0, 0), DATA + surface::stencil(tile, 256, x, y), "{tile:?} {x} {y}");
        }
    }
    // Which bit of x or y each bit of the place is, from the lowest: "Tiling
    // Definition", volume 5, page 80.
    let w = ["x0", "y0", "x1", "y1", "x2", "y2", "y3", "y4", "y5", "x3", "x4", "x5"];
    let y = ["x0", "x1", "x2", "x3", "y0", "y1", "y2", "y3", "y4", "x4", "x5", "x6"];
    for (tile, bits) in [(Tile::W, w), (Tile::Y, y)] {
        let s = Surface { tile, ..made };
        for (n, bit) in bits.iter().enumerate() {
            let one = 1 << (bit.as_bytes()[1] - b'0');
            let at = if bit.starts_with('x') { [one, 0] } else { [0, one] };
            assert_eq!(s.address(at, 0, 0, 0) - DATA, 1 << n, "{tile:?} {bit}");
        }
    }
}

#[test]
fn a_stencil_s_samples_byte_by_byte() {
    // The first 64 bytes by the tables of volume 5, pages 91 to 93: what each
    // bit of a byte's place counts, "s" being the sample. They are W's.
    let tables = [
        (1, ["x0", "y0", "x1", "y1", "x2", "y2"]),
        (2, ["x0", "y0", "s0", "y1", "x1", "y2"]),
        (4, ["x0", "y0", "s0", "s1", "x1", "y1"]),
        (8, ["x0", "y0", "s0", "s1", "s2", "y1"]),
        (16, ["x0", "y0", "s0", "s1", "s2", "s3"]),
    ];
    for (samples, bits) in tables {
        let s = Surface { tile: Tile::W, ..stencil_buffer(1024, samples) };
        for byte in 0..64 {
            let count = |what: char| bits.iter().enumerate().filter(|(_, b)| b.starts_with(what)).fold(0, |sum, (n, b)| sum | (byte >> n & 1) << (b.as_bytes()[1] - b'0'));
            assert_eq!(s.address([count('x'), count('y')], 0, 0, count('s')), DATA + u64::from(byte), "{samples} samples, byte {byte}");
        }
    }
}

#[test]
fn images_by_texel() {
    let ram = ram();
    let i = Image { format: 0xc7, tile: 3, size: [40, 40], pitch: 256, slice: 40, layers: 2, mips: 1 };
    ram.words(0x1000, &image(&i, DATA));
    let (u, v, r) = ([0, 1, 33, 39, 40, 5, 5, 5], [0, 1, 34, 39, 0, 6, 40, 6], [0, 1, 1, 0, 0, 0, 0, 2]);
    let half = [0.5f32.to_bits(); 8];
    // Red to alpha: 1, 0, 0.5, 1.
    let sent = [u, v, r, [1.0f32.to_bits(); 8], [0; 8], half, [1.0f32.to_bits(); 8]];
    port(&ram, PORT1, 0xd << 14 | 1 << 12, 0xff, &sent, 0).unwrap();
    for n in 0..8 {
        let inside = n != 4 && n != 6 && n != 7;
        if inside {
            assert_eq!(ram.word(DATA + tiled(3, 256, u[n] * 4, v[n] + 40 * r[n])), 0xff80_00ff, "slot {n}");
        }
    }
    let written = ram.get(DATA, 0x8000).as_chunks::<4>().0.iter().filter(|w| **w != [0; 4]).count();
    assert_eq!(written, 5, "nothing outside is written");

    // A format read as it lies, and one as numbers with its channels chosen.
    let i = Image { format: 0xd7, tile: 2, size: [16, 16], pitch: 512, slice: 16, layers: 1, mips: 1 };
    let mut state = image(&i, DATA + 0x8000);
    state[7] = 1 << 25 | 4 << 22 | 0 << 19 | 4 << 16; // one, red, zero, red
    ram.words(0x1040, &state);
    ram.words(DATA + 0x8000 + tiled(2, 512, 12, 9), &[77]);
    let got = port(&ram, PORT1, 5 << 14 | 1 << 12 | 1, 1, &[[3; 8], [9; 8]], 4).unwrap();
    assert_eq!(got.iter().map(|r| r[0]).collect::<Vec<_>>(), [1, 77, 0, 77]);
    // Added to, atomically.
    let got = port(&ram, PORT1, 6 << 14 | 1 << 13 | 1 << 12 | 7 << 8 | 1, 0b11, &[[3; 8], [9; 8], [3; 8]], 1).unwrap();
    assert_eq!((got[0][0], got[0][1]), (77, 80));
    assert_eq!(ram.word(DATA + 0x8000 + tiled(2, 512, 12, 9)), 83);
}

/// SAMPLER_STATE: clamped, from the first mip to the last.
fn sampler(ram: &Ram, linear: bool) {
    let filter = u32::from(linear);
    ram.words(0x2000, &[filter << 17 | filter << 14, 0, 0x3000, 2 << 6 | 2 << 3 | 2]);
}

#[test]
fn a_sampler_through_tiles() {
    let ram = ram();
    let i = Image { format: 0xd8, tile: 3, size: [64, 48], pitch: 256, slice: 48, layers: 1, mips: 1 };
    ram.words(0x1000, &image(&i, DATA));
    let texel = |x: u32, y: u32| (x + 100 * y) as f32;
    for y in 0..48 {
        for x in 0..64 {
            ram.words(DATA + tiled(3, 256, x * 4, y), &[texel(x, y).to_bits()]);
        }
    }
    let bits = |v: [f32; 8]| v.map(f32::to_bits);
    let (x, y) = ([0.5f32, 1.5, 40.5, 63.5, 80.0, -3.0, 32.5, 7.5], [0.5f32, 0.5, 47.5, 20.5, 0.5, 60.0, 31.5, 32.5]);
    let at = [bits(x.map(|x| x / 64.0)), bits(y.map(|y| y / 48.0))];
    // sample_lz, eight slots, all four channels.
    let ask = |ram: &Ram| port(ram, 2, 1 << 17 | 0x18 << 12, 0xff, &at, 4).unwrap();
    sampler(&ram, false);
    let want: [f32; 8] = core::array::from_fn(|n| texel(x[n].clamp(0.0, 63.9) as u32, y[n].clamp(0.0, 47.9) as u32));
    let got = ask(&ram);
    assert_eq!(got[0].map(f32::from_bits), want);
    assert_eq!((got[1], got[3]), ([0; 8], [1.0f32.to_bits(); 8]));
    // At a texel's centre linear filtering changes nothing, between two it
    // gives their middle.
    sampler(&ram, true);
    assert_eq!(ask(&ram)[0].map(f32::from_bits), want);
    let between = [bits([3.0 / 64.0; 8]), bits([5.5 / 48.0; 8])];
    let got = port(&ram, 2, 1 << 17 | 0x18 << 12, 0xff, &between, 1).unwrap();
    assert_eq!(f32::from_bits(got[0][0]), 502.5);
    // ld by whole numbers, sixteen slots; its size.
    let whole: [u32; 8] = core::array::from_fn(|n| n as u32);
    let got = port(&ram, 2, 2 << 17 | 0x1a << 12, 0xffff, &[whole, whole.map(|n| n + 56), [2; 8], [40; 8]], 2).unwrap();
    assert_eq!(got[1].map(f32::from_bits), whole.map(|n| texel(n + 56, 40)));
    let got = port(&ram, 2, 1 << 17 | 0xa << 12, 0xff, &[[0; 8]], 4).unwrap();
    assert_eq!((got[0][0], got[1][0]), (64, 48));
    // Sizes of two mips in four slots that run; the last two do not.
    let two = [0, 0, 0, 0, 1, 1, 2, 3];
    assert!(port(&ram, 2, 1 << 17 | 0xa << 12, 0xff, &[two], 4).is_err());
    assert!(port(&ram, 2, 1 << 17 | 0xa << 12, 0x3f, &[two], 4).is_ok());
}

#[test]
fn a_sample_by_its_number() {
    let ram = ram();
    let i = Image { format: 0xd8, tile: 3, size: [32, 16], pitch: 128, slice: 16, layers: 1, mips: 1 };
    let mut state = image(&i, DATA);
    state[4] |= 2 << 3; // four samples, each a slice
    ram.words(0x1000, &state);
    let texel = |x: u32, y: u32, s: u32| (x + 100 * y + 10_000 * s) as f32;
    for (s, y, x) in (0..4).flat_map(|s| (0..16).flat_map(move |y| (0..32).map(move |x| (s, y, x)))) {
        ram.words(DATA + tiled(3, 128, x * 4, y + 16 * s), &[texel(x, y, s).to_bits()]);
    }
    let (s, x, y): ([u32; 8], [u32; 8], [u32; 8]) = (core::array::from_fn(|n| n as u32 % 4), core::array::from_fn(|n| n as u32 * 3), core::array::from_fn(|n| n as u32 + 5));
    let want: [f32; 8] = core::array::from_fn(|n| texel(x[n], y[n], s[n]));
    // ld2dms_w: the sample, the control surface's low and high half, u, v, r, lod.
    let halves = [[0x7654_3210; 8], [0; 8]];
    let eight = [s, halves[0], halves[1], x, y, [0; 8], [0; 8]];
    let got = port(&ram, 2, 1 << 17 | 0x1c << 12, 0xff, &eight, 1).unwrap();
    assert_eq!(got[0].map(f32::from_bits), want);
    let sixteen: Vec<[u32; 8]> = eight[..5].iter().flat_map(|p| [*p; 2]).collect();
    let got = port(&ram, 2, 2 << 17 | 0x1c << 12, 0xffff, &sixteen, 2).unwrap();
    assert_eq!(got[1].map(f32::from_bits), want);
}

#[test]
fn a_line_s_mips() {
    // Each starts at a multiple of 64 texels, though the state says 4.
    let ram = ram();
    let mut state = image(&Image { format: 0xd8, tile: 0, size: [16, 1], pitch: 64, slice: 192, layers: 1, mips: 3 }, DATA);
    state[0] &= !(7 << 29);
    ram.words(0x1000, &state);
    (0..192).for_each(|n| ram.words(DATA + n * 4, &[(n as f32).to_bits()]));
    // ld: u, v, lod.
    let got = port(&ram, 2, 1 << 17 | 7 << 12, 0xff, &[[1; 8], [0; 8], [0, 1, 2, 0, 1, 2, 0, 1]], 1).unwrap();
    assert_eq!(got[0].map(f32::from_bits), [1.0, 65.0, 129.0, 1.0, 65.0, 129.0, 1.0, 65.0]);
}

#[test]
fn the_urb_by_handles() {
    let ram = ram();
    let mut urb = vec![0u8; 4096];
    let mut seat = Seat { urb: &mut urb, ..Seat::default() };
    let handles = [0, 2, 4, 6, 8, 10, 12, 14];
    let data = |n: u32| core::array::from_fn(|slot| 100 * n + slot as u32);
    // Two words from the second oword on, each slot one oword farther than
    // the one before; the odd slots leave out the first word.
    let offsets = core::array::from_fn(|slot| slot as u32 % 4);
    let masks = core::array::from_fn(|slot| if slot % 2 == 0 { 0xff_0000 } else { 0xfe_0000 });
    let write = Ask { unit: 6, words: [1 << 19 | 1 << 17 | 1 << 15 | 1 << 4 | 7, 0], lanes: 0x7f, sent: vec![handles, offsets, masks, data(1), data(2)], answers: 0 };
    ask(&ram, &mut seat, write).unwrap();
    let read = Ask { unit: 6, words: [1 << 19 | 1 << 17 | 1 << 4 | 8, 0], lanes: 0xff, sent: vec![handles, offsets], answers: 2 };
    let got = ask(&ram, &mut seat, read).unwrap();
    assert_eq!(got, [[100, 0, 102, 0, 104, 0, 106, 0], [200, 201, 202, 203, 204, 205, 206, 0]]);
    assert_eq!(urb[128 + 32 + 4..][..4], 201u32.to_le_bytes());
    let far = Ask { unit: 6, words: [1 << 19 | 8, 0], lanes: 1, sent: vec![[64; 8]], answers: 1 };
    assert!(ask(&ram, &mut Seat { urb: &mut urb, ..Seat::default() }, far).is_err());
}

#[test]
fn colours_of_eight_and_sixteen() {
    let ram = ram();
    let mut out = Outputs::default();
    let give = |out: &mut Outputs, words, lanes, sent: Vec<[u32; 8]>| ask(&ram, &mut Seat { outputs: Some(out), ..Seat::default() }, Ask { unit: 5, words, lanes, sent, answers: 0 });
    let write = 0xc << 14;
    // Sixteen slots, to the second target.
    give(&mut out, [write, 1 << 12], 0x0ff3, (0..8).map(|n| [n; 8]).collect()).unwrap();
    assert_eq!((out.written, out.lit, out.last), ([0, 0x0ff3, 0, 0, 0, 0, 0, 0], 0x0ff3, false));
    assert_eq!(out.colors[1].map(|c| (c[0], c[8], c[12])), [(0, 1, 0), (2, 3, 0), (4, 5, 0), (6, 7, 0)]);
    // Eight, the last, with coverage and depth as the thread's header says.
    out.start[0] = 1 << 13 | 1 << 12;
    let coverage = [0x0002_0001, 0x0004_0003, 0, 0, 0, 0, 0, 0];
    give(&mut out, [write | 1 << 12 | 4 << 8, 0], 0xf, vec![coverage, [9; 8], [8; 8], [7; 8], [6; 8], [5; 8]]).unwrap();
    assert!(out.last);
    assert_eq!((out.coverage[..5].to_vec(), out.depth[3], out.colors[0][3][3]), (vec![1, 2, 3, 4, u32::MAX], 5, 6));
    // With a header its masks count, not the lanes.
    let mut out = Outputs::default();
    let head = [[0; 8], [0, 0, 0, 0, 0, 0, 0, 0xffff_0006]];
    give(&mut out, [write | 1 << 19 | 4 << 8, 0], 0xff, [&head[..], &[[1; 8]; 4]].concat()).unwrap();
    assert_eq!(out.lit, 6);
    // A length that does not go with what the header says.
    assert!(give(&mut out, [write | 4 << 8, 0], 0xff, vec![[1; 8]; 5]).is_err());
}

#[test]
fn places_in_a_pixel() {
    // A plane with perspective: the weights over w and 1/w are linear.
    let over = |x: f64, y: f64| 0.5 + 0.03 * x - 0.02 * y;
    let first = |x: f64, y: f64| 0.1 + 0.05 * x + 0.01 * y;
    let second = |x: f64, y: f64| 0.2 - 0.02 * x + 0.04 * y;
    let centre = |slot: usize| ((slot / 4 * 6 + slot % 2) as f64, (slot % 4 / 2) as f64);
    let row = |f: &dyn Fn(f64, f64) -> f64| core::array::from_fn(|s| f(centre(s).0, centre(s).1) as f32);
    let mut pixels = Pixels {
        linear: [row(&first), row(&second)],
        perspective: [row(&|x, y| first(x, y) / over(x, y)), row(&|x, y| second(x, y) / over(x, y))],
        over_w: row(&over),
        count: 4,
        ..Pixels::default()
    };
    pixels.samples[..4].copy_from_slice(&[[-0.125, -0.375], [0.375, -0.125], [-0.375, 0.125], [0.125, 0.375]]);
    pixels.coverage = [15; 16];
    pixels.coverage[5] = 0b1010;
    let ram = ram();
    let check = |descriptor: u32, sent: Vec<[u32; 8]>, linear: bool, at: &dyn Fn(usize) -> (f64, f64)| {
        let got = ask(&ram, &mut Seat { pixels: Some(&pixels), ..Seat::default() }, Ask { unit: 11, words: [descriptor | 1 << 16, 0], lanes: 0xffff, sent, answers: 4 }).unwrap();
        for slot in 0..16 {
            let ((cx, cy), (dx, dy)) = (centre(slot), at(slot));
            let (x, y) = (cx + dx, cy + dy);
            let w = if linear { 1.0 } else { over(x, y) };
            for (n, want) in [first(x, y) / w, second(x, y) / w].iter().enumerate() {
                let got = f32::from_bits(got[slot / 8 * 2 + n][slot % 8]);
                assert!((f64::from(got) - want).abs() < 1e-5, "slot {slot}: {got} for {want}");
            }
        }
    };
    let none = || vec![[0; 8]];
    // An offset for all: 3/16 right, 5/16 up.
    check(0xb << 4 | 3, none(), false, &|_| (3.0 / 16.0, -5.0 / 16.0));
    check(1 << 14 | 0xb << 4 | 3, none(), true, &|_| (3.0 / 16.0, -5.0 / 16.0));
    check(1 << 12 | 2 << 4, none(), false, &|_| (-0.375, 0.125));
    // The centroid: the centre where all is covered.
    check(2 << 12, none(), false, &|slot| if slot == 5 { (0.375, -0.125) } else { (0.0, 0.0) });
    let x: [u32; 8] = core::array::from_fn(|n| n as u32);
    check(3 << 12, vec![x, x, x.map(|n| (n as i32 - 8) as u32), x], false, &|slot| {
        let n = (slot % 8) as f64;
        (n / 16.0, if slot < 8 { (n - 8.0) / 16.0 } else { n / 16.0 })
    });
}

#[test]
fn units_and_kinds_that_are_not_there() {
    let ram = ram();
    for (unit, words) in [(0u8, 0), (1, 0), (4, 0), (13, 0), (2, 1 << 17 | 0x17 << 12), (12, 0x1f << 14), (10, 5 << 14), (6, 0), (5, 0xc << 14), (11, 0), (3, 0)] {
        assert!(port(&ram, unit, words, 1, &[[0; 8]], 1).is_err(), "unit {unit}, {words:#x}");
    }
}
