//! Which contexts the engines run, and what becomes of jobs.
//!
//! **Lists.** Each engine gets a list of up to eight contexts with jobs left:
//! those of high priority first, then the one that waits longest. A new list
//! interrupts what runs, between draws or groups of threads; a context that
//! is first in both goes on and only learns that there is more. An engine
//! leaves a context whose jobs have ended, or that waits for a value in
//! memory, for the next one, and at the end stands idle: with jobs left, it
//! is given its list again. (An unsuccessful wait changes contexts, vol 2a
//! p.1041, to the list's next, vol 2c-1 p.262; after the last the engine is
//! idle, and only a new load brings a context back, vol 8 p.3. It then takes
//! up its wait again, from what was saved.)
//!
//! **Ends.** A job writes its number when it has begun and when it has ended;
//! nothing else is believed.
//!
//! **The driver's own context** goes before all others. A job of nothing in
//! it does what taking memory or a queue away needs: once it has ended, every
//! other context is saved in memory, and the engine has written its caches
//! back and forgotten all addresses. An engine that does not get there in
//! time is started again ([`Units::restart`]); the job it was in is lost.

use crate::chip::{Chip, Engine};
use crate::commands::{self, Job};
use crate::context::{Context, PLACES, Saved};
use crate::regs::*;
use crate::space::Space;
use crate::table::GlobalTable;
use crate::XeFault;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::Error;

/// Jobs a queue takes.
pub const ROOM: usize = 16;
const _: () = assert!(ROOM < PLACES as usize - 1);

/// Units of `Frames::now` in a millisecond.
const MS: u64 = 10_000;
/// How long a draw or a group of threads may keep the driver's own job
/// waiting, and how long one of a queue that is being ended.
const PATIENCE: u64 = 500 * MS;
const PATIENCE_ENDED: u64 = 20 * MS;
/// What the job that the engine is in may take in all, if others wait for its
/// end: few commands let the engine be taken from it (vol 8 p.11). The kernel
/// gives a job up after two seconds, and is to be the first.
const GIVEN_UP: u64 = 2500 * MS;
/// A job that has run this long is the one a reset is for.
const LONG: u64 = 1000 * MS;
/// An idle engine whose contexts all wait is given them again after this.
const AGAIN: u64 = MS;
/// How long an engine takes to leave its last context, in microseconds.
const LEAVE_US: u64 = 10_000;

/// The numbers a context may have (vol 2d p.276); the last is the hardware's.
const NUMBERS: u32 = 0x7FF;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Rank {
    Driver,
    High,
    Normal,
}

struct Pending {
    /// The kernel's number, and ours: its place in the ring, from 1.
    serial: u64,
    number: u64,
    since: u64,
    /// When it was first seen to have begun.
    begun: Option<u64>,
}

struct Queue {
    unit: usize,
    rank: Rank,
    space: u32,
    top: u64,
    context: Context,
    number: u32,
    jobs: VecDeque<Pending>,
    /// Places of the ring filled so far.
    places: u64,
    /// The serials of the last job begun, and of the last that is over.
    begun: u64,
    over: u64,
    /// No engine runs it any more; the jobs it has end as killed.
    closed: bool,
    /// An engine may know its image.
    loaded: bool,
    /// Closed with no job left: forgotten once the engine has run this job of
    /// the driver's, or was reset since (the number of resets before).
    leaving: Option<(u64, u32)>,
}

impl Queue {
    fn oldest(&self) -> u64 {
        self.jobs.front().map_or(u64::MAX, |j| j.since)
    }

    fn descriptor(&self) -> (u32, u32) {
        // There, own addresses with 48 bits; on the render engine a priority
        // for its threads (vol 2d p.276, 277).
        let priority = if self.unit == 1 { 0 } else if self.rank == Rank::Normal { 1 } else { 2 };
        (self.context.address() | priority << 9 | 1 << 8 | 3 << 3 | 1, self.name())
    }

