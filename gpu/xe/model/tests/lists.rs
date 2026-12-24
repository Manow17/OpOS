//! Execution lists, contexts and rings (vol 8), hangs and resets (vol 9).

mod bench;
use bench::*;
use opos_xe::{Frames, Mmio};

const NEW_QUEUE: u32 = 1;
const IDLE: u32 = 0x7FF;

/// To, from, new queue, and why the old one left (2d:279).
fn told(status: u64) -> (u32, u32, u32, u32) {
    let (to, from) = (status as u32, (status >> 32) as u32);
    (to >> 15 & 0x7FF, from >> 15 & 0x7FF, to & 1, from & 0xF)
}

/// A program with one page at 10000h and one for a batch at 20000h.
struct Program {
    space: Space,
    data: u64,
    batch: u64,
}
fn program(b: &Bench) -> Program {
    let space = b.space();
    let (data, batch) = (b.page(), b.page());
    b.bind(&space, 0x1_0000, data);
    b.bind(&space, 0x2_0000, batch);
    Program { space, data, batch }
}

#[test]
fn a_context_runs_and_its_status_is_told() {
    for (base, class) in [(RENDER, 0), (COPY, 3), (COMPUTE, 5)] {
        let mut b = Bench::new();
        let p = program(&b);
        let mut c = b.context(base, &p.space, 5);
        b.emit(&mut c, &store(0x1_0000, 0x1234));
        b.emit(&mut c, &[USER_INTERRUPT]);
        assert_eq!(b.read(base + 0x234) & 0x89, 1);
        assert_eq!(b.read(base + 0x9C) >> 9 & 1, 1);
        b.submit(&[&c]);
        // A load waits (2c1:893).
        assert_eq!(b.read(base + 0x234) & 0x4000_0009, 0x4000_0008);
        assert!(!b.chip.irq());
        b.run();
        assert_eq!(b.ram.word(p.data), 0x1234);
        let page = b.pages[&base];
        // Vol 8: from idle to the context by a new queue; then to idle, done.
        assert_eq!(told(b.ram.read(page + 64)), (5, IDLE, NEW_QUEUE, 0));
        assert_eq!(told(b.status(base).0), (IDLE, 5, 0, 0));
        assert!(b.chip.irq());
        assert_eq!(b.serve(), [(class, 1 | 1 << 8)].into());
        assert!(!b.chip.irq());
        // The image has where the ring got to.
        assert_eq!(b.ram.word(c.image + 5 * 4), c.tail);
        b.quiet();
    }
}

#[test]
fn elements_run_one_after_another_and_empty_ones_are_skipped() {
    let mut b = Bench::new();
    let p = program(&b);
    let mut contexts: Vec<_> = (1..=3).map(|n| b.context(RENDER, &p.space, n)).collect();
    for (i, c) in contexts.iter_mut().enumerate() {
        b.emit(c, &store(0x1_0000 + i as u64 * 4, i as u32 + 1));
    }
    let empty = b.context(RENDER, &p.space, 9);
    // Through the port, low half first, sixteen writes (2c1:899).
    let all = [Some(&contexts[0]), None, Some(&contexts[1]), Some(&empty), None, None, None, Some(&contexts[2])];
    for d in all {
        let d = d.map_or(0, |c| c.descriptor());
        b.write(RENDER + 0x230, d as u32);
        b.write(RENDER + 0x230, (d >> 32) as u32);
    }
    assert_eq!(b.read(RENDER + 0x510), contexts[0].descriptor() as u32);
    b.write(RENDER + 0x550, 1);
    b.run();
    assert_eq!([0, 4, 8].map(|i| b.ram.word(p.data + i)), [1, 2, 3]);
    let page = b.pages[&RENDER];
    let seen: Vec<_> = (0..5).map(|i| told(b.ram.read(page + 64 + i * 8))).collect();
    assert_eq!(seen, [(1, IDLE, 1, 0), (2, 1, 0, 0), (9, 2, 0, 0), (3, 9, 0, 0), (IDLE, 3, 0, 0)]);
}

