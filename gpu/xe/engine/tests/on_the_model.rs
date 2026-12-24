//! The driver on the model of the chip (`gpu/xe/model`), which others wrote
//! from the same manuals without reading the driver: the checks
//! `20-writes-allowed-and-awake` and `20-a-thousand-resets`.

use opos_xe::{Frames, GlobalTable, Mmio, Xe, XeFault};
use opos_xe_model::Model;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

const ROCKET_LAKE: u32 = 0x4C8A;
/// Where every device's commands and data lie.
const CODE: u64 = 0x12_3400_0000;
const DATA: u64 = 0x40_0000_0000;
const NOWHERE: u64 = 0x7654_3210_F000;
const PAGE: u64 = 4096;

// -------------------------------------------------------------- the world --

/// Memory without a chip, and a clock.
#[derive(Default)]
struct Memory {
    pages: Mutex<HashMap<u64, Box<[u64; 512]>>>,
    free: Mutex<(u64, Vec<u64>)>,
    clock: Mutex<u64>,
}

impl Frames for Memory {
    fn take(&self) -> Option<u64> {
        let mut free = self.free.lock().unwrap();
        let frame = free.1.pop().unwrap_or_else(|| {
            free.0 += PAGE;
            0x1_0000_0000 + free.0
        });
        self.pages.lock().unwrap().insert(frame, Box::new([0; 512]));
        Some(frame)
    }
    fn give(&self, frame: u64) {
        assert!(self.pages.lock().unwrap().remove(&frame).is_some(), "{frame:#x} given back twice");
        self.free.lock().unwrap().1.push(frame);
    }
    fn read(&self, address: u64) -> u64 {
        let pages = self.pages.lock().unwrap();
        pages.get(&(address & !(PAGE - 1))).unwrap_or_else(|| panic!("a read of {address:#x}, which is nobody's"))[(address % PAGE / 8) as usize]
    }
    fn write(&self, address: u64, value: u64) {
        let mut pages = self.pages.lock().unwrap();
        pages.get_mut(&(address & !(PAGE - 1))).unwrap_or_else(|| panic!("a write to {address:#x}, which is nobody's"))[(address % PAGE / 8) as usize] = value;
    }
    fn flush(&self, _address: u64, _bytes: u64) {}
    fn now(&self) -> u64 {
        *self.clock.lock().unwrap()
    }
}

/// The registers, with what was written last to each, and the memory whose
/// clock sets the model going.
struct World {
    memory: Arc<Memory>,
    model: Arc<Model>,
    writes: Mutex<BTreeMap<u32, u32>>,
    wrong: Mutex<Vec<String>>,
    /// Steps since the driver last wrote a register.
    quiet: AtomicU32,
}

impl World {
    fn new() -> Arc<World> {
        let memory = Arc::new(Memory::default());
        Arc::new(World { model: Model::new(memory.clone(), ROCKET_LAKE, None), memory, writes: Mutex::default(), wrong: Mutex::default(), quiet: AtomicU32::new(0) })
    }

    fn start(self: &Arc<World>) -> Arc<Xe> {
        let xe = Xe::start(self.clone(), self.clone(), GlobalTable::over(self.clone()), ROCKET_LAKE, 4);
        xe.unwrap_or_else(|e| panic!("{e:?}: {:#x?}", self.model.breaches()))
    }

    /// Ten microseconds; a hundred, as in the kernel, where the driver has
    /// done nothing but wait for a millisecond.
    fn step(&self) {
        let time = if self.quiet.fetch_add(1, Ordering::Relaxed) < 100 { 100 } else { 1000 };
        *self.memory.clock.lock().unwrap() += time;
        self.model.step(time, &mut |_| {});
    }
}

