//! Memory and addresses.

use super::rig::{Client, DATA, KINDS, Kept, Memory, Nothing, Program, Random, Rig, failed, leaves_nothing, make};
use super::{TestCommands, check};
use crate::gpu::share::{Kind, Share};
use crate::gpu::test::TestSpace;
use crate::gpu::{abi, adapter, device, memory};
use crate::mm::{PAGE_SIZE, pmm};
use crate::ntstatus as nt;
use crate::tests::TestResult;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// The software adapter is always there: it has memory, shared by handle,
/// and fences, but no addresses and no queues.
pub fn software_adapter() -> TestResult {
    let all = adapter::list();
    let software = all.list[..all.count as usize].last().ok_or("no adapter")?;
    check!(software.kind == abi::KIND_SOFTWARE && software.queues == [0; 3] && software.units >= 1 && software.address_bits == 47);
    check!(software.memory == memory::limit() && software.name[0] != 0 && software.name[63] == 0);
    leaves_nothing(|| {
        let kept = Kept::now();
        let (a, b) = (Program::new()?, Program::new()?);
        let h = a.open()?;
        check!(make(&a, h, 1).err() == Some(nt::INVALID_DEVICE_STATE), "MEMORY before OPEN");
        let open = abi::OpenAdapter { id: software.id, reserved: 0 };
        let opened: abi::Adapter = a.call(h, abi::OPEN, &open).map_err(failed("OPEN"))?;
        check!(opened.id == software.id && opened.kind == abi::KIND_SOFTWARE);
        check!(a.call::<_, abi::Adapter>(h, abi::OPEN, &open).err() == Some(nt::INVALID_DEVICE_STATE), "OPEN twice");
        let m = make(&a, h, 3).map_err(failed("MEMORY"))?;
        check!((0..3 * 512).all(|i| m.get(i) == 0), "new memory is not zero");
        check!(memory::used(software.id, a.pid()) == 3 * PAGE_SIZE && memory::used(software.id, b.pid()) == 0);
        // It lasts as long as somebody has it, and the frames are the same.
        let of_b = a.share(m.handle, &b)?;
        m.set(600, 42);
        let frames = Vec::from(m.frames());
        drop(m);
        a.end()?;
        let (section, same) = memory::memory_of(&b.process, of_b, true).map_err(failed("shared memory"))?;
        check!(*same == *frames && section.size == 3 * PAGE_SIZE && kept.others() == 1);
        drop((section, same));
        b.close(of_b);
        check!(kept.others() == 0, "memory nobody has is still there");

        let h = b.open()?;
        b.call::<_, abi::Adapter>(h, abi::OPEN, &open).map_err(failed("OPEN"))?;
        let m = make(&b, h, 1).map_err(failed("MEMORY"))?;
        let bind = abi::Bind { address: DATA, size: PAGE_SIZE, memory: m.handle, offset: 0, flags: 0, reserved: 0 };
        check!(b.call::<_, Nothing>(h, abi::BIND, &bind).err() == Some(nt::NOT_SUPPORTED), "BIND on the software adapter");
        check!(b.call::<_, abi::QueueId>(h, abi::QUEUE, &abi::NewQueue { kind: 0, priority: 0 }).err() == Some(nt::NOT_SUPPORTED), "QUEUE");
        let state: abi::DeviceState = b.call(h, abi::STATE, &Nothing).map_err(failed("STATE"))?;
        check!(state.state == abi::DEVICE_WELL);
        Ok(())
    })
}