#[test]
fn a_new_list_waits_for_a_command_that_can_be_left() {
    let mut b = Bench::new();
    let p = program(&b);
    let (mut low, mut high) = (b.context(RENDER, &p.space, 1), b.context(RENDER, &p.space, 2));
    // A batch that writes, may be left, and writes again.
    let mut batch = Vec::new();
    batch.extend(store(0x1_0000, 1));
    batch.push(ARB_CHECK);
    batch.extend(store(0x1_0004, 2));
    batch.push(BATCH_END);
    b.ram.fill(p.batch, &batch);
    b.emit(&mut low, &start(0x2_0000));
    b.emit(&mut low, &store(0x1_0008, 3));
    b.submit(&[&low]);
    // The model runs 100 commands in the least time there is, so the other
    // list is loaded before it begins: it then waits for the first check.
    b.emit(&mut high, &store(0x1_000C, 4));
    let d = high.descriptor();
    b.write(RENDER + 0x510, d as u32);
    b.write(RENDER + 0x514, (d >> 32) as u32);
    b.write(RENDER + 0x550, 1);
    assert_eq!(b.read(RENDER + 0x234) & 2, 2);
    let seen = b.run();
    assert!(seen.is_empty());
    assert_eq!([0, 4, 8, 12].map(|i| b.ram.word(p.data + i)), [1, 0, 0, 4]);
    let page = b.pages[&RENDER];
    assert_eq!(told(b.ram.read(page + 64 + 8)), (2, 1, 1, 5));
    // Taken in again it goes on inside its batch, which is told whole.
    b.submit(&[&low]);
    let seen = b.run();
    assert_eq!([0, 4, 8, 12].map(|i| b.ram.word(p.data + i)), [1, 2, 3, 4]);
    assert_eq!(seen.len(), 1);
    let names: Vec<_> = seen[0].iter().map(|p| p.name).collect();
    assert_eq!(names, ["MI_BATCH_BUFFER_START", "MI_STORE_DATA_IMM", "MI_ARB_CHECK", "MI_STORE_DATA_IMM", "MI_BATCH_BUFFER_END"]);
    b.quiet();
}

#[test]
fn a_batch_that_may_not_be_left_is_not() {
    let mut b = Bench::new();
    let p = program(&b);
    let (mut low, mut high) = (b.context(COPY, &p.space, 1), b.context(COPY, &p.space, 2));
    b.emit(&mut low, &[0x0400_0000]);
    b.emit(&mut low, &store(0x1_0000, 1));
    b.emit(&mut low, &[ARB_CHECK]);
    b.emit(&mut low, &store(0x1_0004, 2));
    // On again: here it is left.
    b.emit(&mut low, &[0x0400_0001]);
    b.emit(&mut low, &store(0x1_0008, 3));
    b.emit(&mut high, &store(0x1_000C, 4));
    b.submit(&[&low]);
    b.submit(&[&high]);
    b.run();
    assert_eq!([0, 4, 8, 12].map(|i| b.ram.word(p.data + i)), [1, 2, 0, 4]);
}

#[test]
fn the_same_context_again_only_reads_its_tail() {
    let mut b = Bench::new();
    let p = program(&b);
    let mut c = b.context(RENDER, &p.space, 6);
    b.emit(&mut c, &store(0x1_0000, 1));
    b.emit(&mut c, &[ARB_CHECK]);
    b.submit(&[&c]);
    b.submit(&[&c]);
    b.run();
    let page = b.pages[&RENDER];
    // To itself, from itself, by a new queue.
    assert_eq!(told(b.ram.read(page + 72)), (6, 6, 1, 5));
    assert_eq!(told(b.status(RENDER).0), (IDLE, 6, 0, 0));
    b.quiet();
}

