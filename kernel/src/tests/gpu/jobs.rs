//! Queues and their jobs.

use super::check;
use super::rig::{Client, DATA, KINDS, Program, Random, Rig, aside, failed, leaves_nothing, soon};
use crate::arch::cpu;
use crate::gpu::{HUNG_US, abi, fence_of};
use crate::ntstatus as nt;
use crate::sched;
use crate::tests::TestResult;
use crate::time;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

/// On each kind of queue: each job copies what the one before wrote.
pub fn in_order(rig: &Rig) -> TestResult {
    const JOBS: u64 = 40;
    leaves_nothing(|| {
        let c = Client::new(rig, &Program::new()?)?;
        let m = c.memory(1)?;
        c.bind(DATA, &m, abi::BIND_WRITE).map_err(failed("BIND"))?;
        for (round, kind) in KINDS.into_iter().enumerate() {
            let (queue, fence) = (c.queue(kind)?, c.fence()?);
            let first = 100 * round;
            m.set(first, 7 + round as u64);
            for i in 1..=JOBS {
                let at = DATA + 8 * (first as u64 + i);
                c.submit(queue, c.job().copy(at, at - 8).end(), &[], &[(fence, i)]).map_err(failed("SUBMIT"))?;
            }
            c.wait(&[(fence, JOBS)])?;
            check!(c.value(fence)? == JOBS);
            check!((0..=JOBS as usize).all(|i| m.get(first + i) == 7 + round as u64), "a job of kind {kind} ran before the one before it");
        }
        let f = c.figures(rig.adapter)?;
        check!(f.jobs == JOBS * 3 && f.resets == 0, "{} jobs and {} resets counted", f.jobs, f.resets);
        check!(f.memory >= 2 * 4096, "{} bytes counted", f.memory);
        Ok(())
    })
}

/// Jobs of length 0 only wait and signal, in their queue's order. How long
/// one takes is `gpu_submit`.
pub fn of_nothing(rig: &Rig) -> TestResult {
    leaves_nothing(|| {
        let c = Client::new(rig, &Program::new()?)?;
        let (queue, gate, fence) = (c.queue(abi::QUEUE_GRAPHICS)?, c.fence()?, c.fence()?);
        c.submit(queue, (0, 0), &[(gate, 1)], &[(fence, 1)]).map_err(failed("SUBMIT"))?;
        c.submit(queue, (0, 0), &[], &[(fence, 2)]).map_err(failed("SUBMIT"))?;
        sched::sleep_ms(20);
        check!(c.value(fence)? == 0, "a job overtook the one before it");
        c.signal(gate, 1)?;
        c.wait(&[(fence, 2)])?;
        let mut took = Vec::new();
        for i in 3..203 {
            let t = cpu::rdtsc();
            c.submit(queue, (0, 0), &[], &[(fence, i)]).map_err(failed("SUBMIT"))?;
            c.wait(&[(fence, i)])?;
            took.push(time::ticks_to_ns(cpu::rdtsc() - t));
        }
        took.sort_unstable();
        kprintln!("OPOS-METRIC gpu_submit us_median={:.1} us_p99={:.1}", took[100] as f64 / 1000.0, took[198] as f64 / 1000.0);
        Ok(())
    })
}

/// A queue with a thousand jobs of nothing that are all ready does not keep
/// the GPU thread: another program's job that waits for the first of them
/// ends long before the last.
pub fn in_turns(rig: &Rig) -> TestResult {
    const JOBS: u64 = 1000;
    leaves_nothing(|| {
        let (a, b) = (Client::new(rig, &Program::new()?)?, Client::new(rig, &Program::new()?)?);
        let (queue, gate, many) = (a.queue(abi::QUEUE_GRAPHICS)?, a.fence()?, a.fence()?);
        let (theirs, one) = (b.queue(abi::QUEUE_GRAPHICS)?, b.fence()?);
        let first = a.program.share(many, &b.program)?;
        b.submit(theirs, (0, 0), &[(first, 1)], &[(one, 1)]).map_err(failed("SUBMIT"))?;
        for i in 1..=JOBS {
            a.submit(queue, (0, 0), &[(gate, 1)], &[(many, i)]).map_err(failed("SUBMIT"))?;
        }
        let ended = fence_of(&a.program.process, many).map_err(failed("the fence"))?;
        let seen = Arc::new(AtomicU64::new(0));
        let to = seen.clone();
        fence_of(&b.program.process, one).map_err(failed("the fence"))?.when(1, Box::new(move || to.store(ended.value(), Ordering::Release)));
        a.signal(gate, 1)?;
        a.wait(&[(many, JOBS)])?;
        soon("the other's end", || seen.load(Ordering::Acquire) > 0)?;
        let seen = seen.load(Ordering::Acquire);
        check!(seen < JOBS / 2, "{seen} jobs of one queue ended before another's");
        Ok(())
    })
}

