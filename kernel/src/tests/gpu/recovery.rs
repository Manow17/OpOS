//! Programs killed, jobs that fault or hang, and what of it others see.

use super::rig::{Client, DATA, Drawing, KINDS, Kept, Program, Rig, Written, failed, leaves_nothing, soon};
use super::{TestCommands, check};
use crate::arch::cpu;
use crate::gpu::queue::Failure;
use crate::gpu::test::{Break, TestEngine};
use crate::gpu::{self, Engine, HUNG_US, abi, adapter, device, fence_of};
use crate::mm::{PAGE_SIZE, aspace, pmm};
use crate::ntstatus as nt;
use crate::sched;
use crate::tests::TestResult;
use crate::time;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

/// An adapter of a test's own, for as long as the test: only so many are
/// listed.
struct Own {
    engine: Arc<TestEngine>,
    rig: Rig,
}

impl Own {
    fn new() -> Own {
        let engine = TestEngine::new();
        Own { rig: Rig { commands: &TestCommands, adapter: gpu::add(engine.clone()) }, engine }
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        if let Some(slot) = adapter::find(self.rig.adapter) {
            gpu::later(Box::new(|| slot.give_up()));
            let _ = soon("a test's adapter gone", || slot.is_gone());
        }
    }
}

/// Where a program's job is when it is killed.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Job {
    /// Its fence is not reached.
    Held,
    /// The engine has it, behind one of the same queue.
    Second,
    /// The engine has it, behind another device's.
    Behind,
    Running,
    Hanging,
    Ended,
}

/// A program is killed in each state of a job, with and without another
/// process that has a handle to its device: all its fences are signalled,
/// nothing of it is left, and another program draws on.
pub fn killed_in_each_state(rig: &Rig) -> TestResult {
    for job in [Job::Held, Job::Second, Job::Behind, Job::Running, Job::Hanging, Job::Ended] {
        for shared in [false, true] {
            leaves_nothing(|| killed_in(rig, job, shared)).map_err(|e| alloc::format!("{job:?}, shared {shared}: {e}"))?;
        }
    }
    Ok(())
}

fn killed_in(rig: &Rig, state: Job, shared: bool) -> TestResult {
    let other = Client::new(rig, &Program::new()?)?;
    let theirs = other.memory(1)?;
    other.bind(DATA, &theirs, abi::BIND_WRITE).map_err(failed("BIND"))?;
    let program = Program::new()?;
    let c = Client::new(rig, &program)?;
    let m = c.memory(1)?;
    c.bind(DATA, &m, abi::BIND_WRITE).map_err(failed("BIND"))?;
    let (gate, fence) = (c.fence()?, c.fence()?);
    let (ours, theirs_fence) = (c.queue(abi::QUEUE_GRAPHICS)?, other.fence()?);
    let ended = fence_of(&program.process, fence).map_err(failed("the fence"))?;
    let submit = |job: Written, waits: &[(u64, u64)], value| c.submit(ours, job, waits, &[(fence, value)]).map_err(failed("SUBMIT"));

    let counts = || device::all().iter().find(|d| d.pid == program.pid()).map_or((0, 0), |d| d.queues()[0].jobs());
    if state == Job::Behind {
        let job = other.job().wait(DATA, 1).end();
        other.submit(other.queue(abi::QUEUE_GRAPHICS)?, job, &[], &[(theirs_fence, 1)]).map_err(failed("SUBMIT"))?;
    }
    match state {
        Job::Held => submit(c.job().write(DATA + 8, 1).end(), &[(gate, 1)], 1)?,
        Job::Second | Job::Running => submit(c.job().write(DATA + 16, 1).wait(DATA, 1).end(), &[], 1)?,
        Job::Behind | Job::Ended => submit(c.job().write(DATA + 16, 1).end(), &[], 1)?,
        Job::Hanging => submit(c.job().write(DATA + 16, 1).hang().end(), &[], 1)?,
    }
    // Two more behind it: one goes to the engine too where there is room.
    submit(c.job().write(DATA + 8, 1).end(), &[], 2)?;
    submit((0, 0), &[], 3)?;
    match state {
        Job::Held => check!(counts() == (3, 0), "{:?} jobs held and out", counts()),
        Job::Behind if rig.commands.lets_by() => soon("two jobs out, or all ended", || counts() == (1, 2) || ended.value() == 3)?,
        Job::Second | Job::Behind => soon("two jobs out", || counts() == (1, 2))?,
        Job::Running | Job::Hanging => soon("the job to run", || m.get(2) == 1)?,
        Job::Ended => soon("the jobs' ends", || ended.value() == 3)?,
    }
    let copies = if shared { Some((program.share(c.handle, &other.program)?, program.share(fence, &other.program)?)) } else { None };
    if let Some((device, _)) = copies {
        // Only the owner may use it, even alive.
        let r = other.program.call::<_, super::rig::Nothing>(device, abi::STATE, &super::rig::Nothing);
        check!(r.err() == Some(nt::INFO_LENGTH_MISMATCH) || r.err() == Some(nt::ACCESS_DENIED), "another process used the device");
    }

    let before = m.get(1);
    drop((c, m));
    program.end()?;
    check!(ended.value() == 3, "the fence of a killed program's jobs stands at {}", ended.value());
    check!(!device::all().iter().any(|d| d.pid == program.pid()), "its device is still there");
    if let Some((device, fence)) = copies {
        let r = other.program.call::<_, abi::QueueId>(device, abi::QUEUE, &abi::NewQueue { kind: 0, priority: 0 });
        check!(r.err() == Some(nt::ACCESS_DENIED), "QUEUE on a dead program's device");
        check!(other.value(fence)? == 3, "its fence, by another's handle");
    }
    let may_run = state == Job::Ended || state == Job::Behind && rig.commands.lets_by();
    check!(before == 0 || may_run && before == 1, "a job behind the one in front ran");
    theirs.set(0, 1);
    if state == Job::Behind {
        other.wait(&[(theirs_fence, 1)])?;
    }
    other.works()?;
    let f = other.figures(rig.adapter)?;
    check!(f.resets == 0 && other.state()?.state == abi::DEVICE_WELL, "the other program was charged");
    Ok(())
}