#[test]
fn an_unsuccessful_semaphore_gives_the_engine_away() {
    let mut b = Bench::new();
    let p = program(&b);
    let (mut waits, mut other) = (b.context(RENDER, &p.space, 1), b.context(RENDER, &p.space, 2));
    // Polls until the word is at least 5.
    b.emit(&mut waits, &[0x0E00_9003, 5, 0x1_0000, 0, 0]);
    b.emit(&mut waits, &store(0x1_0004, 1));
    b.emit(&mut other, &store(0x1_0008, 1));
    b.submit(&[&waits, &other]);
    b.run();
    assert_eq!([4, 8].map(|i| b.ram.word(p.data + i)), [0, 1]);
    let page = b.pages[&RENDER];
    assert_eq!(told(b.ram.read(page + 72)), (2, 1, 0, 4));
    assert_ne!(b.serve()[&0] & 1 << 11, 0);
    b.ram.set_word(p.data, 5);
    b.submit(&[&waits]);
    b.run();
    assert_eq!(b.ram.word(p.data + 4), 1);
    b.quiet();
}

#[test]
fn a_masked_status_is_not_told() {
    let mut b = Bench::new();
    let p = program(&b);
    let mut c = b.context(RENDER, &p.space, 1);
    b.emit(&mut c, &store(0x1_0000, 1));
    // From idle to active (2c1:262).
    b.write(RENDER + 0x218, 1);
    b.submit(&[&c]);
    b.run();
    let page = b.pages[&RENDER];
    assert_eq!(told(b.ram.read(page + 64)), (IDLE, 1, 0, 0));
    assert_eq!(b.ram.read(page + 72), 0);
}

#[test]
fn preempt_to_idle_leaves_nothing_running() {
    let mut b = Bench::new();
    let p = program(&b);
    let mut c = b.context(RENDER, &p.space, 1);
    b.emit(&mut c, &[ARB_CHECK]);
    b.emit(&mut c, &store(0x1_0000, 1));
    b.submit(&[&c]);
    b.write(RENDER + 0x550, 2);
    b.run();
    assert_eq!(b.ram.word(p.data), 0);
    assert_eq!(told(b.status(RENDER).0), (IDLE, 1, 0, 5));
    b.quiet();
}

#[test]
fn preempt_to_idle_of_an_idle_engine_changes_nothing() {
    let mut b = Bench::new();
    let p = program(&b);
    let mut c = b.context(RENDER, &p.space, 1);
    b.write(RENDER + 0x550, 2);
    b.run();
    b.emit(&mut c, &[ARB_CHECK]);
    b.emit(&mut c, &store(0x1_0000, 1));
    b.submit(&[&c]);
    b.run();
    assert_eq!(b.ram.word(p.data), 1);
    b.quiet();
}

#[test]
fn a_ring_goes_round() {
    let mut b = Bench::new();
    let p = program(&b);
    let mut c = b.context(RENDER, &p.space, 1);
    for i in 0..400u32 {
        b.emit(&mut c, &store(0x1_0000 + (i as u64 % 512) * 4, i + 1));
        b.submit(&[&c]);
        b.run();
        assert_eq!(b.ram.word(p.data + (i as u64 % 512) * 4), i + 1);
    }
    // Bits 31:21 of the head count the rounds.
    assert_eq!(b.ram.word(c.image + 5 * 4) >> 21, 400 * 16 / 4096);
    b.quiet();
}

#[test]
fn a_command_cut_by_the_tail_is_refused() {
    let mut b = Bench::new();
    let p = program(&b);
    let mut c = b.context(RENDER, &p.space, 1);
    b.emit(&mut c, &store(0x1_0000, 1));
    b.ram.set_word(c.image + 7 * 4, 8);
    b.submit(&[&c]);
    b.run();
    b.broke("the tail lies inside a command");
    assert_eq!(b.ram.word(p.data), 0);
}