impl Mmio for World {
    fn read(&self, reg: u32) -> u32 {
        self.model.read(reg)
    }
    fn write(&self, reg: u32, value: u32) {
        if let Err(why) = is_allowed(&*self.model, reg) {
            self.wrong.lock().unwrap().push(format!("{reg:#x} = {value:#x}: {why}"));
        }
        self.writes.lock().unwrap().insert(reg, value);
        self.quiet.store(0, Ordering::Relaxed);
        self.model.write(reg, value);
    }
}

impl Frames for World {
    fn take(&self) -> Option<u64> {
        self.memory.take()
    }
    fn give(&self, frame: u64) {
        self.memory.give(frame);
    }
    fn read(&self, address: u64) -> u64 {
        Frames::read(&*self.memory, address)
    }
    fn write(&self, address: u64, value: u64) {
        Frames::write(&*self.memory, address, value);
    }
    fn flush(&self, address: u64, bytes: u64) {
        self.memory.flush(address, bytes);
    }
    fn now(&self) -> u64 {
        self.step();
        self.memory.now()
    }
}

// ------------------------------------------------------- what is allowed --

const COMMON: u32 = 1;
const RENDER: u32 = 2;

/// Registers a driver may write, first and last, and the domains that must
/// be awake for them (volume 13, "Register Address Maps", and each
/// register's own page). Nothing of the display's, of the firmware's or of
/// power's is among them.
const ALLOWED: &[(u32, u32, u32)] = &[
    (0x2000, 0x2FFF, RENDER),
    (0x4000, 0x40FF, COMMON),
    (0x4800, 0x481F, COMMON),
    (0x6604, 0x6604, RENDER),
    (0x7000, 0x7FFF, RENDER),
    (0x941C, 0x941C, COMMON),
    (0x94D4, 0x94D4, COMMON),
    (0x9550, 0x9550, COMMON),
    (0xA188, 0xA188, 0),
    (0xA278, 0xA278, 0),
    (0xB020, 0xB13F, RENDER),
    (0xCED8, 0xCEEF, COMMON),
    (0xE18C, 0xE4F4, RENDER),
    (0x2_2000, 0x2_2FFF, COMMON),
    (0x10_1008, 0x10_1008, 0),
    (0x19_0010, 0x19_00A0, 0),
    (0x80_0000, 0xFF_FFFF, 0),
];