/// What a device that was lost still does: nothing, but every fence was
/// signalled.
fn is_lost(rig: &Rig, c: &Client, state: u32, queue: u32, page: u64) -> TestResult {
    let s = c.state()?;
    // Only a fault has an address.
    let bits = if state == abi::DEVICE_FAULT { rig.commands.fault_bits() } else { !0 };
    check!((s.state, s.queue, s.address & bits) == (state, queue, page & bits), "the device's state is {}, queue {}, {:#x}; not {state}, {queue}, {page:#x}", s.state, s.queue, s.address);
    check!(c.submit(1, (0, 0), &[], &[]) == Err(nt::DEVICE_REMOVED), "SUBMIT on a lost device");
    check!(c.unbind(DATA, 1) == Err(nt::DEVICE_REMOVED), "BIND on a lost device");
    check!(c.queue(abi::QUEUE_COPY).is_err_and(|e| e.contains("REMOVED")), "QUEUE on a lost device");
    Ok(())
}

/// Every kind of fault, on every kind of queue.
pub fn fault_loses_one_device(rig: &Rig) -> TestResult {
    let kept = Kept::now();
    let drawing = Drawing::start(rig)?;
    // An engine may tell bits 47:44 of an address and no others: not 0 here.
    const HIGH: u64 = DATA + (5 << 44);
    let far = HIGH + (5 << 30);
    type Wrong = fn(&Client, u64) -> Written;
    let cases: [(&str, Wrong, u64); 5] = [
        ("a read where nothing is bound", |c, far| c.job().copy(DATA + 8, far).end(), far),
        ("a write where nothing is bound", |c, far| c.job().write(far, 1).end(), far),
        ("a write to what is bound to be read", |c, _| c.job().write(HIGH + PAGE_SIZE, 1).end(), HIGH + PAGE_SIZE),
        ("a read where something was bound", |c, _| c.job().copy(DATA + 8, HIGH + 2 * PAGE_SIZE).end(), HIGH + 2 * PAGE_SIZE),
        ("commands where nothing is bound", |_, far| (far, 64), far),
    ];
    for (i, (what, wrong, page)) in cases.into_iter().enumerate() {
        let kind = KINDS[i % 3];
        let test = || {
            let program = Program::new()?;
            let (c, sister) = (Client::new(rig, &program)?, Client::new(rig, &program)?);
            let (rw, ro, gone) = (c.memory(1)?, c.memory(1)?, c.memory(1)?);
            c.bind(DATA, &rw, abi::BIND_WRITE).map_err(failed("BIND"))?;
            c.bind(HIGH + PAGE_SIZE, &ro, 0).map_err(failed("BIND"))?;
            c.bind(HIGH + 2 * PAGE_SIZE, &gone, 0).map_err(failed("BIND"))?;
            let other = c.queue(abi::QUEUE_COPY)?;
            let (queue, gate, fence, held) = (c.queue(kind)?, c.fence()?, c.fence()?, c.fence()?);
            // The engine knows both pages now.
            c.submit(queue, c.job().copy(DATA + 16, HIGH + PAGE_SIZE).copy(DATA + 16, HIGH + 2 * PAGE_SIZE).end(), &[], &[(fence, 1)]).map_err(failed("SUBMIT"))?;
            c.wait(&[(fence, 1)])?;
            c.unbind(HIGH + 2 * PAGE_SIZE, 1).map_err(failed("BIND of nothing"))?;
            c.submit(other, (0, 0), &[(gate, 1)], &[(held, 1)]).map_err(failed("SUBMIT"))?;
            c.submit(queue, wrong(&c, page), &[], &[(fence, 2)]).map_err(failed("SUBMIT"))?;
            c.submit(queue, (0, 0), &[], &[(fence, 3)]).map_err(failed("SUBMIT")).or_else(|e| if e.contains("REMOVED") { c.signal(fence, 3) } else { Err(e) })?;
            c.wait(&[(fence, 3), (held, 1)])?;
            soon("the loss told", || c.state().is_ok_and(|s| s.state != abi::DEVICE_WELL))?;
            is_lost(rig, &c, abi::DEVICE_FAULT, queue, page)?;
            check!(ro.get(0) == 0, "a job wrote through a binding to read");
            drawing.goes_on()?;
            // The program's other device is well.
            sister.works()?;
            let f = c.figures(rig.adapter)?;
            check!(f.resets == 1, "{} resets counted", f.resets);
            Ok(())
        };
        test().map_err(|e: String| alloc::format!("{what}: {e}"))?;
    }
    drawing.stop()?;
    kept.alone()
}