#[test]
fn a_broken_descriptor_or_image_does_not_run() {
    let mut b = Bench::new();
    let p = program(&b);
    let mut c = b.context(RENDER, &p.space, 1);
    b.emit(&mut c, &store(0x1_0000, 1));
    for (bit, rule) in [(1u64 << 61, "class"), (1 << 48, "one engine"), (1 << 11, "reserved"), (0x7FE << 37, "7FFh"), (1 << 32, "virtual"), (1 << 8, "own tables"), (1 << 6, "fault")] {
        let d = c.descriptor() ^ bit;
        b.write(RENDER + 0x510, d as u32);
        b.write(RENDER + 0x514, (d >> 32) as u32);
        b.write(RENDER + 0x550, 1);
        b.run();
        b.broke(rule);
    }
    // The engine's part was never saved, and is asked for.
    b.ram.set_word(c.image + 3 * 4, 0x0001_0000);
    b.submit(&[&c]);
    b.run();
    b.broke("after it was saved once");
    assert_eq!(b.ram.word(p.data), 0);
}

#[test]
fn an_engine_that_was_not_set_up_runs_nothing() {
    // Each register as the manual has it at the start, and as it has to be.
    for (reg, without, with, rule) in [(0x29C, 0x0008_0000, 0x0008_0008, "legacy mode"), (0x9C, 0x0100_0100, 0x0100_0000, "let go")] {
        let mut b = Bench::new();
        let p = program(&b);
        let mut c = b.context(RENDER, &p.space, 5);
        b.emit(&mut c, &store(0x1_0000, 1));
        b.write(RENDER + reg, without);
        b.submit(&[&c]);
        b.run();
        assert_eq!((b.ram.word(p.data), b.broke(rule).value), (0, 1));
        b.write(RENDER + reg, with);
        b.submit(&[&c]);
        b.run();
        assert_eq!(b.ram.word(p.data), 1);
        b.quiet();
    }
}

#[test]
fn a_stopped_engine_stays_so_through_a_reset() {
    let mut b = Bench::new();
    let p = program(&b);
    let mut c = b.context(RENDER, &p.space, 5);
    b.emit(&mut c, &store(0x1_0000, 1));
    b.write(RENDER + 0x9C, 0x0100_0100);
    b.reset(RENDER);
    b.submit(&[&c]);
    b.run();
    assert_eq!(b.ram.word(p.data), 0);
    b.broke("let go");
    b.write(RENDER + 0x9C, 0x0100_0000);
    b.run();
    assert_eq!(b.ram.word(p.data), 1);
    b.quiet();
}

#[test]
fn a_page_that_is_not_there_stops_the_engine_until_a_reset() {
    let mut b = Bench::new();
    let p = program(&b);
    let mut c = b.context(RENDER, &p.space, 1);
    b.emit(&mut c, &store(0x7000_0000_0000 | 0x5_5000, 1));
    b.emit(&mut c, &store(0x1_0000, 1));
    b.submit(&[&c]);
    b.run();
    // Bits 47:44 of the address, a program's (2c1:906).
    assert_eq!(b.read(0xCEBC), 7 | 1 << 5);
    let fault = b.broke("not there");
    assert_eq!(fault.address, 0x7000_0005_5000);
    assert_eq!(b.serve()[&0] & 0x8080, 0x8080);
    b.run();
    assert_eq!(b.ram.word(p.data), 0);
    // No handshake after a catastrophic error (vol 9, "Reset").
    b.write(RENDER + 0xD0, 0x0001_0001);
    assert_eq!(b.read(RENDER + 0xD0) & 2, 0);
    b.reset(RENDER);
    let mut again = b.context(RENDER, &p.space, 2);
    b.emit(&mut again, &store(0x1_0000, 9));
    b.submit(&[&again]);
    b.run();
    assert_eq!(b.ram.word(p.data), 9);
    b.quiet();
}