    /// As the engine reports it: its class (vol 13 p.52), and its number.
    fn name(&self) -> u32 {
        [0, 3][self.unit] << 29 | self.number << 5
    }
}

/// An engine that stands still by itself: whether it answers, and in whose
/// job. That job has ended already.
#[derive(Clone, Copy)]
struct Stopped {
    catastrophe: bool,
    queue: Option<u32>,
}

struct Unit {
    engine: Engine,
    own: u32,
    /// What its contexts begin with, once it has run one.
    saved: Option<Saved>,
    /// What it was given last.
    list: Vec<u32>,
    stopped: Option<Stopped>,
    /// Only the driver's own context runs: a reset is coming.
    drained: bool,
    /// Counts the resets.
    restarts: u32,
    /// It no longer starts.
    dead: bool,
    busy: u64,
    busy_since: Option<u64>,
    /// When to give an engine whose contexts wait its list again.
    again: Option<u64>,
}

/// What was asked for, until it is done.
#[derive(Clone, Copy, Debug)]
pub struct Ticket {
    what: What,
    /// By engine: the number of the driver's own job, the resets there had
    /// been, when to stop waiting.
    waits: [Option<(u64, u32, u64)>; 2],
}

#[derive(Clone, Copy, Debug)]
enum What {
    Kill(u32),
    Unbind,
    Reset,
    Probe,
}

pub struct Units {
    chip: Arc<Chip>,
    /// The engines report to it; nobody reads it.
    page: u64,
    table: Arc<GlobalTable>,
    pub spaces: BTreeMap<u32, Space>,
    queues: BTreeMap<u32, Queue>,
    units: [Unit; 2],
    /// What the ring sets before each batch on the render engine.
    registers: Vec<(u32, u32)>,
    /// The last number given to a space or a queue, and to a context.
    last: u32,
    last_number: u32,
    ended: Vec<(u32, u64, Result<(), XeFault>)>,
    /// Spaces given back that a queue which is leaving still has.
    freed: Vec<u32>,
}

impl Units {
    /// Over engines that were reset just now.
    pub fn new(chip: Arc<Chip>, table: Arc<GlobalTable>) -> Result<Units, Error> {
        let page = chip.frames.take().ok_or(Error::NoMemory)?;
        let reports = table.map(&[page, page], false).inspect_err(|_| chip.frames.give(page))?;
        let unit = |base, reports| Unit {
            engine: Engine { base, reports },
            own: 0,
            saved: None,
            list: Vec::new(),
            stopped: None,
            drained: false,
            restarts: 0,
            dead: false,
            busy: 0,
            busy_since: None,
            again: None,
        };
        let units = [unit(RENDER, reports), unit(COPY, reports + 4096)];
        let registers = commands::registers(&*chip.mmio);
        let mut u = Units { chip, page, table, spaces: BTreeMap::new(), queues: BTreeMap::new(), units, registers, last: 0, last_number: 0, ended: Vec::new(), freed: Vec::new() };
        for unit in &u.units {
            u.chip.set_up_engine(&unit.engine);
        }
        let space = u.space()?;
        for i in 0..u.units.len() {
            u.units[i].own = u.queue(space, i, Rank::Driver)?;
        }
        Ok(u)
    }

    /// Keeps what the engines saved of their first contexts, the driver's own,
    /// once these have run a job of nothing.
    pub fn learn(&mut self) -> Result<(), Error> {
        for i in 0..self.units.len() {
            let u = &mut self.units[i];
            if !self.chip.until(u.engine.base + LIST_STATUS, LEAVE_US, |v| v & (LIST_ACTIVE | LIST_LEFT) == 0) {
                return Err(Error::Lost);
            }
            u.saved = self.queues.get(&u.own).map(|q| q.context.saved());
            let own = u.own;
            self.renew(own);
        }
        Ok(())
    }

