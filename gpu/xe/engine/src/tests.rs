//! The driver on a plain recorder of registers: which writes it makes, in
//! which order; and on the player: what becomes of jobs.

use crate::context::PLACES;
use crate::player::{Batch, Player};
use crate::regs::*;
use crate::{Error, Frames, GlobalTable, WORKAROUNDS, Xe, XeFault};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use std::sync::Mutex;

const ROCKET_LAKE: u32 = 0x4C8A;
/// Where batches lie in every space; each has 16 bytes.
const CODE: u64 = 0x12_3400_0000;

type How = Result<(), XeFault>;

struct Rig {
    p: Arc<Player>,
    xe: Arc<Xe>,
    ended: Mutex<Vec<(u32, u64, How)>>,
}

fn start(p: &Arc<Player>) -> Result<Arc<Xe>, Error> {
    Xe::start(p.clone(), p.clone(), GlobalTable::over(p.clone()), ROCKET_LAKE, 4)
}

/// A device: a space with a page of batches.
struct Device {
    space: u32,
    page: u64,
    batches: u64,
}

impl Rig {
    fn new() -> Rig {
        let p = Player::new();
        let xe = start(&p).unwrap();
        p.regs.writes();
        Rig { p, xe, ended: Mutex::default() }
    }

    fn device(&self) -> Device {
        let (space, page) = (self.xe.space().unwrap(), self.p.take().unwrap());
        self.xe.bind(space, CODE, &[page], 1).unwrap();
        Device { space, page, batches: 0 }
    }

    fn queue(&self, d: &Device, copy: bool) -> u32 {
        self.xe.queue(d.space, copy, false).unwrap()
    }

    /// Writes a batch: its address, and where its second word is.
    fn batch(&self, d: &mut Device, what: Batch, value: u64) -> (u64, u64) {
        let at = d.batches % 256 * 16;
        d.batches += 1;
        Frames::write(&*self.p, d.page + at, what as u64);
        Frames::write(&*self.p, d.page + at + 8, value);
        (CODE + at, d.page + at + 8)
    }

    /// Submits a new batch; where its second word is.
    fn submit(&self, d: &mut Device, queue: u32, serial: u64, what: Batch, value: u64) -> u64 {
        let (at, word) = self.batch(d, what, value);
        self.xe.submit(queue, serial, at, 16).unwrap();
        word
    }

    /// The engines take a step, and the driver hears of it.
    fn step(&self) {
        self.p.step();
        if self.p.irq() {
            assert!(self.xe.interrupt());
        }
        self.xe.work(&mut |queue, serial, how| self.ended.lock().unwrap().push((queue, serial, how)));
    }

    fn until(&self, what: &str, there: impl Fn(&Rig) -> bool) {
        for _ in 0..1_000_000 {
            if there(self) {
                return;
            }
            self.step();
        }
        panic!("not in a million steps: {what}");
    }

    /// Runs until `n` jobs have ended, and gives them.
    fn ends(&self, n: usize) -> Vec<(u32, u64, How)> {
        self.until("ends of jobs", |r| r.ended.lock().unwrap().len() >= n);
        core::mem::take(&mut *self.ended.lock().unwrap())
    }

    fn resets(&self) -> [u32; 2] {
        let all = self.p.resets.lock().unwrap();
        [RENDER, COPY].map(|b| all.get(&b).copied().unwrap_or(0))
    }
}

// ------------------------------------------------- the order of writes ----

/// What is set after a reset of the render engine.
fn after_a_reset() -> Vec<(u32, u32)> {
    let mut all = vec![
        (0x20EC, 0x0002_0002), (0x20EC, 0x0001_0000), (0x20A0, 0x0008_0000), (0x6604, 0xE004_0000),
        (0x7304, 0x0200_0200), (0x7010, 0x4000_4000), (0x7010, 0x0200_0200), (0x7018, 0x2000_2000),
        (0x9550, 0x0200_0200), (0xE4F4, 0x4000_4000), (0xE4F4, 0x0100_0100), (0xE48C, 0x0200_0200),
        (0xE18C, 0x8001_8001), (0xE194, 0x0001_0001), (0x94D4, 0x0003_0000),
    ];
    assert_eq!(all.len(), WORKAROUNDS.len());
    all.extend([(0x4800, 3), (0x4804, 1), (0x4808, 2), (0x480C, 0), (0x4810, 3), (0x4814, 3), (0x4818, 3), (0x481C, 3)]);
    all
}

