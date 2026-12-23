//! Calls at random, from two threads of (at a time) two such programs.
//!
//! Most are right, so that jobs run and memory moves; the others have wrong
//! numbers, handles and lengths. The programs' handles are in one table, so
//! each thread closes what the other uses. Every word a program or its jobs
//! write carries the program's number in its upper half: memory that shows
//! another's, or that is not zero when it is new, was not given back clean
//! or was reached by who should not.

use crate::nt::*;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use opos_winabi::gpu as abi;

/// Where each device has its commands, its data, and what threads other than
/// its own bind.
const CODE: u64 = 0x1000_0000;
const DATA: u64 = 0x2000_0000;
const OTHERS: u64 = 0x3000_0000;
/// Pages of data a device has bound at DATA all the time.
const PAGES: u64 = 8;
const DEVICES: usize = 4;
const OBJECTS: usize = 24;

/// Devices: the first half are thread 0's, the others thread 1's. Only
/// their owner has them run commands.
static HANDLES: [AtomicU64; DEVICES] = [const { AtomicU64::new(0) }; DEVICES];
static MEMORY: [AtomicU64; OBJECTS] = [const { AtomicU64::new(0) }; OBJECTS];
static FENCES: [AtomicU64; OBJECTS] = [const { AtomicU64::new(0) }; OBJECTS];
static CALLS: AtomicU64 = AtomicU64::new(0);
static SEED: AtomicU64 = AtomicU64::new(0);
/// Jobs with commands that ended, and faults and hangs left to make.
static JOBS: AtomicU32 = AtomicU32::new(0);
static HARM: AtomicU32 = AtomicU32::new(2);

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        (self.next() >> 16) % n
    }

    fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }

    /// What a fence may be raised to: small most of the time.
    fn value(&mut self) -> u64 {
        let bits = self.below(12);
        self.below(1 << bits)
    }

    fn of<'a, T>(&mut self, all: &'a [T]) -> &'a T {
        &all[self.below(all.len() as u64) as usize]
    }

    /// `v`, or once in a while something wrong.
    fn mostly(&mut self, v: u64) -> u64 {
        if !self.one_in(40) {
            return v;
        }
        let any = self.next();
        *self.of(&[0, 1, v + 1, v ^ PAGE, u64::MAX, u64::MAX - PAGE + 1, 1 << 47, 1 << 48, KERNEL as u64, any])
    }

    /// A handle from the table, or once in a while any number that may be
    /// one: the self-test puts the other program's among them.
    fn handle(&mut self, table: &[AtomicU64]) -> u64 {
        if self.one_in(12) { self.below(400) * 4 } else { self.of(table).load(Ordering::Relaxed) }
    }
}

/// What only one thread knows of its device.
struct Mine {
    slot: usize,
    device: Device,
    queues: [u32; 3],
    code: View,
    /// Where the next commands go, in words.
    next: usize,
    /// Of each queue: a fence, and the jobs given to it.
    fences: [(u64, u64); 3],
}

fn tag() -> u64 {
    u64::from(process_id()) << 32
}

fn clean(v: &View, what: &str, zero: bool) {
    let bad = v.words().iter().map(|w| w.load(Ordering::Relaxed)).find(|w| *w != 0 && (zero || *w >> 32 != tag() >> 32));
    check(bad.is_none(), format_args!("{what} has the word {:#x}", bad.unwrap_or(0)));
}

impl Mine {
    /// Opens a device with its commands and data bound.
    fn new(slot: usize, adapter: u32) -> Option<Mine> {
        let device = Device::new();
        let opened = device.ask::<_, abi::Adapter>(abi::OPEN, &abi::OpenAdapter { id: adapter, reserved: 0 });
        let bind = |address, pages, flags| {
            let new = device.ask::<_, abi::NewHandle>(abi::MEMORY, &abi::NewMemory { size: pages * PAGE, flags: 0, reserved: 0 }).ok()?;
            let view = View::new(new.handle).ok()?;
            clean(&view, "new memory", true);
            let s = device.tell(abi::BIND, &abi::Bind { address, size: pages * PAGE, memory: new.handle, offset: 0, flags, reserved: 0 });
            gives(s, SUCCESS, format_args!("BIND on a new device"));
            close(new.handle);
            Some(view)
        };
        let made = opened.ok().and_then(|_| Some((bind(CODE, 4, 0)?, bind(DATA, PAGES, abi::BIND_WRITE)?)));
        let Some((code, _)) = made else {
            // Shut out, or no memory left.
            close(device.0);
            return None;
        };
        let queues = [device.queue(0), device.queue(1), device.queue(2)];
        let fences = [0; 3].map(|_| (device.fence(), 0));
        // From now on the other thread may close it.
        let old = HANDLES[slot].swap(device.0, Ordering::AcqRel);
        if old != 0 {
            try_close(old);
        }
        Some(Mine { slot, device, queues, code, next: 0, fences })
    }

