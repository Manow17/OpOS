//! Planes, the cursor, vertical blanks and AUX (vol 12, 2c1, 2c2).

mod bench;
use bench::*;
use opos_xe::Mmio;
use opos_xe_model::Model;
use std::sync::atomic::Ordering;

const CTL: u32 = 0x7_0180;
const STRIDE: u32 = 0x7_0188;
const SIZE: u32 = 0x7_0190;
const SURF: u32 = 0x7_019C;
const LIVE: u32 = 0x7_01AC;
const FRAME: u64 = 166_667;
const WIDTH: u32 = 256;
const HEIGHT: u32 = 160;

fn lit() -> Bench {
    let b = Bench::lit(WIDTH, HEIGHT);
    // The pipe's interrupts: the blank and plane 1's flip.
    b.write(0x4_4404, !(1 | 1 << 3));
    b.write(0x4_440C, 1 | 1 << 3);
    b.write(0x4_4200, 1 << 31);
    b.quiet();
    b
}

fn pass(b: &Bench, time: u64) {
    b.ram.time.fetch_add(time, Ordering::Relaxed);
}

/// A surface of the lit size, each pixel `value`, in the global table.
fn surface(b: &mut Bench, value: u32) -> u64 {
    let pages = (WIDTH * HEIGHT * 4).div_ceil(4096);
    let mut first = 0;
    for i in 0..pages {
        let page = b.page();
        b.ram.fill(page, &[value; 1024]);
        let at = b.map(page);
        if i == 0 {
            first = at;
        }
    }
    first
}

#[test]
fn what_the_firmware_left_is_there() {
    let b = lit();
    assert_eq!(b.read(0x7_0008) >> 30, 3);
    assert_eq!(b.read(0x6_001C), (WIDTH - 1) << 16 | (HEIGHT - 1));
    assert_eq!(b.read(CTL), 1 << 31 | 8 << 23);
    assert_eq!(b.read(STRIDE) * 64, WIDTH * 4);
    let picture = b.chip.picture().unwrap();
    assert_eq!((picture.width, picture.height), (WIDTH, HEIGHT));
    // The picture's memory is at address 0 of the global table.
    let entry = b.read(0x80_0000) as u64 & !0xFFF;
    b.ram.set_word(entry + 4, 0xAABBCC);
    assert_eq!(b.chip.picture().unwrap().pixels[..3], [0, 0xAABBCC, 0]);
    // Without a screen nothing is on.
    let dark = Model::new(Ram::new(), 0x9A49, None);
    assert_eq!((dark.read(0x7_0008), dark.picture()), (0, None));
}

#[test]
fn a_flip_shows_from_the_next_blank_on() {
    let mut b = lit();
    let at = surface(&mut b, 0x112233);
    let before = b.read(0x7_0044);
    b.write(SURF, at as u32);
    assert_eq!((b.read(LIVE), b.read(SURF)), (0, at as u32));
    assert_eq!(b.chip.picture().unwrap().pixels[0], 0);
    assert_eq!(b.read(0x7_0044), before + 1);
    let frames = b.read(0x7_0040);
    pass(&b, FRAME);
    assert_eq!(b.read(0x7_0040), frames + 1);
    assert_eq!(b.read(LIVE), at as u32);
    assert!(b.chip.picture().unwrap().pixels.iter().all(|p| *p == 0x112233));
    // The interrupt, as the manual serves it (12:"Interrupt Service").
    assert!(b.chip.irq());
    assert_eq!(b.read(0x19_0010) >> 16 & 1, 1);
    b.write(0x19_0010, 1 << 16);
    b.write(0x4_4200, 0);
    assert_eq!(b.read(0x4_4200), 1 << 16);
    assert_eq!(b.read(0x4_4408), 1 | 1 << 3);
    b.write(0x4_4408, 1 | 1 << 3);
    assert_eq!(b.read(0x4_4408), 0);
    b.write(0x4_4200, 1 << 31);
    b.write(0x19_0010, 1 << 31);
    assert!(!b.chip.irq());
    b.quiet();
}

#[test]
fn an_identity_bit_keeps_a_second_event() {
    let b = lit();
    for _ in 0..3 {
        pass(&b, FRAME);
        b.read(0x7_0040);
    }
    // Up to two are kept (12:"display interrupts").
    b.write(0x4_4408, 1);
    assert_eq!(b.read(0x4_4408) & 1, 1);
    b.write(0x4_4408, 1);
    assert_eq!(b.read(0x4_4408) & 1, 0);
    // Not cleared: the line does not fall, so nothing new comes.
    pass(&b, FRAME);
    assert!(b.chip.irq());
    b.write(0x19_0010, 1 << 31 | 1 << 16);
    assert!(!b.chip.irq());
}