    fn next(&mut self) -> u32 {
        self.last += 1;
        self.last
    }

    /// Its queues were killed.
    pub fn free_space(&mut self, space: u32) {
        if self.queues.values().any(|q| q.space == space) {
            self.freed.push(space);
            return;
        }
        let gone = self.spaces.remove(&space);
        if self.units.iter().any(|u| u.dead) {
            // Whether an engine still reads its tables nobody can say.
            core::mem::forget(gone);
        }
    }

    pub fn space(&mut self) -> Result<u32, Error> {
        let space = Space::new(self.chip.frames.clone())?;
        let id = self.next();
        self.spaces.insert(id, space);
        Ok(id)
    }

    /// A queue on the render engine (0) or the copy engine (1).
    pub fn queue(&mut self, space: u32, unit: usize, rank: Rank) -> Result<u32, Error> {
        let top = self.spaces.get(&space).ok_or(Error::Invalid("no such space"))?.top();
        let mut numbers = (1..=NUMBERS).map(|n| (self.last_number + n) % NUMBERS);
        let number = numbers.find(|n| !self.queues.values().any(|q| q.number == *n)).ok_or(Error::NoMemory)?;
        let base = self.units[unit].engine.base;
        let context = Context::new(&self.chip, &self.table, base, top, self.units[unit].saved.as_ref())?;
        let id = self.next();
        let queue = Queue { unit, rank, space, top, context, number, jobs: VecDeque::with_capacity(ROOM), places: 0, begun: 0, over: 0, closed: false, loaded: false, leaving: None };
        self.queues.insert(id, queue);
        self.last_number = number;
        Ok(id)
    }

    pub fn room(&self, queue: u32) -> usize {
        self.queues.get(&queue).map_or(0, |q| ROOM - q.jobs.len())
    }

    pub fn submit(&mut self, queue: u32, serial: u64, commands: u64, length: u64) -> Result<(), Error> {
        let q = self.queues.get(&queue).filter(|q| !q.closed).ok_or(Error::Lost)?;
        if self.units[q.unit].dead {
            return Err(Error::Lost);
        }
        if q.jobs.len() >= ROOM {
            return Err(Error::Invalid("a full queue"));
        }
        if commands % 8 != 0 {
            return Err(Error::Invalid("commands that do not lie on eight bytes"));
        }
        if length > 0 {
            // The engine reads up to 512 bytes ahead.
            let ahead = commands.saturating_add(length - 1).saturating_add(512) & !4095;
            if ahead != commands.saturating_add(length - 1) & !4095 {
                self.spaces.get_mut(&q.space).ok_or(Error::Lost)?.pad(ahead)?;
            }
        }
        self.push(queue, serial, (length > 0).then_some(commands));
        Ok(())
    }

    /// Writes a job into its queue's ring and has the engine look.
    fn push(&mut self, queue: u32, serial: u64, batch: Option<u64>) {
        let now = self.chip.frames.now();
        let Some(q) = self.queues.get_mut(&queue) else { return };
        let number = q.places + 1;
        let job = Job { begun: q.context.begun_address(), ended: q.context.ended_address(), number, batch };
        q.context.put(q.places, &if q.unit == 0 { job.render(&self.registers) } else { job.copy() });
        q.places += 1;
        q.jobs.push_back(Pending { serial, number, since: now, begun: None });
        q.context.set_tail(q.places);
        let unit = q.unit;
        self.load(unit);
    }