/// Pages are given back when the last of the handle, the binding and the
/// program's view goes; a binding is replaced, and cut in pieces.
pub fn let_go(rig: &Rig) -> TestResult {
    leaves_nothing(|| {
        let c = Client::new(rig, &Program::new()?)?;
        let kept = Kept::now(); // the commands'
        let made = || kept.others();
        for _ in 0..3 {
            let m = c.memory(16)?;
            c.bind(DATA, &m, abi::BIND_WRITE).map_err(failed("BIND"))?;
            c.program.close(m.handle);
            drop(m);
            check!(made() == 1, "closing the handle freed memory that is bound");
            // Cut: pages 0 to 3, 8 to 11 and then 4 to 15 are taken away.
            c.unbind(DATA, 4).map_err(failed("BIND of nothing"))?;
            c.unbind(DATA + 8 * PAGE_SIZE, 4).map_err(failed("BIND of nothing"))?;
            check!(made() == 1, "a part of a binding is gone, and all its memory");
            c.unbind(DATA + 4 * PAGE_SIZE, 12).map_err(failed("BIND of nothing"))?;
            check!(made() == 0, "memory nobody has is still there");
        }
        // Replaced by other memory, which a job then sees.
        let (first, second) = (c.memory(1)?, c.memory(1)?);
        (first.set(0, 1), second.set(0, 2));
        let out = c.memory(1)?;
        c.bind(DATA + (1 << 32), &out, abi::BIND_WRITE).map_err(failed("BIND"))?;
        let fence = c.fence()?;
        let queues = [c.queue(KINDS[0])?, c.queue(KINDS[1])?, c.queue(KINDS[2])?];
        let mut n = 0;
        for m in [&first, &second, &first] {
            c.bind(DATA, m, 0).map_err(failed("BIND over what is bound"))?;
            for q in queues {
                n += 1;
                c.submit(q, c.job().copy(DATA + (1 << 32), DATA).end(), &[], &[(fence, n)]).map_err(failed("SUBMIT"))?;
                c.wait(&[(fence, n)])?;
                check!(out.get(0) == m.get(0), "an engine read {} where {} is bound", out.get(0), m.get(0));
            }
        }
        Ok(())
    })
}

/// A program closes memory that a job, which waits, will use.
pub fn closed_under_a_job(rig: &Rig) -> TestResult {
    leaves_nothing(|| {
        let c = Client::new(rig, &Program::new()?)?;
        let (m, out) = (c.memory(1)?, c.memory(1)?);
        m.set(3, 0x1234);
        c.bind(DATA, &m, 0).map_err(failed("BIND"))?;
        c.bind(DATA + PAGE_SIZE, &out, abi::BIND_WRITE).map_err(failed("BIND"))?;
        let (queue, gate, fence) = (c.queue(abi::QUEUE_COPY)?, c.fence()?, c.fence()?);
        c.submit(queue, c.job().copy(DATA + PAGE_SIZE, DATA + 24).end(), &[(gate, 1)], &[(fence, 1)]).map_err(failed("SUBMIT"))?;
        c.program.close(m.handle);
        drop(m);
        // Others take what is free meanwhile, and write it full.
        let others: Vec<Memory> = (0..32).map(|_| c.memory(4)).collect::<Result<_, String>>()?;
        others.iter().for_each(|o| (0..4 * 512).for_each(|i| o.set(i, u64::MAX)));
        // Its fences closed too: the job keeps them.
        let raise = crate::gpu::fence_of(&c.program.process, gate).map_err(failed("the gate"))?;
        c.program.close(gate);
        raise.signal(1).map_err(failed("SIGNAL"))?;
        c.wait(&[(fence, 1)])?;
        check!(out.get(0) == 0x1234, "the job read {:#x} of memory that was closed", out.get(0));
        Ok(())
    })
}

/// 3000 random BINDs of three sections in a window of 700 pages, some of
/// them wrong: the engine's page tables hold what a plain list says.
pub fn like_a_model() -> TestResult {
    const PAGES: usize = 700;
    /// The window lies across the border of two tables.
    const BASE: u64 = (1 << 39) - 300 * PAGE_SIZE;
    let rig = Rig::new(&TestCommands)?;
    leaves_nothing(|| {
        let c = Client::new(&rig, &Program::new()?)?;
        let space = {
            let d = device::all().into_iter().find(|d| d.pid == c.program.pid()).ok_or("no device")?;
            TestSpace::of(&d.space().map_err(failed("its addresses"))?).ok_or("another engine's addresses")?
        };
        let commands = space.frames().len();
        let sections = [c.memory(1)?, c.memory(64)?, c.memory(300)?];
        let mut model = vec![0u64; PAGES];
        let mut random = Random(0xD1B5_4A32_D192_ED03);
        for step in 0..3000 {
            let m = &sections[random.below(3)];
            let all = m.frames().len();
            let (offset, at) = (random.below(all + 1), random.below(PAGES));
            let pages = 1 + random.below(all.min(PAGES - at));
            let remove = random.below(3) == 0;
            let how = abi::Bind {
                address: BASE + at as u64 * PAGE_SIZE,
                size: pages as u64 * PAGE_SIZE,
                memory: if remove { 0 } else { m.handle },
                offset: if remove { 0 } else { offset as u64 * PAGE_SIZE },
                flags: if remove { 0 } else { random.below(4) as u32 },
                reserved: 0,
            };
            let right = remove || offset + pages <= all;
            check!(c.tell(abi::BIND, &how) == if right { Ok(()) } else { Err(nt::INVALID_PARAMETER) }, "BIND {step}: page {at}, {pages} pages from {offset} of {all}");
            if right {
                (0..pages).for_each(|i| model[at + i] = if remove { 0 } else { m.frames()[offset + i] });
            }
            if step % 50 == 0 || step == 2999 {
                let there: Vec<_> = space.frames().into_iter().filter(|(a, _)| (BASE..BASE + PAGES as u64 * PAGE_SIZE).contains(a)).collect();
                let want: Vec<_> = model.iter().enumerate().filter(|(_, f)| **f != 0).map(|(i, f)| (BASE + i as u64 * PAGE_SIZE, *f)).collect();
                check!(there == want, "after BIND {step}: {} pages bound, not {}", there.len(), want.len());
            }
        }
        c.unbind(BASE, PAGES as u64).map_err(failed("BIND of nothing"))?;
        check!(space.frames().len() == commands, "pages are bound that were taken away");
        Ok(())
    })
}