fn engine(base: u32, reports: u32) -> [(u32, u32); 8] {
    [
        (base + 0x29C, 0x0408_0008), (base + 0x80, reports), (base + 0x98, !0), (base + 0x218, 0x7F),
        (base + 0xB0, !0), (base + 0xB4, 0xFFFF_FFFE), (base + 0xA8, !0x8189), (base + 0x9C, 0x0100_0000),
    ]
}

fn is_global(w: &(u32, u32)) -> bool {
    w.0 >= 0x80_0000 || w.0 == 0x10_1008
}

/// Every write of a start, in the manual's order: awake before anything
/// else, the engines standing before the reset, the fixed functions' clock
/// before 7000h-7FFFh, the events last, and then a job of nothing on each.
#[test]
fn a_start_in_order() {
    let p = Player::new();
    start(&p).unwrap();
    let all: Vec<(u32, u32)> = p.regs.writes().into_iter().filter(|w| !is_global(w)).collect();
    let (before, rest) = all.split_at(17);
    assert_eq!(
        before,
        [
            (0xA188, 0xFFFF_0000), (0xA188, 0x0001_0001), (0xA278, 0xFFFF_0000), (0xA278, 0x0001_0001),
            (0x19_0010, 0), (0x19_0030, 0), (0x19_0090, 0xFFFF_0000), (0x19_00A0, 0xFFFF_0000),
            (0x209C, 0x0100_0100), (0x229C, 0x0400_0400), (0x2_209C, 0x0100_0100), (0x2_229C, 0x0400_0400),
            (0x20D0, 0x0001_0001), (0x2_20D0, 0x0001_0001),
            (0x941C, 0b110),
            (0x20D0, 0x0001_0000), (0x2_20D0, 0x0001_0000),
        ]
    );
    let lost = after_a_reset();
    let (set, rest) = rest.split_at(lost.len());
    assert_eq!(set, lost);
    let (kinds, rest) = rest.split_at(64 + 32 + 2);
    assert_eq!((kinds[0], kinds[61], kinds[63]), ((0x4000, 0x37), (0x40F4, 0x05), (0x40FC, 0x37)));
    assert_eq!((kinds[64], kinds[95]), ((0xB020, 0x8030_8030), (0xB09C, 0x8010_8010)));
    assert_eq!(kinds[96..], [(0xB134, 0xC800_0020), (0xB138, 0x44)]);
    let reports = rest[1].1;
    assert_eq!(rest[..8], engine(0x2000, reports));
    assert_eq!(rest[8..16], engine(0x2_2000, reports + 4096));
    assert_eq!(rest[16..21], [(0x19_0010, 0), (0x19_0030, 0x8189_8189), (0x19_0090, 0x7E76_0000), (0x19_00A0, 0x7E76_0000), (0x19_0010, 1 << 31)]);
    let lists = &rest[21..];
    assert_eq!((lists.len(), lists[0].0, lists[16], lists[17].0, lists[33]), (34, 0x2510, (0x2550, 1), 0x2_2510, (0x2_2550, 1)));
}

/// A chip that does not wake, start again or run anything is left alone.
#[test]
fn a_dead_chip() {
    for (reg, writes) in [(WAKE_COMMON_ACK, 2), (WAKE_RENDER_ACK, 4)] {
        let p = Player::new();
        p.regs.answer(reg, if reg == WAKE_COMMON_ACK { 1 } else { 0 });
        assert_eq!(start(&p).err(), Some(Error::Lost));
        assert_eq!(p.regs.writes().len(), writes - usize::from(reg == WAKE_COMMON_ACK));
    }
    let p = Player::new();
    *p.broken.lock().unwrap() = Some(RENDER);
    assert_eq!(start(&p).err(), Some(Error::Lost));
    assert_eq!(p.memory.taken(), 0);
}