/// A job that hangs ends after two seconds, with its device.
pub fn hang_loses_one_device(rig: &Rig) -> TestResult {
    let kept = Kept::now();
    let drawing = Drawing::start(rig)?;
    for kind in KINDS {
        let program = Program::new()?;
        let (c, sister) = (Client::new(rig, &program)?, Client::new(rig, &program)?);
        let (queue, fence) = (c.queue(kind)?, c.fence()?);
        c.submit(queue, c.job().hang().end(), &[], &[(fence, 1)]).map_err(failed("SUBMIT"))?;
        c.submit(queue, c.job().hang().end(), &[], &[(fence, 2)]).map_err(failed("SUBMIT"))?;
        sched::sleep_ms(1000);
        check!(c.value(fence)? == 0 && c.state()?.state == abi::DEVICE_WELL, "a job was given up after a second");
        c.wait(&[(fence, 2)])?;
        soon("the loss told", || c.state().is_ok_and(|s| s.state != abi::DEVICE_WELL))?;
        is_lost(rig, &c, abi::DEVICE_HUNG, queue, 0)?;
        drawing.goes_on()?;
        sister.works()?;
        check!(c.figures(rig.adapter)?.resets == 1, "{} resets counted", c.figures(rig.adapter)?.resets);
    }
    drawing.stop()?;
    kept.alone()
}

