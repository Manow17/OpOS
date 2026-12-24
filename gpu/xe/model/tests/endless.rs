//! Batches that never end: what they cost, and that passing over a loop
//! changes nothing that can be seen.

mod bench;
use bench::*;
use opos_xe_model::Packet;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::{Duration, Instant};

/// Counts what each test's thread holds, and refuses to hold very much.
struct Counting;
#[global_allocator]
static COUNTING: Counting = Counting;
thread_local! {
    static HELD: Cell<isize> = const { Cell::new(0) };
    static MOST: Cell<isize> = const { Cell::new(0) };
}
const REFUSED: isize = 256 << 20;
/// Two seconds of the model's time take less than one; a build that is not
/// optimized gets more.
const LIMIT: Duration = Duration::from_secs(if cfg!(debug_assertions) { 5 } else { 1 });

// SAFETY: all is left to the system's allocator; a null is a refusal.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let held = HELD.get() + layout.size() as isize;
        if held > REFUSED {
            return std::ptr::null_mut();
        }
        HELD.set(held);
        MOST.set(MOST.get().max(held));
        // SAFETY: as the caller promises.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        HELD.set(HELD.get() - layout.size() as isize);
        // SAFETY: as the caller promises.
        unsafe { System.dealloc(at, layout) }
    }
}

/// The most that `work` held at once beyond what was there.
fn most(work: impl FnOnce()) -> isize {
    let before = HELD.get();
    MOST.set(before);
    work();
    MOST.get() - before
}