#[test]
fn an_unknown_chip_is_not_touched() {
    let p = Player::new();
    let r = Xe::start(p.clone(), p.clone(), GlobalTable::over(p.clone()), 0x2504, 0);
    assert_eq!((r.err(), p.regs.writes(), p.memory.taken()), (Some(Error::Unsupported), Vec::new(), 0));
}

/// A job: the ring first, in memory; then the list's eight places, then its
/// start.
#[test]
fn a_submission_in_order() {
    let r = Rig::new();
    let mut d = r.device();
    let (render, copy) = (r.queue(&d, false), r.queue(&d, true));
    r.p.regs.writes();
    r.submit(&mut d, render, 1, Batch::Count, 0);
    let w = r.p.regs.writes();
    assert_eq!(w.iter().map(|w| w.0).collect::<Vec<_>>(), (0..16).map(|i| 0x2510 + 4 * i).chain([0x2550]).collect::<Vec<_>>());
    // Own addresses of 48 bits, normal priority, valid; a number of its own.
    assert_eq!((w[0].1 & 0xFFF, w[0].1 >> 31, w[1].1 & 0x1F, w[1].1 >> 29), (0x319, 1, 0, 0));
    assert!(w[2..16].iter().all(|w| w.1 == 0) && w[16].1 == 1);
    r.submit(&mut d, copy, 1, Batch::Count, 0);
    let w = r.p.regs.writes();
    assert_eq!((w[0].0, w[0].1 & 0xFFF, w[1].1 >> 29, w[16]), (0x2_2510, 0x119, 3, (0x2_2550, 1)));
    // What the engines read was out of the processor's caches.
    let code = d.page..d.page + 4096;
    assert!(r.p.memory.unflushed().iter().all(|a| code.contains(a)));
}

/// A reset of the render engine: it stands, is asked, is reset, and has all
/// again before it runs anything; the copy engine is not touched.
#[test]
fn a_reset_in_order() {
    let r = Rig::new();
    let mut d = r.device();
    let q = r.queue(&d, false);
    r.submit(&mut d, q, 1, Batch::Hang, 0);
    r.until("a second of it", |r| r.xe.begun(q) == 1 && r.p.now() > 3_0000_000);
    r.p.regs.writes();
    r.xe.reset().unwrap();
    let all: Vec<(u32, u32)> = r.p.regs.writes().into_iter().filter(|w| !is_global(w)).collect();
    // First the driver's own job is tried.
    assert_eq!(all[16], (0x2550, 1));
    // Then faults are asked for: before the reset, and after it.
    let asked = [(0x19_0010, 0), (0x19_0010, 1 << 31)];
    assert_eq!(all[17..19], asked);
    let rest = &all[19..];
    assert_eq!(rest[..5], [(0x209C, 0x0100_0100), (0x229C, 0x0400_0400), (0x20D0, 0x0001_0001), (0x941C, 0b010), (0x20D0, 0x0001_0000)]);
    let lost = after_a_reset();
    let set = &rest[5..5 + 14];
    assert_eq!(set.iter().map(|w| w.0).collect::<Vec<_>>(), lost[..14].iter().map(|w| w.0).collect::<Vec<_>>());
    let rest = &rest[5 + lost.len() + 98..];
    assert_eq!(rest[..8], engine(0x2000, rest[1].1));
    assert_eq!(rest[8..10], [(0xCED8, 1), (0xCEEC, 1)]);
    assert_eq!(rest[10..12], asked);
    assert!(all.iter().all(|w| w.0 < 0x2_0000 || w.0 > 0x2_FFFF));
    assert_eq!(r.ends(1), [(q, 1, Err(XeFault::Hung))]);
    assert_eq!(r.resets(), [2, 1]);
}

// ------------------------------------------------- what becomes of jobs ----