    /// Whether the handle is still this device's (the other thread may have
    /// closed it).
    fn is_there(&self) -> bool {
        HANDLES[self.slot].load(Ordering::Acquire) == self.device.0
    }

    /// Runs commands within what is bound, and waits for them now and then.
    fn run(&mut self, r: &mut Random) {
        let place = |r: &mut Random| DATA + r.below(PAGES * 512) * 8;
        let mut job = [[0; 4]; 6];
        let n = 1 + r.below(6) as usize;
        for c in &mut job[..n] {
            *c = if r.one_in(2) { [WRITE, place(r), tag() | r.below(1 << 32), 0] } else { [COPY, place(r), place(r), 8] };
        }
        if r.one_in(400) && HARM.try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1)).is_ok() {
            job[n - 1] = *r.of(&[[HANG, 0, 0, 0], [WRITE, OTHERS << 8, tag(), 0], [99, 0, 0, 0], [WRITE, CODE, tag(), 0]]);
        }
        // Not over commands that may still wait to run: 85 jobs fit.
        if self.next + 24 > self.code.words().len() {
            if self.device.error::<_, abi::Waited>(abi::WAIT, &wait_for_all(&self.fences, 1_000_000)) != SUCCESS {
                // They stand behind one that waits for ever: a new device.
                if self.is_there() {
                    try_close(HANDLES[self.slot].swap(0, Ordering::AcqRel));
                }
                return;
            }
            self.next = 0;
        }
        let bytes = write(self.code.words(), self.next, &job[..n]);
        let commands = (CODE + self.next as u64 * 8, bytes);
        self.next += 24;
        let q = r.below(3) as usize;
        let (fence, given) = self.fences[q];
        let s = self.device.tell(abi::SUBMIT, &submit(self.queues[q], commands, &[], &[(fence, given + 1)]));
        if s == SUCCESS {
            self.fences[q].1 += 1;
            JOBS.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// One call of any kind, on any device.
fn any_call(r: &mut Random) {
    let d = Device(r.handle(&HANDLES));
    match r.below(12) {
        0 => {
            let size = 1 + r.below(12);
            let how = abi::NewMemory { size: r.mostly(size * PAGE), flags: r.mostly(0) as u32, reserved: 0 };
            if let Ok(new) = d.ask::<_, abi::NewHandle>(abi::MEMORY, &how) {
                if let Ok(v) = View::new(new.handle) {
                    clean(&v, "new memory", true);
                    v.words().iter().step_by(7).for_each(|w| w.store(tag() | 7, Ordering::Relaxed));
                }
                put(r, &MEMORY, new.handle);
            }
        }
        1 | 2 => {
            let memory = if r.one_in(3) { 0 } else { r.handle(&MEMORY) };
            let (page, pages) = (r.below(64), 1 + r.below(12));
            let how = abi::Bind {
                address: r.mostly(OTHERS + page * PAGE),
                size: r.mostly(pages * PAGE),
                memory,
                offset: if memory == 0 { 0 } else { r.mostly(r.0 % 3 * PAGE) },
                flags: if memory == 0 { 0 } else { r.mostly(1) as u32 },
                reserved: 0,
            };
            // Only there: the devices' own pages are what their jobs use.
            if how.address >= OTHERS {
                d.tell(abi::BIND, &how);
            }
        }
        3 => {
            if let Ok(new) = d.ask::<_, abi::NewHandle>(abi::FENCE, &abi::NewFence { value: r.below(4) }) {
                put(r, &FENCES, new.handle);
            }
        }
        4 | 5 => {
            // Jobs of nothing that wait on each other, some for ever.
            let points = [0; 4].map(|_| (r.handle(&FENCES), r.value()));
            let (waits, signals) = (r.below(3) as usize, r.below(3) as usize);
            let mut how = submit(1 + r.below(4) as u32, (0, 0), &points[..waits], &points[2..2 + signals]);
            (how.waits, how.signals) = (r.mostly(waits as u64) as u32, r.mostly(signals as u64) as u32);
            how.queue = r.mostly(u64::from(how.queue)) as u32;
            d.tell(abi::SUBMIT, &how);
        }
        6 => {
            let value = r.value();
            d.tell(abi::SIGNAL, &abi::FencePoint { fence: r.handle(&FENCES), value });
        }
        7 => {
            let points = [0; 3].map(|_| (r.handle(&FENCES), r.below(8)));
            let mut how = wait_for_all(&points, r.below(2000) as i64);
            (how.all, how.count) = (r.below(2) as u32, r.mostly(3) as u32);
            d.error::<_, abi::Waited>(abi::WAIT, &how);
        }
        8 => {
            let table = if r.one_in(2) { &MEMORY } else { &FENCES };
            put(r, table, 0);
        }
        9 => {
            d.error::<_, u64>(abi::VALUE, &abi::FencePoint { fence: r.handle(&FENCES), value: 0 });
            d.error::<_, abi::DeviceState>(abi::STATE, &NOTHING);
        }
        10 => {
            d.error::<_, abi::QueueId>(abi::QUEUE, &abi::NewQueue { kind: r.mostly(2) as u32, priority: r.mostly(0) as u32 });
        }
        _ => {
            // Anything: a code, lengths, and noise.
            let mut noise = [0u8; 304];
            noise.chunks_exact_mut(8).for_each(|w| w.copy_from_slice(&(if r.one_in(2) { r.below(64) * 4 } else { r.next() }).to_le_bytes()));
            let mut out = [0u8; 1024];
            let code = abi::ADAPTERS + 4 * r.below(20) as u32;
            // Closing what waits is for the others; WAIT may not come back.
            if code != abi::WAIT && code != abi::BIND {
                let (inp, answer) = (r.below(300) as usize, r.below(700) as usize);
                d.bytes(code, &noise[..inp], &mut out[..answer]);
            }
        }
    }
}

/// Puts a handle into the table and closes the one that was there.
fn put(r: &mut Random, table: &[AtomicU64], handle: u64) {
    let old = r.of(table).swap(handle, Ordering::AcqRel);
    if old != 0 {
        try_close(old);
    }
}

extern "system" fn caller(which: usize) -> u32 {
    let d = Device::new();
    let engine = d.adapters().iter().find(|a| a.kind == abi::KIND_TEST).map_or(0, |a| a.id);
    close(d.0);
    let mut r = Random(SEED.load(Ordering::Relaxed).wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(which as u64 * 77 + 1) | 1);
    let mut mine: [Option<Mine>; DEVICES / 2] = [const { None }; DEVICES / 2];
    for call in 0..CALLS.load(Ordering::Relaxed) {
        let i = r.below(mine.len() as u64) as usize;
        let there = mine[i].as_ref().is_some_and(|m| m.is_there() && m.device.ask::<_, abi::DeviceState>(abi::STATE, &NOTHING).is_ok_and(|s| s.state == abi::DEVICE_WELL));
        if !there && r.one_in(20) || call < 2 {
            if let Some(old) = mine[i].take() {
                old.fences.iter().for_each(|f| close(f.0));
            }
            mine[i] = Mine::new(which * mine.len() + i, engine);
        }
        match &mut mine[i] {
            Some(m) if there && r.one_in(2) => m.run(&mut r),
            _ => any_call(&mut r),
        }
        // A device goes, whoever uses it.
        if r.one_in(600) {
            put(&mut r, &HANDLES, 0);
        }
    }
    0
}

pub fn run(seed: u64, calls: u64) {
    SEED.store(seed, Ordering::Relaxed);
    CALLS.store(calls, Ordering::Relaxed);
    let threads = [thread(caller, 0), thread(caller, 1)];
    for t in threads {
        check(wait_for(t, 40_000), format_args!("a thread did not end"));
    }
    for m in &MEMORY {
        if let Ok(v) = View::new(m.load(Ordering::Relaxed)) {
            clean(&v, "the program's memory", false);
        }
    }
    let jobs = JOBS.load(Ordering::Relaxed);
    check(jobs > 50, format_args!("only {jobs} jobs with commands"));
    // Everything else is left for the program's end.
}