#[test]
fn only_the_address_arms_the_others() {
    let mut b = lit();
    let at = surface(&mut b, 0x445566);
    // Half as high, 16 bytes more a line: written, not armed.
    b.write(SIZE, (HEIGHT / 2 - 1) << 16 | (WIDTH - 1));
    pass(&b, 2 * FRAME);
    b.ram.set_word(b.read(0x80_0000) as u64 & !0xFFF, 7);
    let picture = b.chip.picture().unwrap();
    assert_eq!(picture.pixels[0], 7);
    b.write(SURF, at as u32);
    pass(&b, FRAME);
    let picture = b.chip.picture().unwrap();
    let half = (WIDTH * HEIGHT / 2) as usize;
    assert_eq!((picture.pixels[half - 1], picture.pixels[half]), (0x445566, 0));
    b.quiet();
}

#[test]
fn the_beam_goes_down_and_blanks() {
    let b = lit();
    let total = (b.read(0x6_000C) >> 16) + 1;
    let mut lines: Vec<u32> = (0..100).map(|_| { pass(&b, FRAME / 100); b.read(0x7_0000) }).collect();
    let blank = b.read(0x4_4400) & 1;
    assert_eq!(blank, u32::from(b.read(0x7_0000) >= HEIGHT));
    lines.sort();
    assert!(lines[0] < 5 && lines[99] < total && lines[99] >= HEIGHT, "{lines:?}");
}

#[test]
fn tiles_lie_as_the_manual_draws_them() {
    // 5:"Tile X", 5:"Tile Y": rows of 512 bytes; columns of 16 bytes.
    for (kind, stride) in [(1u32, 2u32), (4, 8)] {
        let mut b = lit();
        let at = surface(&mut b, 0);
        for page in 0..WIDTH * HEIGHT * 4 / 4096 {
            let entry = b.read(0x80_0000 + (at as u32 / 4096 + page) * 8) as u64 & !0xFFF;
            for i in 0..1024 {
                b.ram.set_word(entry + i as u64 * 4, page * 1024 + i);
            }
        }
        b.write(CTL, 1 << 31 | 8 << 23 | kind << 10);
        b.write(STRIDE, stride);
        b.write(SURF, at as u32);
        pass(&b, FRAME);
        let picture = b.chip.picture().unwrap();
        let pixel = |x: u32, y: u32| picture.pixels[(y * WIDTH + x) as usize];
        if kind == 1 {
            // The next row of a tile, the next tile, the next row of tiles.
            assert_eq!([pixel(1, 0), pixel(0, 1), pixel(128, 0), pixel(0, 8)], [1, 128, 1024, 2048]);
        } else {
            assert_eq!([pixel(1, 0), pixel(0, 1), pixel(4, 0), pixel(32, 0), pixel(0, 32)], [1, 4, 128, 1024, 8192]);
        }
        b.quiet();
    }
}

#[test]
fn the_cursor_lies_over_the_picture() {
    let mut b = lit();
    let image: Vec<u64> = (0..4).map(|_| b.page()).collect();
    let at = image.iter().map(|p| b.map(*p)).collect::<Vec<_>>()[0];
    // White, half see-through in the second pixel.
    b.ram.fill(image[0], &[0xFFFF_FFFF, 0x8080_8080]);
    b.write(0x7_0080, 0x27);
    // At (-1, 3).
    b.write(0x7_0088, 3 << 16 | 0x8001);
    b.write(0x7_0084, at as u32);
    assert_eq!(b.read(0x7_00AC), 0);
    pass(&b, FRAME);
    assert_eq!(b.read(0x7_00AC), at as u32);
    let picture = b.chip.picture().unwrap();
    assert_eq!(picture.pixels[(3 * WIDTH) as usize], 0x808080);
    assert_eq!(picture.pixels[(3 * WIDTH) as usize + 1], 0);
    b.quiet();
    // Wholly beside the picture.
    b.write(0x7_0088, 0x8040);
    b.write(0x7_0084, at as u32);
    b.broke("one pixel of the cursor");
    b.write(0x7_0088, 0);
    b.write(0x7_0144, 0);
    b.write(0x7_0084, at as u32);
    b.broke("a second watermark that is off");
    b.write(0x7_0140, 0);
    b.write(0x7_0084, at as u32);
    b.broke("a watermark within its share");
}