/// Two programs ask for all the memory there is, and more: they are refused
/// before the machine has none left, and it comes back.
pub fn without_end() -> TestResult {
    let rig = Rig::new(&TestCommands)?;
    leaves_nothing(|| {
        let programs = [Client::new(&rig, &Program::new()?)?, Client::new(&rig, &Program::new()?)?];
        for (pages, least) in [(4096, 4), (64, 0)] {
            let mut kept = Vec::new();
            for (whose, c) in programs.iter().enumerate() {
                let before = kept.len();
                let refused = loop {
                    match make(&c.program, c.handle, pages) {
                        Ok(m) => kept.push((whose, m)),
                        Err(e) => break e,
                    }
                };
                check!([nt::NO_MEMORY, nt::INSUFFICIENT_RESOURCES, nt::COMMITMENT_LIMIT].contains(&refused), "memory without end: {}", nt::name(refused));
                check!((kept.len() - before) as u64 * pages * PAGE_SIZE <= memory::limit(), "a program has more than its limit");
            }
            check!(kept.len() >= least, "only {} times {pages} pages were given", kept.len());
            let left = pmm::stats();
            check!(left.free > left.managed / 32, "{} KB of {} KB are left free", left.free >> 10, left.managed >> 10);
            for (whose, m) in kept {
                programs[whose].program.close(m.handle);
            }
            // It is there again: programs start.
            Program::new()?.open()?;
        }
        Ok(())
    })
}

/// A program has its limit of bindings for all its devices together; what
/// is bound as a whole can be taken away even then.
pub fn bindings_without_end() -> TestResult {
    let rig = Rig::new(&TestCommands)?;
    let kept = Kept::now();
    {
        let program = Program::new()?;
        let (c, sister, other) = (Client::new(&rig, &program)?, Client::new(&rig, &program)?, Client::new(&rig, &Program::new()?)?);
        let (m, theirs) = (c.memory(3)?, other.memory(1)?);
        // All but one, as if they were bound (in small lists: the heap's).
        let mut rest = vec![Vec::new()];
        while let Ok(share) = Share::new(program.pid(), Kind::Binding) {
            if rest.last().is_none_or(|l| l.len() == 128) {
                rest.push(Vec::with_capacity(128));
            }
            rest.last_mut().ok_or("no list")?.push(share);
        }
        rest.last_mut().ok_or("no list")?.pop();
        check!(c.bind(DATA, &m, 0) == Ok(()), "the last binding");
        check!(sister.bind(DATA, &m, 0) == Err(nt::INSUFFICIENT_RESOURCES), "one more than the limit, on another device");
        check!(c.unbind(DATA + PAGE_SIZE, 1) == Err(nt::INSUFFICIENT_RESOURCES), "a binding in two parts, past the limit");
        check!(other.bind(DATA, &theirs, 0) == Ok(()), "another program's binding was refused");
        check!(c.unbind(DATA, 3) == Ok(()) && sister.bind(DATA, &m, 0) == Ok(()), "a binding taken away is not given back");
    }
    kept.alone()
}