    /// Gives the engine its list.
    fn load(&mut self, unit: usize) {
        let u = &mut self.units[unit];
        if u.dead || u.stopped.is_some() {
            return;
        }
        let mut list: Vec<(Rank, u64, u32)> = Vec::new();
        for (id, q) in &self.queues {
            if q.unit == unit && !q.closed && !q.jobs.is_empty() && (!u.drained || q.rank == Rank::Driver) {
                list.push((q.rank, q.oldest(), *id));
            }
        }
        list.sort_unstable();
        list.truncate(LIST_LENGTH);
        u.list.clear();
        u.list.extend(list.iter().map(|l| l.2));
        u.again = None;
        if list.is_empty() {
            return;
        }
        for i in 0..LIST_LENGTH {
            let (low, high) = match u.list.get(i).and_then(|id| self.queues.get_mut(id)) {
                Some(q) => {
                    q.loaded = true;
                    q.descriptor()
                }
                None => (0, 0),
            };
            let reg = u.engine.base + LIST + 8 * i as u32;
            self.chip.write(reg, low);
            self.chip.write(reg + 4, high);
        }
        self.chip.write(u.engine.base + LIST_CONTROL, LIST_LOAD);
        u.busy_since.get_or_insert_with(|| self.chip.frames.now());
    }

    // --------------------------------------------------------------- ends --

    /// Notes which jobs have begun and ended, and gives idle engines with
    /// jobs left their lists again. `events`: what each told since.
    pub fn look(&mut self, events: [u32; 2]) {
        self.collect();
        for (unit, events) in events.into_iter().enumerate() {
            if events & EVENT_FAULTS != 0 {
                self.fault(unit, events);
            }
        }
        self.forget_left();
        let now = self.chip.frames.now();
        for i in 0..self.units.len() {
            let left = self.queues.values().any(|q| q.unit == i && !q.closed && !q.jobs.is_empty());
            let u = &mut self.units[i];
            if !left {
                if let Some(since) = u.busy_since.take() {
                    u.busy += now - since;
                }
                u.again = None;
                continue;
            }
            if u.dead || u.stopped.is_some() {
                // Only a reset helps, and the kernel sees to that.
                u.again = None;
                continue;
            }
            if self.chip.read(u.engine.base + LIST_STATUS) & (LIST_ACTIVE | LIST_LEFT) != 0 {
                continue;
            }
            // Idle, yet something is left: it waits for memory, or was given
            // more at the moment it went idle.
            match u.again {
                Some(when) if now >= when => self.load(i),
                Some(_) => {}
                None => u.again = Some(now + AGAIN),
            }
        }
    }

    /// When `look` wants to be called, whether anything happens or not.
    pub fn again(&self) -> Option<u64> {
        self.units.iter().filter_map(|u| u.again).min()
    }

    fn collect(&mut self) {
        let now = self.chip.frames.now();
        for (id, q) in &mut self.queues {
            if q.jobs.is_empty() {
                continue;
            }
            let (ended, begun) = (q.context.ended(), q.context.begun());
            for j in q.jobs.iter_mut().filter(|j| j.number <= begun) {
                q.begun = q.begun.max(j.serial);
                j.begun.get_or_insert(now);
            }
            while let Some(j) = q.jobs.pop_front_if(|j| j.number <= ended) {
                q.over = j.serial;
                if q.rank != Rank::Driver {
                    self.ended.push((*id, j.serial, Ok(())));
                }
            }
        }
    }

    /// Whether there are jobs that nobody was told of.
    pub fn has_ended(&self) -> bool {
        !self.ended.is_empty()
    }

    /// The jobs that have ended since the last call.
    pub fn take_ended(&mut self) -> Vec<(u32, u64, Result<(), XeFault>)> {
        core::mem::take(&mut self.ended)
    }

    /// The serial of the last job begun. A job that waits for memory lets
    /// others begin, so several can have on one engine: only the first of them
    /// counts, and the others as behind it, for who limits a job's time.
    pub fn begun(&mut self, queue: u32) -> u64 {
        self.collect();
        let Some(q) = self.queues.get(&queue) else { return 0 };
        let since = |q: &Queue| q.jobs.front().and_then(|j| j.begun);
        let others = self.queues.iter().filter(|(_, o)| o.unit == q.unit && o.rank != Rank::Driver && !o.closed);
        let first = others.filter_map(|(id, o)| Some((since(o)?, *id))).min();
        if since(q).is_some() && first.is_some_and(|(_, id)| id != queue) { q.over } else { q.begun }
    }