#[test]
fn a_hang_ends_with_a_reset_a_thousand_times() {
    let mut b = Bench::new();
    let p = program(&b);
    b.ram.fill(p.batch, &[store(0x1_0000, 7).as_slice(), &[BATCH_END]].concat());
    let (mut c, image) = (b.context(RENDER, &p.space, 1), b.page());
    // The image as it was before the first run.
    let first: Vec<u32> = (0..0x34).map(|i| b.ram.word(c.image + i * 4)).collect();
    b.ram.fill(image, &first);
    let addresses = b.pages.clone();
    for round in 0..1000 {
        b.ram.write(p.data, 0);
        b.chip.hang(true);
        b.emit(&mut c, &start(0x2_0000));
        b.submit(&[&c]);
        assert!(b.run().is_empty());
        assert_eq!(b.read(RENDER + 0x9C) >> 9 & 1, 0, "round {round}");
        b.chip.hang(false);
        b.write(RENDER + 0xD0, 0x0001_0001);
        assert_eq!(b.read(RENDER + 0xD0) & 2, 2);
        b.write(0x941C, 2);
        while b.read(0x941C) & 2 != 0 {}
        // As a driver does it: the same page, the image as at first.
        b.write(RENDER + 0x80, 0x10_0000);
        b.write(RENDER + 0x29C, 0x0008_0008);
        assert_eq!(b.pages, addresses);
        b.ram.fill(c.image, &first);
        c.tail = 0;
        b.emit(&mut c, &start(0x2_0000));
        b.submit(&[&c]);
        assert_eq!(b.run().len(), 1);
        assert_eq!(b.ram.word(p.data), 7);
        b.serve();
        b.ram.fill(c.image, &first);
        c.tail = 0;
    }
    b.quiet();
}

#[test]
fn a_hang_that_is_let_go_goes_on() {
    let mut b = Bench::new();
    let p = program(&b);
    b.ram.fill(p.batch, &[store(0x1_0000, 7).as_slice(), &[BATCH_END]].concat());
    let mut c = b.context(COPY, &p.space, 1);
    b.emit(&mut c, &start(0x2_0000));
    b.submit(&[&c]);
    b.chip.hang(true);
    assert!(b.run().is_empty());
    b.chip.hang(false);
    assert_eq!(b.run().len(), 1);
    b.quiet();
}

#[test]
fn an_engine_at_work_is_asked_before_a_reset() {
    let mut b = Bench::new();
    let p = program(&b);
    let mut c = b.context(COPY, &p.space, 1);
    b.emit(&mut c, &store(0x1_0000, 7));
    b.submit(&[&c]);
    b.write(0x941C, 4);
    b.broke("asked before it is reset");
}

#[test]
fn a_batch_is_given_before_what_follows_it() {
    let mut b = Bench::new();
    let p = program(&b);
    b.ram.fill(p.batch, &[BATCH_END]);
    let mut c = b.context(RENDER, &p.space, 1);
    for i in 0..2 {
        b.emit(&mut c, &start(0x2_0000));
        b.emit(&mut c, &store(0x1_0000, i + 1));
    }
    b.submit(&[&c]);
    let mut fences = Vec::new();
    b.chip.step(10, &mut |_| {
        // The model can be used from here: its lock is free.
        assert_eq!(b.chip.read(RENDER + 0x9C) >> 9 & 1, 0);
        fences.push(b.ram.word(p.data));
    });
    assert_eq!(fences, [0, 1]);
}