/// More jobs than the ring has places, on both engines, with some of nothing.
#[test]
fn jobs_in_order() {
    let r = Rig::new();
    let mut d = r.device();
    let queues = [r.queue(&d, false), r.queue(&d, true)];
    let mut words = Vec::new();
    let jobs = PLACES * 3 + 5;
    for serial in 1..=jobs {
        for q in queues {
            r.until("room", |r| r.xe.room(q) > 0);
            if serial % 5 == 0 {
                r.xe.submit(q, serial, 0, 0).unwrap();
            } else {
                words.push(r.submit(&mut d, q, serial, Batch::Count, 0));
            }
        }
    }
    let all = r.ends(2 * jobs as usize);
    for q in queues {
        let of: Vec<(u64, How)> = all.iter().filter(|e| e.0 == q).map(|e| (e.1, e.2)).collect();
        assert_eq!(of, (1..=jobs).map(|s| (s, Ok(()))).collect::<Vec<_>>());
        assert_eq!(r.xe.begun(q), jobs);
    }
    // (Batches' places are used again: the last 256 are to be seen.)
    assert!(words[words.len() - 100..].iter().all(|w| Frames::read(&*r.p, *w) == 1));
    assert_eq!(r.resets(), [1, 1]);
    assert!(r.xe.busy().iter().all(|b| *b > 0));
}

#[test]
fn what_submit_refuses() {
    let r = Rig::new();
    let d = r.device();
    let q = r.queue(&d, true);
    assert!(matches!(r.xe.submit(q, 1, CODE + 4, 16), Err(Error::Invalid(_))));
    assert_eq!(r.xe.submit(77, 1, CODE, 16), Err(Error::Lost));
    for s in 1..=crate::engine::ROOM as u64 {
        r.xe.submit(q, s, 0, 0).unwrap();
    }
    assert_eq!(r.xe.room(q), 0);
    assert!(matches!(r.xe.submit(q, 99, 0, 0), Err(Error::Invalid(_))));
}

/// A queue of high priority goes before what runs, which then goes on.
#[test]
fn a_high_queue_goes_first() {
    let r = Rig::new();
    let (mut a, mut b) = (r.device(), r.device());
    let slow = r.queue(&a, false);
    let quick = r.xe.queue(b.space, false, true).unwrap();
    r.submit(&mut a, slow, 1, Batch::Long, 5000);
    r.until("it runs", |r| r.xe.begun(slow) == 1);
    r.submit(&mut b, quick, 1, Batch::Count, 0);
    assert_eq!(r.ends(2), [(quick, 1, Ok(())), (slow, 1, Ok(()))]);
}

/// A job that waits for memory lets others by, and goes on when it is there.
#[test]
fn a_job_that_waits() {
    let r = Rig::new();
    let (mut a, mut b) = (r.device(), r.device());
    let (waits, goes) = (r.queue(&a, true), r.queue(&b, true));
    let word = r.submit(&mut a, waits, 1, Batch::Wait, 0);
    r.submit(&mut a, waits, 2, Batch::Count, 0);
    for s in 1..=20 {
        r.submit(&mut b, goes, s, Batch::Count, 0);
        assert_eq!(r.ends(1), [(goes, s, Ok(()))]);
    }
    assert!(r.xe.again().is_some() || r.xe.begun(waits) == 1);
    Frames::write(&*r.p, word, 1);
    assert_eq!(r.ends(2), [(waits, 1, Ok(())), (waits, 2, Ok(()))]);
    assert_eq!(r.resets(), [1, 1]);
}

/// A fault ends its job at once, with the address; everything else, the same
/// queue's next job too, runs after the reset.
#[test]
fn a_fault() {
    for copy in [false, true] {
        let r = Rig::new();
        let (mut a, mut b) = (r.device(), r.device());
        let (bad, good) = (r.queue(&a, copy), r.queue(&b, copy));
        r.submit(&mut a, bad, 7, Batch::Fault, 0x7654_3210_F000);
        r.submit(&mut a, bad, 8, Batch::Count, 0);
        r.submit(&mut b, good, 1, Batch::Count, 0);
        assert_eq!(r.ends(1), [(bad, 7, Err(XeFault::Page(0x7654_3210_F000)))]);
        for _ in 0..100 {
            r.step();
        }
        assert!(r.ended.lock().unwrap().is_empty());
        r.xe.reset().unwrap();
        let mut all = r.ends(2);
        all.sort_unstable_by_key(|e| e.0);
        assert_eq!(all, [(bad, 8, Ok(())), (good, 1, Ok(()))]);
        assert_eq!(r.resets(), if copy { [1, 2] } else { [2, 1] });
    }
}