    /// An engine met an address without a page, or a command that is none. It
    /// stands still until it is reset (vol 2d p.277: "Fault and Hang").
    fn fault(&mut self, unit: usize, events: u32) {
        if self.units[unit].stopped.is_some() {
            return;
        }
        let told = self.ended.len();
        self.note_fault(unit, events);
        if self.ended.len() == told {
            // Nobody will ask for the reset.
            self.restart(unit);
        }
    }

    /// Ends the job that a fault is for.
    fn note_fault(&mut self, unit: usize, events: u32) {
        let high = self.chip.read(FAULT_HIGH);
        let address = if events & (EVENT_FAULT | EVENT_CATASTROPHE) != 0 && high & FAULT_VALID != 0 {
            u64::from(high & 0xF) << 44 | u64::from(self.chip.read(FAULT_LOW)) << 12
        } else {
            0
        };
        let queue = self.running(unit);
        self.units[unit].stopped = Some(Stopped { catastrophe: events & (EVENT_FAULT | EVENT_CATASTROPHE) != 0, queue });
        if let Some(q) = queue {
            self.strike(q, XeFault::Page(address));
        }
    }

    /// The context the engine is in; if it does not say, the first of its
    /// list whose job has begun.
    fn running(&self, unit: usize) -> Option<u32> {
        let u = &self.units[unit];
        let active = self.chip.read(u.engine.base + LIST_STATUS) & LIST_ACTIVE != 0;
        let name = self.chip.read(u.engine.base + LIST_CONTEXT);
        let named = self.queues.iter().find(|(_, q)| active && q.unit == unit && q.name() == name);
        named.map(|(id, _)| *id).or_else(|| {
            let began = |id: &&u32| self.queues.get(id).is_some_and(|q| q.jobs.front().is_some_and(|j| j.begun.is_some()));
            u.list.iter().find(began).copied()
        })
    }

    /// Ends the job in front if it has begun.
    fn strike(&mut self, queue: u32, how: XeFault) {
        let Some(q) = self.queues.get_mut(&queue) else { return };
        if let Some(j) = q.jobs.pop_front_if(|j| j.begun.is_some()) {
            q.over = j.serial;
            if q.rank != Rank::Driver {
                self.ended.push((queue, j.serial, Err(if q.closed { XeFault::Killed } else { how })));
            }
        }
    }

    // ------------------------------------------------------------- asking --

    /// Has the engine run the driver's own job before anything else.
    fn fence(&mut self, unit: usize, patience: u64) -> Option<(u64, u32, u64)> {
        // Of a full ring's jobs the last has not begun, if all are seen.
        self.collect();
        let (own, restarts) = (self.units[unit].own, self.units[unit].restarts);
        if self.units[unit].dead {
            return None;
        }
        // One that waits already serves too, if there is no room for more.
        if self.room(own) > 0 {
            self.push(own, 0, None);
        } else {
            self.load(unit);
        }
        let number = self.queues.get(&own)?.places;
        let running = self.running(unit).and_then(|q| self.queues.get(&q)?.jobs.front()?.begun);
        let over = running.filter(|_| patience == PATIENCE).map_or(0, |begun| begun + GIVEN_UP);
        Some((number, restarts, over.max(self.chip.frames.now() + patience)))
    }