#[test]
fn events_that_are_not_enabled_are_dropped_and_masked_ones_wait() {
    let mut b = Bench::new();
    let p = program(&b);
    let mut c = b.context(RENDER, &p.space, 1);
    b.write(RENDER + 0x218, !0);
    let mut poke = |b: &Bench| {
        b.emit(&mut c, &[USER_INTERRUPT]);
        b.submit(&[&c]);
        b.run();
    };
    b.write(0x19_0030, 0);
    poke(&b);
    b.write(0x19_0030, !0);
    assert!(!b.chip.irq());
    b.write(0x19_0090, 1 << 16);
    poke(&b);
    assert!(!b.chip.irq());
    b.write(0x19_0090, 0);
    assert!(b.chip.irq());
    // New events while the first are served come after them (13:55).
    assert_eq!(b.read(0x19_0018), 1);
    poke(&b);
    b.write(0x19_0070, 1);
    assert_eq!(b.read(0x19_0060), 1 << 31 | 1);
    b.write(0x19_0060, 1 << 31);
    b.write(0x19_0018, 1);
    b.quiet();
}

/// Two jobs on the copy engine; the second ends after so many steps of the
/// first one's service. Gives the events told in it, then those told after.
fn told_around(steps: usize) -> (u32, u32) {
    let mut b = Bench::new();
    let p = program(&b);
    let mut c = b.context(COPY, &p.space, 1);
    b.write(COPY + 0x218, !0);
    let mut job = |b: &Bench, words: &[u32]| {
        b.emit(&mut c, words);
        b.submit(&[&c]);
        b.run();
    };
    job(&b, &[USER_INTERRUPT]);
    b.write(0x19_0010, 0);
    assert_eq!(b.read(0x19_0010), 1);
    let mut events = 0;
    let service: [&mut dyn FnMut(&Bench); 5] = [
        &mut |b| assert_eq!(b.read(0x19_0018), 1 << 15),
        &mut |b| b.write(0x19_0070, 1 << 15),
        &mut |b| events = b.read(0x19_0060),
        &mut |b| b.write(0x19_0060, 1 << 31),
        &mut |b| b.write(0x19_0018, 1 << 15),
    ];
    for (i, step) in service.into_iter().enumerate() {
        step(&b);
        if i + 1 == steps {
            // MI_FLUSH_DW with Notify Enable.
            job(&b, &[0x1300_0103, 0, 0, 0, 0]);
        }
    }
    assert_eq!(events >> 16, 1 << 15 | 3);
    b.write(0x19_0010, 1 << 31);
    assert!(b.chip.irq(), "a second event follows the clearing");
    let after = b.serve()[&3];
    assert!(!b.chip.irq());
    b.quiet();
    (events & 0xFFFF, after)
}

#[test]
fn an_event_while_an_engine_is_served_is_told_after_it() {
    const USER: u32 = 1;
    const NOTIFY: u32 = 1 << 4;
    // Before the selection it is among the events selected, too.
    assert_eq!(told_around(1), (USER | NOTIFY, 0));
    for steps in 2..=5 {
        assert_eq!(told_around(steps), (USER, NOTIFY), "after step {steps}");
    }
}

#[test]
fn an_engines_bit_is_cleared_only_after_its_service() {
    // What the driver does between the read of the engines and the clearing.
    let select = |b: &Bench| b.write(0x19_0070, 1);
    let read = |b: &Bench| _ = b.read(0x19_0060);
    let clear = |b: &Bench| b.write(0x19_0060, 1 << 31);
    let services: [&[&dyn Fn(&Bench)]; 6] =
        [&[], &[&select], &[&select, &read], &[&select, &clear], &[&select, &read, &clear, &select], &[&select, &read, &clear]];
    for (i, service) in services.iter().enumerate() {
        let mut b = Bench::new();
        let p = program(&b);
        let mut c = b.context(RENDER, &p.space, 1);
        b.emit(&mut c, &[USER_INTERRUPT]);
        b.submit(&[&c]);
        b.run();
        assert_eq!(b.read(0x19_0018), 1);
        service.iter().for_each(|step| step(&b));
        b.quiet();
        b.write(0x19_0018, 1);
        // Only the last is whole.
        if i < 5 {
            b.broke("cleared after its events were read");
        }
        b.quiet();
    }
}