/// A program that stops the engine three times in a minute loses all its
/// devices there and gets no new one; nobody else does.
pub fn three_resets(rig: &Rig) -> TestResult {
    let kept = Kept::now();
    let drawing = Drawing::start(rig)?;
    {
        let program = Program::new()?;
        let idle = Client::new(rig, &program)?;
        let (gate, held) = (idle.fence()?, idle.fence()?);
        idle.submit(idle.queue(abi::QUEUE_COMPUTE)?, (0, 0), &[(gate, 1)], &[(held, 1)]).map_err(failed("SUBMIT"))?;
        for i in 1..=3 {
            check!(idle.state()?.state == abi::DEVICE_WELL, "shut out after {} resets", i - 1);
            let c = Client::new(rig, &program)?;
            let fence = c.fence()?;
            c.submit(c.queue(abi::QUEUE_COPY)?, c.job().write(DATA, 1).end(), &[], &[(fence, 1)]).map_err(failed("SUBMIT"))?;
            c.wait(&[(fence, 1)])?;
            soon("the loss told", || c.state().is_ok_and(|s| s.state == abi::DEVICE_FAULT))?;
            c.program.close(c.handle);
        }
        soon("its other device lost", || idle.state().is_ok_and(|s| s.state != abi::DEVICE_WELL))?;
        idle.wait(&[(held, 1)])?;
        let again = Client::new(rig, &program).err().unwrap_or_default();
        check!(again.contains("ACCESS_DENIED"), "OPEN after three resets: {again:?}");
        check!(idle.figures(rig.adapter)?.resets == 3);
        // A new program is as good as any.
        Client::new(rig, &Program::new()?)?.works()?;
        drawing.goes_on()?;
    }
    drawing.stop()?;
    kept.alone()
}

/// An engine that cannot be started again, or does nothing once it was, is
/// given up; the other adapters are not concerned.
pub fn adapter_given_up() -> TestResult {
    let well = Rig::new(&TestCommands)?;
    let drawing = Drawing::start(&well)?;
    for how in [Break::Reset, Break::Empty, Break::Silent, Break::Dead] {
        let own = Own::new();
        let (engine, rig) = (own.engine.clone(), own.rig);
        let listed = || {
            let all = adapter::list();
            all.list[..all.count as usize].iter().any(|a| a.id == rig.adapter)
        };
        check!(listed());
        let (a, b) = (Client::new(&rig, &Program::new()?)?, Client::new(&rig, &Program::new()?)?);
        a.works()?;
        b.works()?;
        engine.break_down(how);
        let (gate, held, fence) = (b.fence()?, b.fence()?, a.fence()?);
        b.submit(b.queue(abi::QUEUE_GRAPHICS)?, (0, 0), &[(gate, 1)], &[(held, 1)]).map_err(failed("SUBMIT"))?;
        // (For `Dead` nothing faults: the engine only stands still.)
        a.submit(a.queue(abi::QUEUE_COMPUTE)?, a.job().write(DATA, 1).end(), &[], &[(fence, 1)]).map_err(failed("SUBMIT"))?;
        a.wait(&[(fence, 1)]).map_err(|e| alloc::format!("{how:?}: {e}"))?;
        b.wait(&[(held, 1)]).map_err(|e| alloc::format!("{how:?}: {e}"))?;
        soon("the adapter given up", || !listed())?;
        check!(b.state()?.state == abi::DEVICE_GONE, "{how:?}: a device's state is {}", b.state()?.state);
        let again = Client::new(&rig, &Program::new()?).err().unwrap_or_default();
        check!(again.contains("REMOVED"), "{how:?}: OPEN on a dead adapter: {again:?}");
        drawing.goes_on()?;
        engine.mend();
    }
    drawing.stop()
}

/// An engine that may still reach pages after they were taken away, when they
/// are unbound, bound over or go with their device: they are kept for ever,
/// and the adapter is given up.
pub fn pages_not_let_go() -> TestResult {
    type Taken = fn(&Client) -> TestResult;
    let ways: [Taken; 3] = [
        |c| c.unbind(DATA, 1).map_err(failed("BIND of nothing")),
        |c| c.bind(DATA, &c.memory(1)?, 0).map_err(failed("BIND")),
        |c| {
            c.program.close(c.handle);
            Ok(())
        },
    ];
    for (i, taken) in ways.into_iter().enumerate() {
        let own = Own::new();
        let kept = Kept::now();
        {
            let c = Client::new(&own.rig, &Program::new()?)?;
            let m = c.memory(1)?;
            c.bind(DATA, &m, abi::BIND_WRITE).map_err(failed("BIND"))?;
            own.engine.break_down(Break::Hold);
            taken(&c)?;
            soon("the adapter given up", || adapter::find(own.rig.adapter).is_some_and(|s| s.is_gone()))?;
        }
        soon("the program's device gone", || device::all().is_empty())?;
        check!(kept.others() >= 1, "way {i}: pages an engine may write to were freed");
        own.engine.mend();
    }
    Ok(())
}