/// One job of the graphs.
struct Planned {
    queue: usize,
    /// What it signals its queue's fence to.
    value: u64,
    /// The jobs it waits for.
    after: Vec<usize>,
    /// What it waits for of the fence the test raises.
    gate: u64,
    /// Its commands are none.
    empty: bool,
}

/// 64 queues, of four devices of two programs, that wait on each other as
/// chance has it. Each job copies the mark of every job it had to wait for
/// and then sets its own: one that ran too early copied a mark that was not
/// there yet. The devices' jobs are submitted at the same time, so many wait
/// for one that is not even there.
pub fn random_graphs(rig: &Rig) -> TestResult {
    const CLIENTS: usize = 4;
    const EACH: usize = 16;
    const JOBS: usize = 1500;
    const GATES: u64 = 20;
    /// Words for the marks a job copies.
    const SEEN: usize = 4;
    for seed in [0x9E37_79B9_7F4A_7C15, cpu::rdtsc() | 1] {
        let mut random = Random(seed);
        let programs = [Program::new()?, Program::new()?];
        let clients: Vec<Arc<Client>> = (0..CLIENTS).map(|i| Client::with_jobs(rig, &programs[i / 2], JOBS).map(Arc::new)).collect::<Result<_, _>>()?;
        let marks = clients[0].memory((JOBS * (1 + SEEN)).div_ceil(512) as u64)?;
        let shared = programs[0].share(marks.handle, &programs[1])?;
        let mut queues = Vec::new();
        for (i, c) in clients.iter().enumerate() {
            let how = abi::Bind { address: DATA, size: marks.bytes(), memory: [marks.handle, shared][i / 2], offset: 0, flags: abi::BIND_WRITE, reserved: 0 };
            c.tell(abi::BIND, &how).map_err(failed("BIND of what another process made"))?;
            for q in 0..EACH {
                queues.push(c.queue(KINDS[(i + q) % 3])?);
            }
        }
        // Each queue's fence, and the test's, as each program knows them.
        let mut fences = [Vec::new(), Vec::new()];
        for _ in 0..=queues.len() {
            let f = clients[0].fence()?;
            fences[1].push(programs[0].share(f, &programs[1])?);
            fences[0].push(f);
        }

        let mut last = vec![0u64; queues.len()];
        let mut jobs: Vec<Planned> = Vec::with_capacity(JOBS);
        for j in 0..JOBS {
            let queue = random.below(queues.len());
            last[queue] += 1;
            let after = (0..random.below(SEEN).min(j)).map(|_| j - 1 - random.below(j.min(200))).collect();
            let gate = if random.below(8) == 0 { (j as u64 * GATES / JOBS as u64).max(1) } else { 0 };
            jobs.push(Planned { queue, value: last[queue], after, gate, empty: random.below(8) == 0 });
        }
        let jobs = Arc::new(jobs);
        let mark = |j: usize| DATA + 8 * j as u64;
        let seen = |j: usize, k: usize| JOBS + j * SEEN + k;

        let sides: Vec<_> = clients.iter().enumerate().map(|(i, c)| {
            let (c, jobs, fences, queues) = (c.clone(), jobs.clone(), fences[i / 2].clone(), queues.clone());
            aside(move || {
                let gate = fences[queues.len()];
                let mut before = [None; EACH];
                for (j, job) in jobs.iter().enumerate().filter(|(_, job)| job.queue / EACH == i) {
                    let mut waits: Vec<_> = job.after.iter().map(|&a| (fences[jobs[a].queue], jobs[a].value)).collect();
                    if job.gate > 0 {
                        waits.push((gate, job.gate));
                    }
                    let mut written = (0, 0);
                    if !job.empty {
                        let mut w = c.job();
                        // The one before it on its queue too.
                        let before = before[job.queue % EACH].replace(j);
                        for (k, a) in job.after.iter().copied().chain(before).enumerate() {
                            w = w.copy(mark(seen(j, k)), mark(a));
                        }
                        written = w.write(mark(j), 1).end();
                    }
                    c.submit(queues[job.queue], written, &waits, &[(fences[job.queue], job.value)]).map_err(failed("SUBMIT"))?;
                }
                Ok(())
            })
        }).collect();
        for gate in 1..=GATES {
            sched::sleep_ms(random.below(4) as u64);
            // In whatever order they stand meanwhile.
            let how = abi::Priority { what: abi::PRIORITY_LEVEL, value: random.below(15) as i32 - 7 };
            clients[random.below(CLIENTS)].tell(abi::PRIORITY, &how).map_err(failed("PRIORITY"))?;
            clients[0].signal(fences[0][queues.len()], gate)?;
        }
        for s in sides {
            s.join()?;
        }
        let all: Vec<_> = fences[0].iter().copied().zip(last.iter().copied()).collect();
        clients[0].wait(&all)?;
        let mut before = vec![None; queues.len()];
        for (j, job) in jobs.iter().enumerate().filter(|(_, job)| !job.empty) {
            check!(marks.get(j) == 1, "job {j} did not run (seed {seed:#x})");
            let before = before[job.queue].replace(j);
            for (k, a) in job.after.iter().copied().chain(before).enumerate() {
                check!(jobs[a].empty || marks.get(seen(j, k)) == 1, "job {j} ran before job {a}, which it waited for (seed {seed:#x})");
            }
        }
        for c in &clients {
            check!(c.state()?.state == abi::DEVICE_WELL);
        }
    }
    Ok(())
}

