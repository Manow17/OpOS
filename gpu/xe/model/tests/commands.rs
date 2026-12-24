//! What the command streamer's own commands do (2a:955 to 2a:1080).

mod bench;
use bench::*;
use opos_xe::Frames;

struct Desk {
    b: Bench,
    space: Space,
    c: Context,
    data: u64,
    batch: u64,
}

/// A context of `base`, a page at 10000h, and room for a batch at 20000h.
fn desk(base: u32) -> Desk {
    let mut b = Bench::new();
    let space = b.space();
    let c = b.context(base, &space, 1);
    let (data, batch) = (b.page(), b.page());
    b.bind(&space, 0x1_0000, data);
    b.bind(&space, 0x2_0000, batch);
    Desk { b, space, c, data, batch }
}

impl Desk {
    fn ring(&mut self, words: &[u32]) {
        self.b.emit(&mut self.c, words);
        self.b.submit(&[&self.c]);
        self.b.run();
    }
    fn batch(&mut self, words: &[u32]) {
        self.b.ram.fill(self.batch, words);
        self.ring(&start(0x2_0000));
    }
    fn data(&self, i: u64) -> u32 {
        self.b.ram.word(self.data + i * 4)
    }
}

/// Loads a register pair, then stores it.
fn load(reg: u32, value: u64) -> [u32; 5] {
    [0x1100_0003, reg, value as u32, reg + 4, (value >> 32) as u32]
}
fn keep(reg: u32, at: u32) -> [u32; 4] {
    [0x1200_0002, reg, at, 0]
}

#[test]
fn the_unit_adds_subtracts_and_flags() {
    let mut d = desk(RENDER);
    let two = |op: u32, a: u32, b: u32| op << 20 | a << 10 | b;
    let mut words = Vec::new();
    words.extend(load(0x2600, 0xFFFF_FFFF));
    words.extend(load(0x2608, 1));
    // R2 = R0 + R1, R3 = R1 - R0, R4 = its borrow, R5 = ~(R0 & ~R0).
    let program = [
        two(0x080, 0x20, 0), two(0x080, 0x21, 1), two(0x100, 0, 0), two(0x180, 2, 0x31),
        two(0x080, 0x20, 1), two(0x080, 0x21, 0), two(0x101, 0, 0), two(0x180, 3, 0x31), two(0x180, 4, 0x33),
        two(0x080, 0x20, 0), two(0x480, 0x21, 0), two(0x102, 0, 0), two(0x580, 5, 0x31), two(0x180, 6, 0x32),
    ];
    words.push(0x0D00_0000 | (program.len() as u32 - 1));
    words.extend(program);
    for i in 0..10 {
        words.extend(keep(0x2610 + i * 4, 0x1_0000 + i * 4));
    }
    d.ring(&words);
    d.b.quiet();
    let long = |i| d.data(i) as u64 | (d.data(i + 1) as u64) << 32;
    assert_eq!(long(0), 0x1_0000_0000);
    assert_eq!(long(2), 1u64.wrapping_sub(0xFFFF_FFFF));
    assert_eq!(long(4), !0);
    assert_eq!(long(6), !0);
    assert_eq!(long(8), !0);
}

#[test]
fn registers_are_named_from_the_engine_s_base_or_whole() {
    // 2a:1003: with the offset's bit the register is this engine's own.
    let mut d = desk(COPY);
    d.ring(&[0x1108_0001, 0x600, 0xABCD]);
    assert_eq!(d.b.read(COPY + 0x600), 0xABCD);
    // The render engine's name for it, remapped.
    d.ring(&[0x1102_0001, 0x2604, 0x1111]);
    assert_eq!(d.b.read(COPY + 0x604), 0x1111);
    // Some bytes only.
    d.ring(&[0x1100_0301, COPY + 0x600, 0x7777_7777]);
    assert_eq!(d.b.read(COPY + 0x600), 0x7777_ABCD);
    d.b.quiet();
    d.ring(&[0x1100_0001, 0x2600, 1]);
    d.b.broke("own registers");
}