fn is_allowed(chip: &dyn Mmio, reg: u32) -> Result<(), &'static str> {
    let needs = ALLOWED.iter().find(|a| (a.0..=a.1).contains(&reg)).ok_or("not a driver's to write")?.2;
    for (domain, acknowledged) in [(COMMON, 0x13_0044), (RENDER, 0xD84)] {
        if needs & domain != 0 && chip.read(acknowledged) & 1 == 0 {
            return Err("its domain sleeps");
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ jobs --

#[derive(Clone, Copy, PartialEq, Debug)]
enum Batch {
    /// Writes its number.
    Write,
    /// The same, after this many times.
    Long(u32),
    Hang,
    Fault,
}

/// The commands' numbers and fields: volume 2a, as in the kernel's tests
/// (`kernel/src/tests/xe.rs`).
fn commands(what: Batch, here: u64, to: u64, value: u32) -> Vec<u32> {
    let write = |to: u64| [0x2F << 23 | 1 << 19 | 1 << 18 | 1 << 17 | 0x24 << 8 | 9, to as u32, (to >> 32) as u32, value, 0, 0, 0, 0, 0, 0, 0];
    let mut p = match what {
        Batch::Write => write(to).to_vec(),
        Batch::Long(times) => (0..=times).flat_map(|_| write(to)).collect(),
        Batch::Hang => vec![0x31 << 23 | 1 << 8 | 1, here as u32, (here >> 32) as u32],
        Batch::Fault => write(NOWHERE).to_vec(),
    };
    p.push(0x0A << 23);
    if p.len() % 2 != 0 {
        p.push(0);
    }
    p
}

/// Words of commands for one job; a device has room for more than its queues
/// take.
const SLOT: u64 = 256 * 4;
const SLOTS: u64 = 64;

struct Device {
    space: u32,
    code: Vec<u64>,
    data: u64,
    jobs: u64,
}

struct Rig {
    world: Arc<World>,
    xe: Arc<Xe>,
    ended: Mutex<Vec<(u32, u64, Result<(), XeFault>)>>,
}

impl Rig {
    fn new() -> Rig {
        let world = World::new();
        let xe = world.start();
        Rig { world, xe, ended: Mutex::default() }
    }

    fn device(&self) -> Device {
        let space = self.xe.space().unwrap();
        let code: Vec<u64> = (0..SLOT * SLOTS / PAGE).map(|_| self.world.take().unwrap()).collect();
        let data = self.world.take().unwrap();
        self.xe.bind(space, CODE, &code, 0).unwrap();
        self.xe.bind(space, DATA, &[data], 1).unwrap();
        Device { space, code, data, jobs: 0 }
    }

    /// `value` is what it leaves in the word `cell`.
    fn submit(&self, d: &mut Device, queue: u32, serial: u64, what: Batch, cell: u64) {
        let at = d.jobs % SLOTS * SLOT;
        d.jobs += 1;
        let p = commands(what, CODE + at, DATA + cell * 8, serial as u32);
        assert!(p.len() as u64 * 4 <= SLOT);
        for (i, w) in p.chunks(2).enumerate() {
            let to = at + i as u64 * 8;
            Frames::write(&*self.world, d.code[(to / PAGE) as usize] + to % PAGE, u64::from(w[1]) << 32 | u64::from(w[0]));
        }
        self.xe.submit(queue, serial, CODE + at, p.len() as u64 * 4).unwrap();
    }

    /// No rule of the manual was broken, but by the jobs that fault.
    fn no_breach(&self) {
        let all: Vec<_> = self.world.model.breaches().into_iter().filter(|b| b.address != NOWHERE).collect();
        assert!(all.is_empty(), "{all:#x?}");
    }

    fn step(&self) {
        self.world.step();
        if self.world.model.irq() {
            self.xe.interrupt();
        }
        self.xe.work(&mut |queue, serial, how| self.ended.lock().unwrap().push((queue, serial, how)));
    }

    fn ends(&self, n: usize) -> Vec<(u32, u64, Result<(), XeFault>)> {
        for _ in 0..1_000_000 {
            if self.ended.lock().unwrap().len() >= n {
                return std::mem::take(&mut *self.ended.lock().unwrap());
            }
            self.step();
        }
        panic!("{n} jobs did not end in ten seconds of the model's time");
    }
}

// ---------------------------------------------------------------- checks --

/// 20-writes-allowed-and-awake: a start, jobs, a fault, a hang, a reset and
/// a queue's end write only what a driver may, in domains that are awake; and
/// what lasts was taken.
#[test]
#[ignore = "waits: 2, 19, 20"]
fn every_write_is_allowed_and_awake() {
    let r = Rig::new();
    for copy in [false, true] {
        let mut d = r.device();
        let q = r.xe.queue(d.space, copy, false).unwrap();
        r.submit(&mut d, q, 1, Batch::Write, 1);
        assert_eq!(r.ends(1), [(q, 1, Ok(()))]);
        assert_eq!(Frames::read(&*r.world, d.data + 8), 1);
        r.submit(&mut d, q, 2, Batch::Fault, 0);
        // The manual tells where to read bits 47:44 of the address (vol 2c-1
        // p.906), and of no others.
        let ends = r.ends(1);
        assert!(matches!(ends[..], [(queue, 2, Err(XeFault::Page(at)))] if queue == q && at >> 44 == NOWHERE >> 44), "{ends:x?}");
        r.xe.reset().unwrap();
        r.submit(&mut d, q, 3, Batch::Hang, 0);
        for _ in 0..200_000 {
            r.step();
        }
        r.xe.reset().unwrap();
        assert_eq!(r.ends(1), [(q, 3, Err(XeFault::Hung))]);
        r.submit(&mut d, q, 4, Batch::Write, 2);
        assert_eq!(r.ends(1), [(q, 4, Ok(()))]);
        r.xe.kill(q);
        r.xe.free_space(d.space);
    }
    r.no_breach();
    let wrong = r.world.wrong.lock().unwrap();
    assert!(wrong.is_empty(), "{} writes: {:#?}", wrong.len(), &wrong[..wrong.len().min(20)]);
    // Memory kinds and the L3's shares take every bit.
    let last = r.world.writes.lock().unwrap().clone();
    let lasts = |reg: &u32| (0x4000..0x4100).contains(reg) || (0xB020..0xB0A0).contains(reg);
    let kept: Vec<(u32, u32)> = last.into_iter().filter(|(reg, _)| lasts(reg)).collect();
    assert_eq!(kept.len(), 64 + 32);
    for (reg, value) in kept {
        assert_eq!(r.world.model.read(reg), value, "{reg:#x}");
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

/// 20-a-thousand-resets, at random moments: each job ends once and in its
/// queue's order; one that ended well has written its number; one that was
/// lost had begun.
#[test]
#[ignore = "waits: 2, 19, 20"]
fn a_thousand_resets_on_the_model() {
    std::thread::scope(|s| {
        for seed in 1..=8 {
            s.spawn(move || resets_at_random(0x0DDB_1A5E_5BAD_5EED ^ seed, 125));
        }
    });
}

fn resets_at_random(seed: u64, times: u32) {
    const QUEUES: u64 = 12;
    let r = Rig::new();
    let mut random = Random(seed);
    let mut devices: Vec<Device> = (0..6).map(|_| r.device()).collect();
    let queues: Vec<(usize, u32)> = (0..QUEUES as usize).map(|i| (i % 6, r.xe.queue(devices[i % 6].space, i % 4 < 2, false).unwrap())).collect();
    let mut given = vec![0u64; queues.len()];
    let mut told = vec![0u64; queues.len()];
    let mut lost = 0;
    let mut check = |devices: &[Device]| {
        for (queue, serial, how) in std::mem::take(&mut *r.ended.lock().unwrap()) {
            let i = queues.iter().position(|q| q.1 == queue).unwrap();
            assert_eq!(serial, told[i] + 1, "queue {queue}");
            told[i] = serial;
            if how.is_ok() {
                // (A later one of the queue may have written by now.)
                let wrote = Frames::read(&*r.world, devices[queues[i].0].data + i as u64 * 8);
                assert!(wrote >= serial, "job {serial} of queue {queue} ended and left {wrote}");
            } else {
                assert!(serial <= r.xe.begun(queue), "job {serial} of queue {queue} had not begun: {how:?}");
                lost += 1;
            }
        }
        lost
    };
    let mut resets = 0;
    while resets < times {
        for _ in 0..random.below(6) {
            let i = random.below(QUEUES) as usize;
            let (d, q) = queues[i];
            if r.xe.room(q) == 0 {
                continue;
            }
            given[i] += 1;
            let what = match random.below(32) {
                0 => Batch::Hang,
                1 => Batch::Fault,
                2..10 => Batch::Long(random.below(20) as u32),
                _ => Batch::Write,
            };
            r.submit(&mut devices[d], q, given[i], what, i as u64);
        }
        for _ in 0..random.below(40) {
            r.step();
        }
        if random.below(4) == 0 {
            r.xe.reset().unwrap();
            resets += 1;
        }
        check(&devices);
        r.no_breach();
    }
    // What is left ends too, once what hangs is struck.
    for _ in 0..200 {
        let lost = check(&devices);
        if queues.iter().all(|&(_, q)| r.xe.idle() && r.xe.room(q) > 0) {
            assert!(lost > 0, "no job was lost");
            return;
        }
        for _ in 0..20_000 {
            r.step();
        }
        r.xe.reset().unwrap();
    }
    panic!("jobs are left");
}