/// An engine that no longer starts does not want to be looked at again, though
/// a job of its waits.
#[test]
fn a_job_that_waits_on_a_dead_engine() {
    let r = Rig::new();
    let mut d = r.device();
    let waits = r.queue(&d, true);
    r.submit(&mut d, waits, 1, Batch::Wait, 0);
    r.until("the engine is idle and waits", |r| r.xe.again().is_some());
    *r.p.broken.lock().unwrap() = Some(COPY);
    assert_eq!(r.xe.reset(), Err(Error::Lost));
    for _ in 0..100 {
        r.step();
    }
    assert_eq!(r.xe.again(), None);
}

/// A fault while a reset is waited for, told in time or not at all, is its
/// own queue's, not the one's whose job has begun too.
#[test]
fn a_fault_during_a_reset() {
    for (copy, told) in [(false, false), (false, true), (true, false), (true, true)] {
        let r = Rig::new();
        let (mut a, mut b) = (r.device(), r.device());
        let (good, bad) = (r.queue(&a, copy), r.queue(&b, copy));
        let word = r.submit(&mut a, good, 1, Batch::Wait, 0);
        r.until("it has begun", |r| r.xe.begun(good) == 1);
        r.submit(&mut b, bad, 1, Batch::Fault, 0x7654_3210_F000);
        while !r.p.has_faulted() {
            r.p.step();
        }
        let ticket = r.xe.ask_reset();
        if told {
            assert!(r.xe.interrupt());
        }
        while r.xe.settled(&ticket).is_none() {
            r.p.step();
        }
        assert_eq!(r.ends(1), [(bad, 1, Err(XeFault::Page(0x7654_3210_F000)))]);
        Frames::write(&*r.p, word, 1);
        assert_eq!(r.ends(1), [(good, 1, Ok(()))]);
        assert_eq!(r.resets(), [2, 2], "nothing was known to stand still, so all of it");
    }
}

/// A job that lets nobody by has the kernel's two seconds, also while another
/// queue ends or loses pages.
#[test]
fn a_long_job_while_others_end() {
    for unbind in [false, true] {
        let r = Rig::new();
        let (mut a, mut b) = (r.device(), r.device());
        let (long, other) = (r.queue(&a, false), r.queue(&b, false));
        let spare = CODE + (1 << 20);
        r.xe.bind(b.space, spare, &[b.page], 1).unwrap();
        r.submit(&mut b, other, 1, Batch::Count, 0);
        r.ends(1);
        r.submit(&mut a, long, 1, Batch::Hang, 0);
        r.until("it has begun", |r| r.xe.begun(long) == 1);
        r.submit(&mut b, other, 2, Batch::Count, 0);
        let since = r.p.now();
        let ticket = if unbind { r.xe.ask_unbind(b.space, spare, 1) } else { r.xe.ask_kill(other) };
        while r.p.now() - since < 2_2000_000 {
            assert!(r.xe.settled(&ticket).is_none());
            r.step();
        }
        assert!(r.ended.lock().unwrap().is_empty());
        r.until("both", |r| r.xe.settled(&ticket).is_some());
        assert!(r.p.now() - since < 2_6000_000);
        assert_eq!(r.ends(2)[0], (long, 1, Err(XeFault::Hung)));
    }
}

/// A queue without jobs ends at once, whatever the engine is in; its pages
/// and its space's come back once the engine has left it.
#[test]
fn an_idle_queue_ends_at_once() {
    let r = Rig::new();
    let mut a = r.device();
    let long = r.queue(&a, false);
    let taken = r.p.memory.taken();
    let space = r.xe.space().unwrap();
    let idle = r.xe.queue(space, false, false).unwrap();
    r.xe.submit(idle, 1, 0, 0).unwrap();
    r.ends(1);
    r.submit(&mut a, long, 1, Batch::Hang, 0);
    r.until("it has begun", |r| r.xe.begun(long) == 1);
    let ticket = r.xe.ask_kill(idle);
    assert_eq!(r.xe.settled(&ticket), Some(Ok(())));
    assert_eq!(r.xe.submit(idle, 2, 0, 0), Err(Error::Lost));
    r.xe.free_space(space);
    r.step();
    assert!(r.p.memory.taken() > taken, "the engine may still save the context");
    assert!(r.ended.lock().unwrap().is_empty());
    r.xe.reset().unwrap();
    assert_eq!(r.ends(1), [(long, 1, Err(XeFault::Hung))]);
    assert_eq!(r.p.memory.taken(), taken);
}