const AT: u64 = 0x2_0000;
const DATA: u64 = 0x1_0000;
const SEMAPHORE_WAIT: u32 = 0x0E00_8003;
/// Adds one to a word of the program's.
const INCREMENT: [u32; 11] = [0x1780_0509, DATA as u32, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// A batch of these words, begun by a context of the engine.
fn begin(b: &mut Bench, base: u32, words: &[u32]) -> (Context, u64, u64) {
    let space = b.space();
    let data = b.page();
    b.bind(&space, DATA, data);
    let pages: Vec<u64> = words.chunks(1024).map(|_| b.page()).collect();
    for (i, part) in words.chunks(1024).enumerate() {
        b.bind(&space, AT + i as u64 * 4096, pages[i]);
        b.ram.fill(pages[i], part);
    }
    let mut c = b.context(base, &space, 1);
    b.emit(&mut c, &start(AT));
    b.submit(&[&c]);
    (c, data, pages[0])
}

#[test]
fn two_seconds_of_a_jump_to_itself_cost_next_to_nothing() {
    for (step, steps) in [(100, 200_000), (20_000_000, 1)] {
        let mut b = Bench::new();
        begin(&mut b, RENDER, &start(AT));
        let begun = Instant::now();
        let held = most(|| (0..steps).for_each(|_| b.chip.step(step, &mut |_| {})));
        let took = begun.elapsed();
        assert!(held < 64 << 20, "{held} bytes at once");
        println!("{took:?} and {held} bytes in steps of {step}");
        assert!(took < LIMIT, "{took:?} in steps of {step}");
        // It is still at work, and a reset frees the engine.
        assert_eq!(b.read(RENDER + 0x234) >> 7 & 1, 1);
        b.reset(RENDER);
        assert_eq!(b.read(RENDER + 0x234) >> 7 & 1, 0);
        b.quiet();
    }
}

#[test]
fn a_loop_stops_where_it_would_have() {
    // Rounds of several jumps, one of them to a second level and back.
    let mut words = vec![NOOP; 1024];
    words[7..10].copy_from_slice(&[BATCH_START | 1 << 22, AT as u32 + 0x800, 0]);
    words[0x203] = BATCH_END;
    words[20..23].copy_from_slice(&start(AT + 0x100));
    words[0x40 + 5..0x40 + 8].copy_from_slice(&start(AT + 0x200));
    words[0x80 + 90..0x80 + 93].copy_from_slice(&start(AT));
    // Where it is after so many commands: all of it is made ends, so that
    // the next command is the last.
    let place = |steps: u64, step: u64| {
        let mut b = Bench::new();
        let (_, _, page) = begin(&mut b, RENDER, &words);
        (0..steps).for_each(|_| assert!(b.run_for(step).is_empty()));
        b.ram.fill(page, &[BATCH_END; 1024]);
        let last = b.run_for(1).pop().unwrap().pop().unwrap();
        b.quiet();
        last.address
    };
    // A step of 1 is less than a round: nothing is passed over in it.
    let places: Vec<u64> = [1, 2, 3, 7, 50, 333].iter().map(|&n| { assert_eq!(place(1, n), place(n, 1), "after {n}"); place(1, n) }).collect();
    assert!(places.iter().any(|&p| p != places[0]), "{places:x?}");
}

#[test]
fn a_loop_sees_what_others_write_and_gives_way() {
    // Goes on until the word is over 0; then a poll that may not be left.
    let mut words = vec![0x1B20_0002, 0, DATA as u32, 0];
    words.extend(start(AT));
    let mut b = Bench::new();
    let (_, data, _) = begin(&mut b, RENDER, &words);
    b.ram.set_word(data, 1);
    assert!(b.run_for(20_000_000).is_empty());
    b.ram.set_word(data, 0);
    let ended = b.run_for(1).len();
    b.quiet();
    assert_eq!(ended, 1, "the condition was seen");

    let mut words = vec![ARB_CHECK];
    words.extend(start(AT));
    let mut b = Bench::new();
    begin(&mut b, RENDER, &words);
    b.run_for(20_000_000);
    let space = b.space();
    let page = b.page();
    b.bind(&space, DATA, page);
    let mut other = b.context(RENDER, &space, 2);
    b.emit(&mut other, &store(DATA, 5));
    b.submit(&[&other]);
    b.run_for(1);
    assert_eq!(b.ram.word(page), 5, "the loop gave way");
    b.quiet();
}

#[test]
fn a_poll_in_a_batch_that_may_not_be_left_costs_nothing() {
    let mut b = Bench::new();
    let space = b.space();
    let data = b.page();
    b.bind(&space, DATA, data);
    let mut c = b.context(RENDER, &space, 1);
    b.emit(&mut c, &[0x0400_0000]);
    // Until the word is 1 or more, then a store.
    b.emit(&mut c, &[SEMAPHORE_WAIT | 1 << 12, 1, DATA as u32, 0, 0]);
    b.emit(&mut c, &store(DATA + 8, 7));
    b.submit(&[&c]);
    let begun = Instant::now();
    b.run_for(20_000_000);
    assert!(begun.elapsed() < LIMIT);
    assert_eq!(b.ram.word(data + 8), 0);
    b.ram.set_word(data, 1);
    b.run_for(1);
    assert_eq!(b.ram.word(data + 8), 7);
    b.quiet();
}

#[test]
fn a_loop_that_counts_is_run_and_comes_in_parts() {
    let mut words = INCREMENT.to_vec();
    words.extend(start(AT));
    let mut b = Bench::new();
    let (_, data, page) = begin(&mut b, RENDER, &words);
    let (mut counted, mut parts, mut last) = (0u32, 0, "");
    let mut seen = |p: &[Packet]| {
        for packet in p {
            assert_ne!(packet.name, last, "in order");
            last = packet.name;
            counted += u32::from(packet.name == "MI_ATOMIC");
        }
        parts += 1;
    };
    let held = most(|| (0..50).for_each(|_| b.chip.step(100, &mut seen)));
    assert!(held < 64 << 20, "{held} bytes at once");
    // The first command is the ring's; then every second one counts.
    assert_eq!(b.ram.word(data), 50 * 10_000 / 2);
    b.ram.fill(page + 44, &[BATCH_END]);
    b.chip.step(1, &mut seen);
    assert_eq!((counted, last), (b.ram.word(data), "MI_BATCH_BUFFER_END"));
    assert!(parts > 2, "{parts} parts");
    b.quiet();
}

#[test]
fn a_batch_of_ordinary_size_comes_whole() {
    let mut words = Vec::new();
    while words.len() < 64 << 10 {
        words.extend(store(DATA, words.len() as u32));
    }
    words.push(BATCH_END);
    let mut b = Bench::new();
    begin(&mut b, RENDER, &words);
    let batches = b.run();
    // The ring's start of it, its stores, its end.
    assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [1 + words.len() / 4 + 1]);
    b.quiet();
}
