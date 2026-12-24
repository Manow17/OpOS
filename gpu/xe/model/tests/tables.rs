//! Both page tables, their caches, and the wells (vol 6, 13:1).

mod bench;
use bench::*;
use opos_xe::Frames;

/// Copies the word at `from` to `to` on the render engine.
fn copy(b: &Bench, c: &mut Context, from: u64, to: u64) {
    b.emit(c, &[0x1700_0003, to as u32, (to >> 32) as u32, from as u32, (from >> 32) as u32]);
    b.submit(&[c]);
    b.run();
}

#[test]
fn a_register_asleep_reads_zero_and_drops_writes() {
    let b = Bench::new();
    b.write(0x7000, 0x0001_0001);
    b.write(0xA278, 0x0001_0000);
    assert_eq!((b.read(0x0D84), b.read(0x13_0044)), (0, 1));
    assert_eq!(b.read(0x7000), 0);
    b.write(0x7000, 0x0002_0002);
    assert_eq!(b.broke("slept").address, 0x7000);
    b.write(0xA278, 0x0001_0001);
    assert_eq!(b.read(0x7000), 1);
    b.quiet();
}

#[test]
fn a_global_entry_changed_without_a_flush_is_still_used_and_noticed() {
    let mut b = Bench::new();
    let space = b.space();
    let mut c = b.context(RENDER, &space, 1);
    let (old, new) = (b.page(), b.page());
    let place = b.map(old);
    let global = |v| [0x1040_0002, place as u32, 0, v];
    b.emit(&mut c, &global(1));
    b.submit(&[&c]);
    b.run();
    assert_eq!(b.ram.word(old), 1);
    b.quiet();

    b.set_global(place, new | 1);
    b.emit(&mut c, &global(2));
    b.submit(&[&c]);
    b.run();
    assert_eq!((b.ram.word(old), b.ram.word(new)), (2, 0));
    assert_eq!(b.broke("without a flush").address, place);

    b.write(0x10_1008, 1);
    b.emit(&mut c, &global(3));
    b.submit(&[&c]);
    b.run();
    assert_eq!((b.ram.word(old), b.ram.word(new)), (2, 3));
    b.quiet();
}

#[test]
fn a_page_taken_away_without_a_flush_is_still_used_and_noticed() {
    let mut b = Bench::new();
    let space = b.space();
    let mut c = b.context(RENDER, &space, 1);
    let page = b.page();
    let at = 0x7_1234_5000;
    b.bind(&space, at, page);
    b.emit(&mut c, &store(at, 1));
    b.submit(&[&c]);
    b.run();
    b.set_entry(&space, at, 0, 0);
    b.emit(&mut c, &store(at + 4, 2));
    b.submit(&[&c]);
    b.run();
    assert_eq!(b.ram.read(page), 0x2_0000_0001);
    assert_eq!(b.broke("without a flush").address, at + 4);

    // With the flush it is gone, and the engine faults.
    b.emit(&mut c, &DROP_ADDRESSES);
    b.emit(&mut c, &store(at, 3));
    b.submit(&[&c]);
    b.run();
    assert_eq!(b.ram.word(page), 1);
    let fault = b.broke("not there");
    assert_eq!((fault.address, fault.value), (at, space.top));
}

#[test]
fn an_engine_drops_only_its_own_addresses() {
    let mut b = Bench::new();
    let space = b.space();
    let (mut r, mut c) = (b.context(RENDER, &space, 1), b.context(COPY, &space, 2));
    let (old, new) = (b.page(), b.page());
    b.bind(&space, 0x1_0000, old);
    for context in [&mut r, &mut c] {
        b.emit(context, &store(0x1_0000, 1));
        b.submit(&[context]);
    }
    b.run();
    b.bind(&space, 0x1_0000, new);
    b.write(0xCED8, 1);
    assert_eq!(b.read(0xCED8), 0);
    b.emit(&mut r, &store(0x1_0000, 5));
    b.submit(&[&r]);
    b.run();
    b.quiet();
    assert_eq!(b.ram.word(new), 5);
    b.emit(&mut c, &store(0x1_0004, 6));
    b.submit(&[&c]);
    b.run();
    b.broke("without a flush");
    assert_eq!(b.ram.word(old + 4), 6);
    b.write(0xCEE4, 1);
    b.emit(&mut c, &store(0x1_0004, 7));
    b.submit(&[&c]);
    b.run();
    assert_eq!(b.ram.word(new + 4), 7);
    b.quiet();
}

#[test]
fn large_pages_lead_to_their_places() {
    let mut b = Bench::new();
    let space = b.space();
    let mut c = b.context(RENDER, &space, 1);
    let out = b.page();
    b.bind(&space, 0x1000, out);
    // 2 MB: bit 7 of the directory's entry; the bench's memory is 16 MB.
    b.set_entry(&space, 0x4000_0000, 1, 0x80_0000 | 1 << 7 | 3);
    b.ram.set_word(0x80_0000 + 0x12_3454, 0x2222);
    copy(&b, &mut c, 0x4000_0000 + 0x12_3454, 0x1000);
    assert_eq!(b.ram.word(out), 0x2222);
    // 1 GB: at the level above.
    b.set_entry(&space, 0x80_0000_0000, 2, 1 << 7 | 3);
    copy(&b, &mut c, 0x80_0000_0000 + 0x80_0000 + 0x12_3454, 0x1004);
    assert_eq!(b.ram.word(out + 4), 0x2222);
    // 64 KB: bit 11 of the directory's entry, and every sixteenth entry.
    let table = b.page();
    b.set_entry(&space, 0xC000_0000, 1, table | 1 << 11 | 3);
    b.ram.write(table + 16 * 8, 0x90_0000 | 3);
    b.ram.set_word(0x90_0000 + 0xF008, 0x6464);
    copy(&b, &mut c, 0xC000_0000 + 0x1_F008, 0x1008);
    assert_eq!(b.ram.word(out + 8), 0x6464);
    // Null: reads give zero, writes are dropped.
    let page = b.page();
    b.ram.fill(page, &[7, 7]);
    b.set_entry(&space, 0x5000, 0, page | 1 << 9 | 3);
    b.emit(&mut c, &store(0x5000, 9));
    copy(&b, &mut c, 0x5004, 0x1000);
    assert_eq!((b.ram.word(page), b.ram.word(out)), (7, 0));
    b.quiet();
}

#[test]
fn a_page_that_is_only_read_is_not_written() {
    let mut b = Bench::new();
    let space = b.space();
    let mut c = b.context(COPY, &space, 1);
    let page = b.page();
    b.set_entry(&space, 0x5000, 0, page | 1);
    b.emit(&mut c, &store(0x5000, 9));
    b.submit(&[&c]);
    b.run();
    assert_eq!(b.ram.word(page), 0);
    b.broke("only read");
    // Page fault, and catastrophic error, from the copy engine's class.
    assert_eq!(b.serve()[&3] & 0x8080, 0x8080);
}

#[test]
fn a_global_entry_has_no_bits_above_46() {
    let b = Bench::new();
    b.set_global(0x5_0000, 1 << 46 | 1);
    b.broke("reserved bits");
}