#[test]
fn a_program_s_batch_writes_only_what_it_may() {
    let mut d = desk(RENDER);
    let mut words = Vec::new();
    // MI_MODE is not for programs, a general register is.
    words.extend([0x1100_0003, 0x209C, 0x0100_0100, 0x2600, 0x55]);
    words.extend(store(0x1_0000, 1));
    words.push(BATCH_END);
    d.batch(&words);
    d.b.broke("may not write this register");
    assert_eq!((d.b.read(0x209C) & 0x100, d.b.read(0x2600), d.data(0)), (0, 0x55, 1));
    // The error is told, and goes away when written (vol 8).
    assert_eq!(d.b.read(0x20B0), 4);
    d.b.write(0x20B0, 4);
    assert_eq!(d.b.read(0x20B0), 0);
    // Global addresses are not for it either.
    let page = d.b.page();
    let place = d.b.map(page);
    d.batch(&[0x1040_0002, place as u32, 0, 9, BATCH_END]);
    d.b.broke("its own addresses only");
    assert_eq!(d.b.ram.word(page), 0);
    // Unless the driver names the register for it.
    d.b.write(0x24D0, 0x209C);
    d.batch(&[0x1100_0001, 0x209C, 0x4000_4000, BATCH_END]);
    d.b.quiet();
    assert_eq!(d.b.read(0x209C) & 0x4000, 0x4000);
}

#[test]
fn batches_nest_chain_and_end() {
    let mut d = desk(RENDER);
    let (second, third) = (d.b.page(), d.b.page());
    d.b.bind(&d.space, 0x3_0000, second);
    d.b.bind(&d.space, 0x4_0000, third);
    // The second level: writes and comes back.
    d.b.ram.fill(second, &[store(0x1_0000, 1).as_slice(), &[BATCH_END]].concat());
    // The chained one: writes, ends the first level.
    d.b.ram.fill(third, &[store(0x1_0008, 3).as_slice(), &[BATCH_END]].concat());
    let mut words = vec![0x18C0_0101, 0x3_0000, 0];
    words.extend(store(0x1_0004, 2));
    words.extend(start(0x4_0000));
    words.extend(store(0x1_000C, 4));
    d.b.ram.fill(d.batch, &words);
    d.b.emit(&mut d.c, &start(0x2_0000));
    d.b.emit(&mut d.c, &store(0x1_0010, 5));
    d.b.submit(&[&d.c]);
    let seen = d.b.run();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].len(), 8);
    assert_eq!([0, 1, 2, 3, 4].map(|i| d.data(i)), [1, 2, 3, 0, 5]);
    d.b.quiet();
}

#[test]
fn a_batch_ends_when_its_condition_fails() {
    // Goes on while memory is less than 5 (2a:975).
    for (value, went_on) in [(4, 1), (5, 0)] {
        let mut d = desk(RENDER);
        d.b.ram.set_word(d.data + 64, value);
        let mut words = vec![0x1B20_2002, 5, 0x1_0040, 0];
        words.extend(store(0x1_0000, 1));
        words.push(BATCH_END);
        d.batch(&words);
        assert_eq!(d.data(0), went_on);
        d.b.quiet();
    }
}

#[test]
fn atomics_change_memory_and_give_the_old_value() {
    let mut d = desk(COPY);
    d.b.ram.write(d.data, 0x1_0000_0005);
    // Add 3 to four bytes, inline, and return.
    let mut add = vec![0x1785_0709, 0x1_0000, 0];
    add.extend([3, 0, 0, 0, 0, 0, 0, 0]);
    d.ring(&add);
    assert_eq!((d.data(0), d.data(1), d.b.read(COPY + 0x620)), (8, 1, 5));
    // Compare 100000008h and write, with the general registers.
    let mut words = Vec::new();
    words.extend(load(COPY + 0x600, 0x1_0000_0008));
    words.extend(load(COPY + 0x610, 0x7_0000_0007));
    words.extend([0x1788_2E09, 0x1_0000, 0]);
    words.extend([0; 8]);
    d.ring(&words);
    assert_eq!(d.b.ram.read(d.data), 0x7_0000_0007);
    d.b.quiet();
}