    /// Ends a queue: see [`settled`](Self::settled).
    pub fn kill(&mut self, queue: u32) -> Ticket {
        self.collect();
        let mut waits = [None; 2];
        if let Some(q) = self.queues.get_mut(&queue) {
            q.closed = true;
            let (unit, empty) = (q.unit, q.jobs.is_empty());
            if q.loaded && empty {
                // It does nothing any more: nobody need wait until the engine
                // is out of it. (The kernel's thread that looks for jobs that
                // hang must not be held up by one.)
                let leaving = self.fence(unit, PATIENCE).map(|(number, restarts, _)| (number, restarts));
                self.queues.entry(queue).and_modify(|q| q.leaving = leaving);
            } else if q.loaded {
                let mine = self.running(unit) == Some(queue);
                waits[unit] = self.fence(unit, if mine { PATIENCE_ENDED } else { PATIENCE });
            }
        }
        Ticket { what: What::Kill(queue), waits }
    }

    /// Takes pages away from a space.
    pub fn unbind(&mut self, space: u32, address: u64, pages: u64) -> Ticket {
        let mut waits = [None; 2];
        if let Some(s) = self.spaces.get_mut(&space) {
            s.unbind(address, pages);
            for (unit, wait) in waits.iter_mut().enumerate() {
                if self.queues.values().any(|q| q.space == space && q.unit == unit && q.loaded) {
                    *wait = self.fence(unit, PATIENCE);
                }
            }
        }
        Ticket { what: What::Unbind, waits }
    }

    /// Starts again what stands still. Where nothing does, all of it.
    pub fn reset(&mut self) -> Ticket {
        self.collect();
        let now = self.chip.frames.now();
        let mut waits = [None; 2];
        let stands = |u: &Units, i: usize| {
            let stuck = |q: &Queue| q.unit == i && q.rank != Rank::Driver && q.jobs.front().is_some_and(|j| now - j.begun.unwrap_or(j.since) >= LONG);
            u.units[i].stopped.is_some() || u.queues.values().any(stuck)
        };
        let all = !stands(self, 0) && !stands(self, 1);
        for (i, wait) in waits.iter_mut().enumerate() {
            if !all && !stands(self, i) {
                continue;
            }
            if self.units[i].stopped.is_some() {
                self.restart(i);
                continue;
            }
            self.units[i].drained = true;
            *wait = self.fence(i, PATIENCE);
        }
        Ticket { what: What::Reset, waits }
    }

    /// Whether both engines run a job of nothing.
    pub fn probe(&mut self) -> Ticket {
        let waits = [self.fence(0, PATIENCE), self.fence(1, PATIENCE)];
        Ticket { what: What::Probe, waits }
    }

    /// Whether what was asked for is done: None if not yet. To be called
    /// again and again; it never takes longer than its patience.
    pub fn settled(&mut self, t: &Ticket) -> Option<Result<(), Error>> {
        self.collect();
        for (i, wait) in t.waits.iter().enumerate() {
            let Some((number, restarts, until)) = *wait else { continue };
            let u = &self.units[i];
            let over = self.queues.get(&u.own).is_none_or(|q| q.context.ended() >= number);
            if over || u.dead || u.restarts != restarts {
                continue;
            }
            if u.stopped.is_none() && self.chip.frames.now() < until {
                return None;
            }
            self.restart(i);
        }
        match t.what {
            What::Kill(queue) if self.queues.get(&queue).is_some_and(|q| q.leaving.is_none()) => self.remove(queue),
            What::Kill(_) => {}
            What::Unbind => {}
            What::Reset => {
                for i in 0..self.units.len() {
                    if self.units[i].drained {
                        self.start_drained(i);
                    }
                }
            }
            What::Probe if t.waits.iter().flatten().zip(&self.units).any(|(w, u)| u.restarts != w.1) => return Some(Err(Error::Lost)),
            What::Probe => {}
        }
        self.forget_left();
        let dead = self.units.iter().any(|u| u.dead);
        Some(if dead { Err(Error::Lost) } else { Ok(()) })
    }