/// Of the jobs that wait, the reset takes the one that has run the longest.
#[test]
fn a_reset_for_one_that_waits() {
    let r = Rig::new();
    let (mut a, mut b) = (r.device(), r.device());
    let (guilty, other) = (r.queue(&a, false), r.queue(&b, false));
    r.submit(&mut a, guilty, 1, Batch::Wait, 0);
    r.until("a second and a half", |r| r.xe.begun(guilty) == 1 && r.p.now() > 1_6000_000);
    let left = r.submit(&mut b, other, 1, Batch::Long, 1000);
    r.until("the other one runs", |r| Frames::read(&*r.p, left) < 1000);
    assert_eq!(r.xe.begun(other), 0, "it counts as behind the one that waits");
    r.xe.reset().unwrap();
    // The other one was interrupted and saved first: it goes on.
    assert_eq!(r.ends(2), [(guilty, 1, Err(XeFault::Hung)), (other, 1, Ok(()))]);
}

/// A queue killed wherever its job is; others lose nothing, and no page
/// stays.
#[test]
fn killed_in_each_state() {
    for copy in [false, true] {
        for (what, steps) in [(Batch::Count, 0), (Batch::Count, 40), (Batch::Hang, 40), (Batch::Wait, 40), (Batch::Long, 40), (Batch::Fault, 40), (Batch::Fault, 1)] {
            let r = Rig::new();
            let mut b = r.device();
            let good = r.queue(&b, copy);
            r.submit(&mut b, good, 1, Batch::Count, 0);
            r.ends(1);
            let taken = r.p.memory.taken();
            let mut a = r.device();
            let bad = r.queue(&a, copy);
            r.submit(&mut a, bad, 1, what, if what == Batch::Long { 100_000 } else { 0 });
            r.submit(&mut a, bad, 2, Batch::Count, 0);
            for _ in 0..steps {
                r.step();
            }
            r.submit(&mut b, good, 2, Batch::Long, 30);
            let before = r.p.now();
            r.xe.kill(bad);
            assert!(r.p.now() - before < 30 * 10_000 * 10, "{what:?}: too long");
            assert_eq!(r.xe.submit(bad, 3, 0, 0), Err(Error::Lost));
            r.xe.unbind(a.space, CODE, 1);
            r.xe.free_space(a.space);
            r.p.give(a.page);
            assert_eq!(r.p.memory.taken(), taken, "{what:?}");
            let all = r.ends(3);
            assert!(all.contains(&(good, 2, Ok(()))), "{what:?}: {all:?}");
            let of: Vec<u64> = all.iter().filter(|e| e.0 == bad).map(|e| e.1).collect();
            assert_eq!(of, [1, 2], "{what:?}");
        }
    }
}

/// Once `unbind` is back no engine is in a job of that space: each was
/// interrupted, or started again.
#[test]
fn memory_taken_away_under_a_job() {
    let r = Rig::new();
    let mut a = r.device();
    let (long, hangs) = (r.queue(&a, false), r.queue(&a, true));
    r.submit(&mut a, long, 1, Batch::Long, 1_000_000);
    r.submit(&mut a, hangs, 1, Batch::Hang, 0);
    r.until("both run", |r| r.xe.begun(long) == 1 && r.xe.begun(hangs) == 1);
    r.xe.unbind(a.space, 0x5000_0000, 16);
    assert_eq!(r.ends(1), [(hangs, 1, Err(XeFault::Hung))]);
    assert_eq!(r.resets(), [1, 2]);
    r.xe.kill(long);
    r.xe.kill(hangs);
}