#[test]
fn a_flush_writes_what_it_is_told() {
    let mut d = desk(COPY);
    // An immediate quadword, a notification.
    d.ring(&[0x1300_4103, 0x1_0008, 0, 0x89AB_CDEF, 0x0123_4567]);
    assert_eq!(d.b.ram.read(d.data + 8), 0x0123_4567_89AB_CDEF);
    assert_ne!(d.b.serve()[&3] & 1 << 4, 0);
    // The time: 19.2 MHz.
    let now = d.b.ram.time.load(std::sync::atomic::Ordering::Relaxed) + 1000;
    d.ring(&[0x1300_C003, 0x1_0010, 0, 0, 0]);
    assert_eq!(d.b.ram.read(d.data + 16), now * 48 / 25);
    d.b.quiet();
}

#[test]
fn a_predicate_skips_what_follows() {
    let mut d = desk(RENDER);
    let mut words = Vec::new();
    words.extend(load(0x2400, 7));
    words.extend(load(0x2408, 7));
    // Load the result of "equal", then skip while it is set.
    words.push(0x0600_0082);
    words.push(0x0080_0004);
    words.extend(store(0x1_0000, 1));
    words.push(0x0080_0000);
    words.extend(store(0x1_0004, 2));
    words.push(BATCH_END);
    d.batch(&words);
    assert_eq!((d.data(0), d.data(1)), (0, 2));
    d.b.quiet();
    // Left on at the end of the batch.
    d.batch(&[0x0080_000F, BATCH_END]);
    d.b.broke("may not be skipped");
}

#[test]
fn the_ring_changes_the_global_table() {
    let mut d = desk(RENDER);
    let page = d.b.page();
    d.ring(&[0x1180_0002, 0x5000_0000, page as u32 | 1, 0]);
    d.ring(&[0x1040_0002, 0x5000_0008, 0, 0x99]);
    assert_eq!(d.b.ram.word(page + 8), 0x99);
    d.b.quiet();
}

#[test]
fn a_command_the_engine_does_not_know_stops_it() {
    let mut d = desk(COPY);
    // A draw, on the copy engine.
    d.ring(&[0x7B00_0005, 0, 0, 0, 0, 0, 0]);
    d.b.broke("no such command");
    assert_eq!(d.b.read(COPY + 0xB0), 1);
    assert_ne!(d.b.serve()[&3] & 1 << 3, 0);
    // This error stays until the reset.
    d.b.write(COPY + 0xB0, 1);
    assert_eq!(d.b.read(COPY + 0xB0), 1);
    d.b.reset(COPY);
    assert_eq!(d.b.read(COPY + 0xB0), 0);
}

#[test]
fn a_draw_keeps_the_order_of_the_manual() {
    let draw = [0x7B00_0005, 4, 3, 0, 1, 0, 0];
    let elements = [0x7809_0001, 1 << 25, 0x2222_0000];
    let stall = [0x7A00_0004, 1 << 20, 0, 0, 0, 0];
    let mut d = desk(RENDER);
    d.batch(&[draw.as_slice(), &[BATCH_END]].concat());
    d.b.broke("a vertex element");
    // A line's stipple, without and with the stall after it.
    let stipple = [0x7908_0001, 0, 0];
    let mut d = desk(RENDER);
    d.batch(&[&elements[..], &stipple, &draw, &[BATCH_END]].concat());
    d.b.broke("a stalling PIPE_CONTROL follows");
    let mut d = desk(RENDER);
    d.batch(&[&elements[..], &stipple, &stall, &draw, &[BATCH_END]].concat());
    d.b.quiet();
    // From drawing to computing only after the flushes.
    d.batch(&[0x6904_0302, BATCH_END]);
    d.b.quiet();
    let mut d = desk(RENDER);
    d.batch(&[&elements[..], &draw, &[0x6904_0302, BATCH_END]].concat());
    d.b.broke("before the 3D pipeline is left");
}
