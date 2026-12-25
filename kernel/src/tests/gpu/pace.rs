//! Whose jobs go first (`gpu/pace.rs`). The engine is the test engine, as
//! jobs of a known length are needed; `random_graphs` changes standings over
//! every engine.

use super::check;
use super::rig::{Client, DATA, Memory, Program, Rig, failed, leaves_nothing, soon};
use crate::gpu::{abi, test};
use crate::arch::cpu;
use crate::ntstatus as nt;
use crate::sched;
use crate::tests::TestResult;
use crate::tests::chain::rig::Compositor;
use alloc::string::String;
use alloc::vec::Vec;

fn level(c: &Client, value: i32) -> TestResult {
    c.tell(abi::PRIORITY, &abi::Priority { what: abi::PRIORITY_LEVEL, value }).map_err(failed("PRIORITY of a device"))
}

fn class(c: &Client, value: i32) -> TestResult {
    c.tell(abi::PRIORITY, &abi::Priority { what: abi::PRIORITY_CLASS, value }).map_err(failed("PRIORITY of a process"))
}

/// A queue with a fence that counts its jobs.
struct Line<'a> {
    c: &'a Client,
    queue: u32,
    fence: u64,
    last: u64,
    /// The engine's turn that each job was.
    turns: Memory,
}

/// Where a queue's `turns` are bound.
fn turns_at(queue: u32) -> u64 {
    DATA + (u64::from(queue) << 20)
}