/// An engine that never starts again: every call still returns, and what it
/// may write to is kept.
#[test]
fn an_engine_for_good() {
    let r = Rig::new();
    let mut a = r.device();
    let q = r.queue(&a, false);
    r.submit(&mut a, q, 1, Batch::Hang, 0);
    r.until("it runs", |r| r.xe.begun(q) == 1);
    *r.p.broken.lock().unwrap() = Some(RENDER);
    assert_eq!(r.xe.reset(), Err(Error::Lost));
    assert_eq!(r.xe.submit(q, 2, 0, 0), Err(Error::Lost));
    let taken = r.p.memory.taken();
    r.xe.unbind(a.space, CODE, 1);
    r.xe.kill(q);
    r.xe.free_space(a.space);
    assert_eq!(r.p.memory.taken(), taken);
}

/// With little memory each call fails or works, and nothing is lost.
#[test]
fn short_of_memory() {
    for room in 0..80 {
        let p = Player::new();
        p.memory.room(room);
        let Ok(xe) = start(&p) else {
            assert_eq!(p.memory.taken(), 0, "room {room}");
            continue;
        };
        let taken = p.memory.taken();
        if let Ok(space) = xe.space() {
            for copy in [true, false] {
                if let Ok(q) = xe.queue(space, copy, false) {
                    xe.kill(q);
                }
            }
            xe.free_space(space);
        }
        assert_eq!(p.memory.taken(), taken, "room {room}");
    }
}

/// Seeded numbers (xorshift).
struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % n
    }
}

/// A thousand resets at random moments, among jobs that end, wait, hang and
/// fault: each job ends once, in its queue's order, and one that had not
/// begun is not lost.
#[test]
fn a_thousand_resets_on_the_player() {
    std::thread::scope(|s| {
        for seed in 1..=8 {
            s.spawn(move || resets_at_random(0x0DDB_1A5E_5BAD_5EED ^ seed, 125));
        }
    });
}

fn resets_at_random(seed: u64, times: u32) {
    let r = Rig::new();
    let mut random = Random(seed);
    let mut devices: Vec<Device> = (0..6).map(|_| r.device()).collect();
    let queues: Vec<(usize, u32)> = (0..12).map(|i| (i % 6, r.queue(&devices[i % 6], i % 4 < 2))).collect();
    let mut given: BTreeMap<u32, u64> = BTreeMap::new();
    let mut told: BTreeMap<u32, u64> = BTreeMap::new();
    let mut resets = 0;
    let lost = std::cell::Cell::new(0);
    let mut check = |ends: Vec<(u32, u64, How)>, begun: &BTreeMap<u32, u64>| {
        for (q, serial, how) in ends {
            let last = told.entry(q).or_default();
            assert_eq!(serial, *last + 1, "queue {q}");
            *last = serial;
            if how.is_err() {
                assert!(serial <= begun[&q], "job {serial} of queue {q} had not begun: {how:?}");
                lost.set(lost.get() + 1);
            }
        }
    };
    while resets < times {
        for _ in 0..random.below(6) {
            let (d, q) = queues[random.below(12) as usize];
            if r.xe.room(q) == 0 {
                continue;
            }
            let serial = given.entry(q).or_default();
            *serial += 1;
            let kinds = if random.below(8) == 0 { 6 } else { 4 };
            let what = [Batch::Count, Batch::Count, Batch::Count, Batch::Long, Batch::Hang, Batch::Fault][random.below(kinds) as usize];
            r.submit(&mut devices[d], q, *serial, what, if what == Batch::Long { random.below(60) } else { 0 });
        }
        for _ in 0..random.below(40) {
            r.step();
        }
        if random.below(4) == 0 {
            r.xe.reset().unwrap();
            resets += 1;
        }
        let begun = queues.iter().map(|&(_, q)| (q, r.xe.begun(q))).collect();
        check(core::mem::take(&mut *r.ended.lock().unwrap()), &begun);
    }
    assert!(lost.get() > 0, "{} jobs lost", lost.get());
    // Everything ends when nothing is reset but what stands still.
    for _ in 0..1000 {
        let begun = queues.iter().map(|&(_, q)| (q, r.xe.begun(q))).collect();
        check(core::mem::take(&mut *r.ended.lock().unwrap()), &begun);
        if queues.iter().all(|&(_, q)| r.xe.room(q) == crate::engine::ROOM) {
            return;
        }
        for _ in 0..2000 {
            r.step();
        }
        r.xe.reset().unwrap();
    }
    panic!("jobs are left");
}