/// A job that waits longer than a job may run, behind the long but healthy
/// ones of two other devices, is not taken for one that hangs; nor are they.
pub fn behind_long_ones(rig: &Rig) -> TestResult {
    leaves_nothing(|| {
        let mut all = Vec::new();
        for _ in 0..3 {
            let c = Client::new(rig, &Program::new()?)?;
            let m = c.memory(1)?;
            c.bind(DATA, &m, abi::BIND_WRITE).map_err(failed("BIND"))?;
            let (queue, fence) = (c.queue(abi::QUEUE_GRAPHICS)?, c.fence()?);
            c.submit(queue, c.job().wait(DATA, 1).write(DATA + 8, 5).end(), &[], &[(fence, 1)]).map_err(failed("SUBMIT"))?;
            all.push((c, m, fence));
        }
        let last = cpu::rdtsc();
        for (i, (c, m, fence)) in all.iter().enumerate() {
            if i == 2 {
                let waited = time::ticks_to_us(cpu::rdtsc() - last);
                check!(waited > HUNG_US, "the last job waited only {waited} us");
            }
            sched::sleep_ms(if i == 2 { 100 } else { 1200 });
            check!(c.value(*fence)? == 0, "job {i} ended while it had to wait");
            m.set(0, 1);
            soon("the long job", || c.value(*fence) == Ok(1))?;
            check!(m.get(1) == 5, "long job {i} was cut short");
        }
        for (c, ..) in &all {
            check!(c.state()?.state == abi::DEVICE_WELL && c.figures(rig.adapter)?.resets == 0, "a long job cost a device");
        }
        let c = &all[0].0;
        check!(c.submit(1, (0, 0), &[], &[]) == Ok(()) && c.submit(2, (0, 0), &[], &[]) == Err(nt::INVALID_PARAMETER));
        Ok(())
    })
}