/// One of an adapter's engines stops without a word while the others have
/// jobs all the time: it is noticed and started again, nobody is charged and
/// the job that waited runs.
pub fn engine_that_stops() -> TestResult {
    let kept = Kept::now();
    let own = Own::new();
    let (engine, rig) = (own.engine.clone(), own.rig);
    {
        let (a, b) = (Client::new(&rig, &Program::new()?)?, Client::new(&rig, &Program::new()?)?);
        let m = a.memory(1)?;
        a.bind(DATA, &m, abi::BIND_WRITE).map_err(failed("BIND"))?;
        let (queue, fence, busy) = (a.queue(abi::QUEUE_COMPUTE)?, a.fence()?, b.fence()?);
        let theirs = b.queue(abi::QUEUE_GRAPHICS)?;
        engine.break_down(Break::Stall);
        a.submit(queue, a.job().write(DATA, 9).end(), &[], &[(fence, 1)]).map_err(failed("SUBMIT"))?;
        let mut n = 0;
        soon("the engine started again", || {
            n += 1;
            let went = b.submit(theirs, b.job().wait(0x12_3400_0000, 0).end(), &[], &[(busy, n)]).is_ok();
            went && b.wait(&[(busy, n)]).is_ok() && a.value(fence) == Ok(1)
        })?;
        check!(m.get(0) == 9 && a.state()?.state == abi::DEVICE_WELL && b.state()?.state == abi::DEVICE_WELL);
        check!(a.figures(rig.adapter)?.resets == 0 && b.figures(rig.adapter)?.resets == 0, "a program was charged");
        // (The probe ends too.)
        sched::sleep_ms(200);
        a.works()?;
    }
    kept.alone()
}

/// A job is ended by another's reset, and the one behind it stops the engine
/// before the GPU thread has seen either: the engine is started again.
pub fn fault_behind_a_hang() -> TestResult {
    let kept = Kept::now();
    let own = Own::new();
    let (engine, rig) = (own.engine.clone(), own.rig);
    {
        let (a, b) = (Client::new(&rig, &Program::new()?)?, Client::new(&rig, &Program::new()?)?);
        let (queue, fence) = (a.queue(abi::QUEUE_GRAPHICS)?, a.fence()?);
        // The GPU thread is kept here meanwhile.
        gpu::later(Box::new(move || {
            sched::sleep_ms(HUNG_US / 1000 + 200);
            let _ = engine.reset();
            sched::sleep_ms(200);
        }));
        a.submit(queue, a.job().hang().end(), &[], &[(fence, 1)]).map_err(failed("SUBMIT"))?;
        a.submit(queue, a.job().write(DATA, 1).end(), &[], &[(fence, 2)]).map_err(failed("SUBMIT"))?;
        a.wait(&[(fence, 2)])?;
        soon("a reset for the fault", || a.figures(rig.adapter).is_ok_and(|f| f.resets == 1))?;
        check!(a.state()?.state != abi::DEVICE_WELL && b.state()?.state == abi::DEVICE_WELL);
        b.works()?;
    }
    kept.alone()
}

/// A fault is seen once its device has gone, and once its process has: the
/// engine is started again each time, and no account of the dead is left.
pub fn fault_of_the_gone() -> TestResult {
    let kept = Kept::now();
    let rig = Rig::new(&TestCommands)?;
    let slot = adapter::find(rig.adapter).ok_or("no adapter")?;
    {
        let program = Program::new()?;
        let c = Client::new(&rig, &program)?;
        c.queue(abi::QUEUE_GRAPHICS)?;
        let queue = device::all().iter().find(|d| d.pid == program.pid()).ok_or("no device")?.queues()[0].clone();
        let fails = || {
            let (queue, before) = (queue.clone(), slot.figures(program.pid()).resets);
            gpu::later(Box::new(move || queue.fail(Failure { state: abi::DEVICE_FAULT, address: 0, reset: true })));
            soon("a reset for the fault", || slot.figures(program.pid()).resets == before + 1)
        };
        program.close(c.handle);
        check!(!device::all().iter().any(|d| d.pid == program.pid()), "its device is still there");
        fails()?;
        program.end()?;
        check!(slot.figures(program.pid()).resets == 0, "an ended process has an account");
        fails()?;
        Program::new()?.end()?;
        check!(slot.figures(program.pid()).resets == 0, "an ended process has its account back");
    }
    kept.alone()
}