impl<'a> Line<'a> {
    fn new(c: &'a Client) -> Result<Line<'a>, String> {
        let (queue, turns) = (c.queue(abi::QUEUE_GRAPHICS)?, c.memory(2)?);
        c.bind(turns_at(queue), &turns, abi::BIND_WRITE).map_err(failed("BIND"))?;
        Ok(Line { c, queue, fence: c.fence()?, last: 0, turns })
    }

    /// Submits `n` jobs that take the engine `us` each.
    fn spin(&mut self, n: u64, us: u64) -> TestResult {
        (0..n).try_for_each(|_| self.job(us, &[]))
    }

    /// Submits one that waits for `after`.
    fn job(&mut self, us: u64, after: &[(u64, u64)]) -> TestResult {
        self.last += 1;
        let turn = turns_at(self.queue) + 8 * self.last;
        let job = self.c.job().words([test::TURN, turn, 0, 0]).words([test::SPIN, us, 0, 0]).words([test::END, 0, 0, 0]).end();
        self.c.submit(self.queue, job, after, &[(self.fence, self.last)]).map_err(failed("SUBMIT"))
    }

    /// Which of the engine's turns job `n` was.
    fn turn(&self, n: u64) -> u64 {
        self.turns.get(n as usize)
    }

    fn ended(&self) -> Result<u64, String> {
        self.c.value(self.fence)
    }

    fn wait(&self) -> TestResult {
        self.c.wait(&[(self.fence, self.last)])
    }
}

const BEFORE: u64 = 3;
const COUNTED: u64 = 30;

/// How many jobs the engine did between one of `other`'s and one of `mine`
/// that was ready when that ended, for each of 30, sorted. (The engine counts
/// its turns itself: how soon a thread here wakes does not matter.) The first
/// few are not counted: a queue that did nothing for a while finds the others'
/// jobs out.
fn passed_by(mine: &mut Line, other: &Line) -> Result<Vec<u64>, String> {
    let lent = mine.c.program.give(other.c.program.object(other.fence)?)?;
    let (from, first) = (other.ended()? + 3, mine.last + 1);
    for i in 0..COUNTED + BEFORE {
        mine.job(200, &[(lent, from + i)])?;
    }
    mine.wait()?;
    let mut passed: Vec<u64> = (BEFORE..COUNTED + BEFORE).map(|i| mine.turn(first + i) - other.turn(from + i) - 1).collect();
    passed.sort_unstable();
    Ok(passed)
}

/// A device of a higher level, then a process of a higher class: its job
/// waits for one of the others, not for all that six queues have out.
pub fn higher_goes_first(rig: &Rig) -> TestResult {
    leaves_nothing(|| {
        let mine = Client::new(rig, &Program::new()?)?;
        let others = [Client::with_jobs(rig, &Program::new()?, 700)?, Client::with_jobs(rig, &Program::new()?, 700)?];
        let mut me = Line::new(&mine)?;
        let mut lines = Vec::new();
        for i in 0..6 {
            lines.push(Line::new(&others[i % 2])?);
        }
        for l in &mut lines {
            l.spin(200, 2_000)?;
        }
        let alike = passed_by(&mut me, &lines[0])?;
        check!(alike[15] >= 4, "among queues that stand alike only {alike:?} jobs went before one");
        level(&mine, 7)?;
        let above = passed_by(&mut me, &lines[0])?;
        // (One that was out, and now and then one that was late.)
        check!(above[20] <= 1 && above[29] <= 3, "{above:?} jobs went before one of level 7");
        level(&mine, 0)?;
        class(&others[0], 1)?;
        class(&others[1], 1)?;
        let class = passed_by(&mut me, &lines[0])?;
        check!(class[20] <= 1 && class[29] <= 3, "{class:?} jobs of a lower class went before one");
        let left: Vec<u64> = lines.iter().map(|l| l.ended()).collect::<Result<_, _>>()?;
        check!(left.iter().all(|e| *e < 200), "the others ran out of jobs: {left:?}");
        Ok(())
    })
}

/// Beside a device of the highest level that always has jobs ready, any other
/// program's queue waits until it is late; the desktop's, which asks for
/// nothing, only for the jobs that are out.
pub fn desktop_is_not_held(rig: &Rig) -> TestResult {
    leaves_nothing(|| {
        let game = Client::with_jobs(rig, &Program::new()?, 1500)?;
        level(&game, 7)?;
        let mut plays = Line::new(&game)?;
        plays.spin(1_400, 1_000)?;
        let other = Client::new(rig, &Program::new()?)?;
        let held = passed_by(&mut Line::new(&other)?, &plays)?;
        check!(held[15] >= 10, "a program's queue was passed by {held:?} jobs only: nothing to compare with");
        let desktop = Compositor::new()?;
        let client = Client::new(rig, &desktop.0.program)?;
        let passed = passed_by(&mut Line::new(&client)?, &plays)?;
        // (Two are out at a time; now and then the GPU thread is late.)
        check!(passed[20] <= 2 && passed[29] <= 5, "the desktop's jobs were passed by {passed:?}");
        check!(plays.ended()? < 1_400, "the game ran out of jobs");
        plays.wait()
    })
}

/// How long the GPU's thread has run.
fn worked() -> u64 {
    sched::threads().iter().filter(|t| t.name == "gpu").map(|t| t.run_time()).sum()
}

/// While a held queue's first job is out for long, its next one waits for it
/// to come back: the GPU thread, which is above every program, sleeps.
pub fn waits_without_work(rig: &Rig) -> TestResult {
    const LONG_US: u64 = 400_000;
    leaves_nothing(|| {
        let game = Client::with_jobs(rig, &Program::new()?, 700)?;
        level(&game, 7)?;
        let mut plays = Line::new(&game)?;
        plays.spin(600, 1_000)?;
        let other = Client::new(rig, &Program::new()?)?;
        let mut low = Line::new(&other)?;
        low.job(LONG_US, &[])?;
        low.job(100, &[])?;
        // (It is out after 30 ms, once it is late.)
        sched::sleep_ms(120);
        let (from, before) = (cpu::rdtsc(), worked());
        sched::sleep_ms(200);
        let (took, work) = (cpu::rdtsc() - from, worked() - before);
        check!(low.ended()? == 0, "the long job was over too soon");
        check!(work * 100 < took * 20, "the GPU thread worked for {} % of the time", work * 100 / took);
        low.wait()?;
        plays.wait()
    })
}

/// A queue that always has jobs ready stands above five others, who stand
/// apart too: each of them gets on, and it keeps most of the engine.
pub fn starves_nobody(rig: &Rig) -> TestResult {
    leaves_nothing(|| {
        let mine = Client::with_jobs(rig, &Program::new()?, 1000)?;
        level(&mine, 7)?;
        let mut me = Line::new(&mine)?;
        let others: Vec<_> = (0..5).map(|_| Client::new(rig, &Program::new()?)).collect::<Result<_, _>>()?;
        let mut lines: Vec<_> = others.iter().map(Line::new).collect::<Result<_, _>>()?;
        me.spin(900, 1_000)?;
        for (i, l) in lines.iter_mut().enumerate() {
            level(l.c, i as i32 - 7)?;
            l.spin(3, 1_000)?;
        }
        // 15 late jobs, one in 30 ms or a little more: long before the 900.
        for l in &lines {
            soon("a low queue's jobs", || l.ended().is_ok_and(|e| e == 3))?;
        }
        let ended = me.ended()?;
        check!(ended < 900, "the low queues had to wait for all 900 jobs");
        check!(ended >= 150, "the high queue had only {ended} jobs while 15 late ones ran");
        me.wait()
    })
}

/// Below one that is always busy, a program with forty queues and one with a
/// single one take turns.
pub fn many_help_nobody(rig: &Rig) -> TestResult {
    leaves_nothing(|| {
        let game = Client::with_jobs(rig, &Program::new()?, 1500)?;
        level(&game, 7)?;
        let mut plays = Line::new(&game)?;
        plays.spin(1_400, 1_000)?;
        let (many, one) = (Client::with_jobs(rig, &Program::new()?, 120)?, Client::new(rig, &Program::new()?)?);
        let mut lines: Vec<_> = (0..40).map(|_| Line::new(&many)).collect::<Result<_, _>>()?;
        lines.iter_mut().try_for_each(|l| l.spin(2, 100))?;
        let mut mine = Line::new(&one)?;
        mine.spin(5, 100)?;
        mine.wait()?;
        check!(plays.ended()? < 1_400, "one queue's jobs came only after the busy one had ended");
        let (first, last) = (mine.turn(1), mine.turn(5));
        lines.iter().try_for_each(Line::wait)?;
        let between = lines.iter().flat_map(|l| [l.turn(1), l.turn(2)]).filter(|t| (first..last).contains(t)).count();
        check!(between <= 6, "{between} jobs of forty queues went between five of one");
        plays.wait()
    })
}

/// Hundreds of queues that are held back cost the GPU's thread little, and
/// the jobs of the one above them no time.
pub fn many_cost_little(rig: &Rig) -> TestResult {
    const JOBS: u64 = 600;
    leaves_nothing(|| {
        let game = Client::with_jobs(rig, &Program::new()?, 700)?;
        level(&game, 7)?;
        let clients: Vec<_> = (0..8).map(|_| Client::new(rig, &Program::new()?)).collect::<Result<_, _>>()?;
        let mut lines = Vec::new();
        for c in &clients {
            for _ in 0..abi::MAX_QUEUES {
                lines.push(Line::new(c)?);
            }
        }
        let mut plays = Line::new(&game)?;
        plays.spin(JOBS, 500)?;
        lines.iter_mut().try_for_each(|l| l.spin(1, 10))?;
        let (from, ended, before) = (cpu::rdtsc(), plays.ended()?, worked());
        plays.wait()?;
        let (took, work) = (cpu::rdtsc() - from, worked() - before);
        check!(ended < JOBS / 2, "only {} jobs were left", JOBS - ended);
        check!(work * 100 < took * 30, "the GPU thread worked for {} % of the time, for {} jobs", work * 100 / took, JOBS - ended);
        lines.iter().try_for_each(Line::wait)
    })
}

/// What stands apart changes while everything is under way: nothing is lost
/// or left lying.
pub fn changes(rig: &Rig) -> TestResult {
    leaves_nothing(|| {
        let clients: Vec<_> = (0..4).map(|_| Client::with_jobs(rig, &Program::new()?, 200)).collect::<Result<_, _>>()?;
        let mut lines: Vec<_> = clients.iter().map(Line::new).collect::<Result<_, _>>()?;
        for round in 0..40 {
            for (i, l) in lines.iter_mut().enumerate() {
                l.spin(4, 100 * (1 + i as u64))?;
            }
            let c = &clients[round % 4];
            level(c, (round as i32 * 5) % 15 - 7)?;
            class(c, (round as i32 / 4) % 5)?;
            // One goes while its jobs are held back, and comes again.
            if round % 10 == 9 {
                let gone = Client::new(rig, &Program::new()?)?;
                level(&gone, -7)?;
                Line::new(&gone)?.spin(8, 300)?;
            }
        }
        lines.iter().try_for_each(Line::wait)?;
        let refused = |what, value| clients[0].tell(abi::PRIORITY, &abi::Priority { what, value });
        check!(refused(abi::PRIORITY_LEVEL, 8) == Err(nt::INVALID_PARAMETER) && refused(abi::PRIORITY_LEVEL, -8) == Err(nt::INVALID_PARAMETER));
        check!(refused(abi::PRIORITY_CLASS, -1) == Err(nt::INVALID_PARAMETER) && refused(abi::PRIORITY_CLASS, 6) == Err(nt::INVALID_PARAMETER));
        check!(refused(abi::PRIORITY_CLASS, 5) == Err(nt::PRIVILEGE_NOT_HELD) && refused(2, 0) == Err(nt::INVALID_PARAMETER));
        Ok(())
    })
}