    /// Forgets the queues that were leaving and that no engine has any more,
    /// and their spaces.
    fn forget_left(&mut self) {
        let is_out = |(number, restarts): (u64, u32), unit: &Unit| unit.dead || unit.restarts != restarts || self.queues.get(&unit.own).is_none_or(|own| own.context.ended() >= number);
        let out: Vec<u32> = self.queues.iter().filter(|(_, q)| q.leaving.is_some_and(|l| is_out(l, &self.units[q.unit]))).map(|(id, _)| *id).collect();
        if out.is_empty() {
            return;
        }
        for id in out {
            self.remove(id);
        }
        for space in core::mem::take(&mut self.freed) {
            self.free_space(space);
        }
    }

    /// Forgets a queue that no engine has any more.
    fn remove(&mut self, queue: u32) {
        let Some(q) = self.queues.remove(&queue) else { return };
        for j in &q.jobs {
            self.ended.push((queue, j.serial, Err(XeFault::Killed)));
        }
        let unit = &mut self.units[q.unit];
        unit.list.retain(|id| *id != queue);
        if unit.dead {
            // Whether it still writes there nobody can say.
            core::mem::forget(q);
        }
    }

    // ------------------------------------------------------------- resets --

    /// Every context but the driver's own is saved: a reset costs nobody
    /// anything but the job it is for.
    fn start_drained(&mut self, unit: usize) {
        let now = self.chip.frames.now();
        let long = |q: &Queue| q.jobs.front().and_then(|j| j.begun).filter(|b| now - b >= LONG);
        let guilty = self.queues.iter().filter(|(_, q)| q.unit == unit && q.rank != Rank::Driver);
        let guilty = guilty.filter_map(|(id, q)| Some((long(q)?, *id))).min();
        if let Some((_, id)) = guilty {
            self.strike(id, XeFault::Hung);
            self.renew(id);
        }
        self.restart(unit);
    }

    /// Starts an engine again, wherever it stands. The job it is in is lost
    /// if it has begun; all others are not.
    fn restart(&mut self, unit: usize) {
        self.collect();
        // It may stand for a fault that no interrupt has told of.
        let faults = self.chip.take_faults(unit);
        if faults != 0 && self.units[unit].stopped.is_none() {
            self.note_fault(unit, faults);
        }
        let stopped = self.units[unit].stopped;
        let running = stopped.map_or_else(|| self.running(unit), |s| s.queue);
        let catastrophe = stopped.is_some_and(|s| s.catastrophe);
        let own = self.units[unit].own;
        let engine = &self.units[unit].engine;
        let base = engine.base;
        let started = self.chip.reset(&[base], !catastrophe);
        if started.is_ok() {
            if base == RENDER {
                self.chip.set_up();
            }
            self.chip.set_up_engine(engine);
            self.chip.drop_addresses(base);
        }
        // Told later, a fault from before would be taken for another's.
        self.chip.take_faults(unit);
        let u = &mut self.units[unit];
        u.restarts += 1;
        u.dead = started.is_err();
        (u.stopped, u.drained) = (None, false);
        if let Some(id) = running {
            if stopped.is_none() {
                self.strike(id, XeFault::Hung);
            }
            self.renew(id);
        }
        self.renew(own);
        self.load(unit);
    }

    /// The engine's part of the context is lost: it begins anew at its next
    /// job.
    fn renew(&mut self, queue: u32) {
        let Some(q) = self.queues.get_mut(&queue) else { return };
        let head = q.jobs.front().map_or(q.places, |j| j.number - 1);
        q.context.renew(q.top, head, q.places, self.units[q.unit].saved.as_ref());
    }

    /// Whether no queue has a job.
    pub fn idle(&self) -> bool {
        self.queues.values().all(|q| q.jobs.is_empty())
    }

    pub fn busy(&self) -> [u64; 2] {
        let now = self.chip.frames.now();
        core::array::from_fn(|i| self.units[i].busy + self.units[i].busy_since.map_or(0, |s| now - s))
    }
}

impl Drop for Units {
    fn drop(&mut self) {
        self.table.unmap(self.units[0].engine.reports, 2);
        self.chip.frames.give(self.page);
    }
}