#[test]
fn a_plane_s_rules_are_kept() {
    let mut b = lit();
    let at = surface(&mut b, 0);
    b.write(SURF, at as u32 | 0x800);
    b.broke("begins on a page");
    b.write(CTL, 1 << 31 | 8 << 23 | 2 << 10);
    b.write(SURF, at as u32);
    b.broke("tiles is reserved");
    b.write(CTL, 1 << 31 | 8 << 23);
    b.write(SIZE, HEIGHT << 16 | (WIDTH - 1));
    b.write(SURF, at as u32);
    b.broke("inside the pipe's picture");
    b.write(SIZE, (HEIGHT - 1) << 16 | (WIDTH - 1));
    // Off, nothing, and one more than its share of 992 blocks.
    for mark in [2 << 14 | 160, 1 << 31, 1 << 31 | 993] {
        b.write(0x7_0240, mark);
        b.write(SURF, at as u32);
        b.broke("a watermark within its share");
    }
    b.write(0x7_0240, 1 << 31 | 992);
    b.write(SURF, at as u32);
    b.quiet();
    b.write(0x6_000C, 5);
    b.broke("while the transcoder runs");
}

#[test]
fn a_plane_without_its_pages_is_told() {
    let b = lit();
    b.write(0x4_4404, 0);
    b.write(SURF, 0x7000_0000);
    pass(&b, FRAME);
    assert_ne!(b.read(0x4_4408) & 1 << 7, 0);
    assert_eq!(b.broke("a page that is not there").address, 0x7000_0000);
}

#[test]
fn a_flip_at_once_waits_for_the_last() {
    let mut b = lit();
    let (one, two) = (surface(&mut b, 1), surface(&mut b, 2));
    b.write(CTL, 1 << 31 | 8 << 23 | 1 << 9);
    b.write(SURF, one as u32);
    pass(&b, 10);
    assert_eq!(b.read(LIVE), one as u32);
    b.quiet();
    b.write(SURF, two as u32);
    b.write(SURF, one as u32);
    b.broke("waits for the last");
}

/// One transaction on port A's channel; the bytes that come back, or none.
fn aux(b: &Bench, message: &[u8]) -> Option<Vec<u8>> {
    for (i, word) in message.chunks(4).enumerate() {
        let bytes = [0, 1, 2, 3].map(|k| word.get(k).copied().unwrap_or(0));
        b.write(0x6_4014 + i as u32 * 4, u32::from_be_bytes(bytes));
    }
    b.write(0x6_4010, 1 << 31 | 1 << 30 | 1 << 28 | 1 << 25 | 3 << 26 | (message.len() as u32) << 20 | 7 << 5 | 31);
    assert_eq!(b.read(0x6_4010) >> 30, 2);
    let done = b.read(0x6_4010);
    assert_eq!(done >> 30, 1);
    let bytes: Vec<u8> = (0..5).flat_map(|i| b.read(0x6_4014 + i * 4).to_be_bytes()).collect();
    (done & 1 << 28 == 0).then(|| bytes[..(done >> 20 & 0x1F) as usize].to_vec())
}

#[test]
fn the_screen_s_description_comes_over_aux() {
    let b = lit();
    assert_eq!(b.read(0x4_5444), 0);
    b.write(0x6_4010, 1 << 31 | 3 << 26 | 4 << 20 | 31);
    b.broke("have power");
    b.write(0x4_5444, 1 << 1);
    assert_eq!(b.read(0x4_5444), 3);
    // The receiver's version, natively.
    assert_eq!(aux(&b, &[0x90, 0, 0, 0]), Some(vec![0, 0x12]));
    // The description over I2C: the place, then sixteen bytes at a time.
    assert_eq!(aux(&b, &[0x40, 0, 0x50, 0, 0]), Some(vec![0]));
    let edid: Vec<u8> = (0..8).flat_map(|_| aux(&b, &[0x50, 0, 0x50, 15]).unwrap()[1..].to_vec()).collect();
    assert_eq!(edid[..8], [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0]);
    assert_eq!(edid.iter().fold(0u8, |a, b| a.wrapping_add(*b)), 0);
    let mode = &edid[54..72];
    let twelve = |low: usize, high: usize| mode[low] as u32 | (mode[high] as u32 >> 4) << 8;
    assert_eq!((twelve(2, 4), twelve(5, 7)), (WIDTH, HEIGHT));
    // Nobody at another address; nothing at all for no request.
    assert_eq!(aux(&b, &[0x50, 0, 0x37, 0]), Some(vec![0x40]));
    assert_eq!(aux(&b, &[0x50]), None);
    b.quiet();
    // Another port has no screen.
    b.write(0x4_5444, 1 << 3);
    b.write(0x6_4110, 1 << 31 | 3 << 26 | 4 << 20 | 31);
    assert_eq!((b.read(0x6_4110) >> 31, b.read(0x6_4110) >> 28 & 1), (1, 1));
}