/// Two queues' jobs are seen in another order than they ended in: each
/// process has the time of its own.
pub fn time_of_each() -> TestResult {
    let own = Own::new();
    let slot = adapter::find(own.rig.adapter).ok_or("no adapter")?;
    let (a, b) = (Program::new()?, Program::new()?);
    let start = cpu::rdtsc();
    let at = |ms: u64| start + time::us_to_ticks(ms * 1000);
    // On one engine: b's until 4 ms, a's until 10, a's until 12.
    for (whose, end) in [(&a, 10), (&b, 4), (&a, 12)] {
        slot.job_ended(whose.pid(), 0, start, at(end));
    }
    let ms = |p: &Program| slot.figures(p.pid()).busy[0].div_ceil(100) / 100;
    check!((ms(&a), ms(&b)) == (12, 0), "{} and {} ms were counted", ms(&a), ms(&b));
    Ok(())
}

/// With no memory left a program takes away parts of what it has bound, as
/// many as would use up what the kernel keeps for itself, and a job faults:
/// the engine starts again, and nobody else loses anything.
pub fn short_of_memory(rig: &Rig) -> TestResult {
    const PAGES: u64 = 256;
    let kept = Kept::now();
    {
        let other = Client::new(rig, &Program::new()?)?;
        let (greedy, second) = (Program::new()?, Program::new()?);
        let c = Client::new(rig, &greedy)?;
        let big = c.memory(PAGES)?;
        // A part needs well over 128 bytes.
        let times = (pmm::stats().managed / 32 + (4 << 20)) / 128 / (PAGES / 2);
        for i in 0..times {
            c.bind(DATA + i * PAGES * PAGE_SIZE, &big, abi::BIND_WRITE).map_err(failed("BIND"))?;
        }
        let (queue, fence) = (c.queue(abi::QUEUE_GRAPHICS)?, c.fence()?);
        // Kept aside for the job's call, which needs 64 pages free.
        let mut used: Vec<u64> = (0..128).map_while(|_| pmm::alloc_frame_for_user()).collect();
        let mut hoard = Vec::new();
        for p in [&greedy, &second] {
            let h = Client::new(rig, p)?;
            for pages in [1024, 64, 1] {
                while let Ok(m) = h.memory(pages) {
                    hoard.push(m);
                }
            }
        }
        // What was promised to programs and not used yet is used now.
        while let Some(frame) = pmm::alloc_frame_for_user() {
            used.push(frame);
        }
        // Every second page: each leaves a part more.
        let (mut parts, mut wrong) = (0, None);
        for page in (1..times * PAGES).step_by(2) {
            match c.unbind(DATA + page * PAGE_SIZE, 1) {
                Ok(()) => parts += 1,
                Err(nt::INSUFFICIENT_RESOURCES) => {}
                Err(e) => wrong = Some(e),
            }
        }
        used.into_iter().for_each(pmm::free_frame);
        // Free, but promised: there is none for an engine.
        let mut promised = 0;
        while aspace::charge_pages(1).is_ok() {
            promised += 1;
        }
        check!(wrong.is_none(), "a part taken away: {}", nt::name(wrong.unwrap_or(0)));
        // (Something else may have given back a page meanwhile.)
        check!(parts < 1000, "{parts} parts were made with no memory left");
        check!(c.unbind(DATA, times * PAGES) == Ok(()), "whole bindings could not be taken away");
        c.submit(queue, c.job().write(DATA, 1).end(), &[], &[(fence, 1)]).map_err(failed("SUBMIT"))?;
        c.wait(&[(fence, 1)])?;
        soon("the loss told", || c.state().is_ok_and(|s| s.state == abi::DEVICE_FAULT))?;
        check!(gpu::memory::map_table().is_err(), "there is memory for an engine's page table");
        // (Long enough for a probe that is tried again.)
        sched::sleep_ms(300);
        check!(other.state()?.state == abi::DEVICE_WELL, "another program lost its device");
        let all = adapter::list();
        check!(all.list[..all.count as usize].iter().any(|a| a.id == rig.adapter), "the adapter was given up");
        aspace::uncharge_pages(promised);
        greedy.end()?;
        second.end()?;
        drop((c, big, hoard));
        other.works()?;
    }
    kept.alone()
}
