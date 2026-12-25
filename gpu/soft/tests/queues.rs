//! Queues: their order, waiting for each other, and their end.

mod common;

use common::*;
use opos_gpu::{Device, Fence, Finished, Hold, Queue};
use opos_gputypes::*;
use opos_shader::{Bin, Op, Place};
use opos_winabi::gpu::{QUEUE_COMPUTE, QUEUE_GRAPHICS};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A list that makes a word `word * times + add`, not in one step.
fn step(device: &Device, kind: u32, word: &Buffer, times: i32, add: i32) -> Finished {
    let mut b = compute([1; 3], 0);
    let (zero, times, add) = (b.i32(0), b.i32(times), b.i32(add));
    let v = b.one(Op::Load { from: Place::Root(0), at: zero });
    let v = b.bin(Bin::Mul, v, times);
    let v = b.bin(Bin::Add, v, add);
    b.op(0, Op::Store { to: Place::Root(0), at: zero, values: [v; 4], count: 1 });
    dispatch(device, kind, b.finish().unwrap(), word, [1; 3])
}

fn dispatch(device: &Device, kind: u32, shader: opos_shader::Shader, word: &Buffer, groups: [u32; 3]) -> Finished {
    let pipeline = device.compute(&ComputeDesc { shader: shader.into() }).unwrap();
    let mut list = device.list(kind, Hold::Everything);
    list.push(Command::Pipeline(pipeline));
    list.root(true, 0, &halves(word));
    list.push(Command::Dispatch { groups });
    list.finish().unwrap()
}

#[test]
fn two_queues_in_turn() {
    const TURNS: u64 = 2000;
    let rig = Rig::new();
    let other = rig.device.queue(QUEUE_COMPUTE).unwrap();
    let word = rig.words(&[1]);
    let fence = rig.fence();
    let (mine, theirs) = (step(&rig.device, QUEUE_GRAPHICS, &word, 3, 1), step(&rig.device, QUEUE_COMPUTE, &word, 5, 2));
    // All of one queue's work first, so that only the fence orders them.
    for (queue, list, first) in [(&other, &theirs, 1), (&rig.queue, &mine, 0)] {
        for turn in 0..TURNS {
            let at = turn * 2 + first;
            queue.submit(&[list], &[(&fence, at)], &[(&fence, at + 1)]).unwrap();
        }
    }
    assert!(fence.wait(TURNS * 2, 600_000_000).unwrap(), "stuck at {}", fence.value());
    let want = (0..TURNS).fold(1_u32, |v, _| v.wrapping_mul(3).wrapping_add(1).wrapping_mul(5).wrapping_add(2));
    assert_eq!(read_words(&word), [want]);
}

/// Jobs on eight queues that wait for random earlier ones: each writes when
/// it ran, by a common counter.
#[test]
fn random_graphs() {
    const JOBS: usize = 400;
    let rig = Rig::new();
    let mut r = Random(1);
    let queues: Vec<Queue> = (0..8).map(|_| rig.device.queue(QUEUE_COMPUTE).unwrap()).collect();
    let fences: Vec<Fence> = queues.iter().map(|_| rig.fence()).collect();
    let words = rig.words(&vec![0; JOBS + 1]); // the counter, then each job's turn
    let mut b = compute([1; 3], 0);
    let (zero, one) = (b.i32(0), b.i32(1));
    let turn = b.one(Op::Atomic { op: opos_shader::AtomicOp::Add, on: Place::Root(0), at: zero, value: one, compare: None });
    let at = b.one(Op::RootWord(2));
    b.op(0, Op::Store { to: Place::Root(0), at, values: [turn; 4], count: 1 });
    let pipeline = rig.device.compute(&ComputeDesc { shader: b.finish().unwrap().into() }).unwrap();
    // The queue and its value of each job, and what it waits for.
    let mut jobs: Vec<(usize, u64)> = Vec::new();
    let mut before: Vec<(usize, usize)> = Vec::new();
    for job in 0..JOBS {
        let queue = r.below(8) as usize;
        let value = jobs.iter().filter(|j| j.0 == queue).count() as u64 + 1;
        before.extend(jobs.iter().rposition(|j| j.0 == queue).map(|last| (last, job)));
        let waits: Vec<usize> = (0..r.below(4)).filter(|_| job > 0).map(|_| r.below(job as u32) as usize).collect();
        before.extend(waits.iter().map(|&w| (w, job)));
        let mut list = rig.device.list(QUEUE_COMPUTE, Hold::Everything);
        list.push(Command::Pipeline(pipeline.clone()));
        list.root(true, 0, &halves(&words));
        list.root(true, 2, &[job as u32 * 4 + 4]);
        list.push(Command::Dispatch { groups: [1; 3] });
        let waits: Vec<_> = waits.iter().map(|&w| (&fences[jobs[w].0], jobs[w].1)).collect();
        queues[queue].submit(&[&list.finish().unwrap()], &waits, &[(&fences[queue], value)]).unwrap();
        jobs.push((queue, value));
    }
    queues.iter().for_each(|q| q.idle().unwrap());
    let words = read_words(&words);
    assert_eq!(words[0] as usize, JOBS);
    for (first, then) in before {
        assert!(words[first + 1] < words[then + 1], "job {then} ran before {first}, which it waits for");
    }
}

/// Submitting does not wait, and lists of one call run in order.
#[test]
fn submitting_goes_on() {
    let rig = Rig::new();
    let (word, fence) = (rig.words(&[1]), rig.fence());
    let [a, b] = [(3, 1), (5, 2)].map(|(times, add)| step(&rig.device, QUEUE_GRAPHICS, &word, times, add));
    rig.queue.submit(&[&a, &b, &a], &[(&fence, 1)], &[]).unwrap();
    rig.queue.submit(&[&b], &[], &[(&fence, 2)]).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(read_words(&word), [1], "it ran before its fence");
    fence.signal(1).unwrap();
    rig.queue.idle().unwrap();
    assert_eq!((read_words(&word)[0], fence.value()), ((((1 * 3 + 1) * 5 + 2) * 3 + 1) * 5 + 2, 2));
}

/// A back end's queue that goes while it waits, and while it works: it stops,
/// and everything it was to signal is signalled.
#[test]
fn a_queue_that_is_dropped() {
    let system = opos_gpu::host::system();
    let adapter = opos_gpu::adapters().pop().unwrap();
    let back = opos_soft::backend(system.clone(), &adapter).unwrap();
    let device = Device::over(system.clone(), back.clone());
    let word = device.buffer(4).unwrap();
    let fence = system.fence(0).unwrap();
    let at = |value| opos_gputypes::backend::Point { fence, value };
    // Waits for what never comes, with another behind it.
    let queue = back.queue(QUEUE_COMPUTE).unwrap();
    queue.submit(&[], &[at(100)], &[at(1)]).unwrap();
    queue.submit(&[], &[], &[at(2)]).unwrap();
    drop(queue);
    assert_eq!(system.value(fence), 2);
    // Four thousand million groups would take hours.
    let mut b = compute([1; 3], 0);
    let (zero, one) = (b.i32(0), b.i32(1));
    b.op(1, Op::Atomic { op: opos_shader::AtomicOp::Add, on: Place::Root(0), at: zero, value: one, compare: None });
    let shader = Arc::new(b.finish().unwrap());
    let code = back.code(&shader).unwrap();
    let pipeline = back.compute(&ComputeDesc { shader }, &code).unwrap();
    let [low, high] = halves(&word);
    let mut words = [0; 16];
    (words[0], words[1]) = (low, high);
    let endless = [Command::Pipeline(pipeline), Command::Root { compute: true, first: 0, count: 2, words }, Command::Dispatch { groups: [65535, 65535, 1] }];
    let list = back.translate(QUEUE_COMPUTE, &endless).unwrap();
    let queue = back.queue(QUEUE_COMPUTE).unwrap();
    queue.submit(&[list], &[], &[at(3)]).unwrap();
    let start = Instant::now();
    while read_words(&word)[0] == 0 {
        assert!(start.elapsed() < Duration::from_secs(30), "it never began");
        std::thread::yield_now();
    }
    drop(queue);
    assert_eq!(system.value(fence), 3);
    let after = read_words(&word);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(read_words(&word), after, "it still runs");
    system.close_fence(fence);
}

/// Lists recorded and submitted on eight threads, each with a queue.
#[test]
fn many_threads() {
    let rig = Rig::new();
    std::thread::scope(|s| {
        for thread in 0..8 {
            let device = rig.device.clone();
            s.spawn(move || {
                let queue = device.queue(QUEUE_COMPUTE).unwrap();
                let word = device.buffer(4).unwrap();
                write(&word, &[1, 0, 0, 0]);
                for _ in 0..40 {
                    queue.submit(&[&step(&device, QUEUE_COMPUTE, &word, 3, thread)], &[], &[]).unwrap();
                }
                queue.idle().unwrap();
                assert_eq!(read_words(&word), [(0..40).fold(1_u32, |v, _| v.wrapping_mul(3).wrapping_add(thread as u32))]);
            });
        }
    });
}

/// A list that holds nothing leaves its memory to the program.
#[test]
fn a_list_keeps_no_memory() {
    let rig = Rig::new();
    let [a, b] = [0; 2].map(|_| rig.words(&[1, 2, 3, 4]));
    let texture = rig.texture(flat(Format::R32Uint, 4, 1, usage::TARGET));
    let area = Area { x0: 0, y0: 0, z0: 0, x1: 4, y1: 1, z1: 1 };
    let mut list = rig.device.list(QUEUE_GRAPHICS, Hold::Nothing);
    list.push(Command::CopyBuffer { from: a.clone(), to: b.clone() });
    list.push(Command::Barrier { buffer: Some(b.clone()), texture: None, before: Use::CopyTo, after: Use::CopyFrom });
    list.push(Command::Upload { from: b.clone(), row: 16, slice: 16, to: part(&texture, 0, 0, 0), area });
    list.push(Command::Barrier { buffer: None, texture: Some(texture.clone()), before: Use::CopyTo, after: Use::Target });
    list.push(Command::ClearColor { target: attach(&texture), color: [9.0; 4], areas: vec![[1, 0, 2, 1]] });
    let list = list.finish().unwrap();
    for memory in [&a.memory, &b.memory, &texture.memory] {
        assert_eq!(Arc::strong_count(memory), 1);
    }
    rig.queue.submit(&[&list], &[], &[]).unwrap();
    rig.queue.idle().unwrap();
    assert_eq!((0..4).map(|x| texel(&texture, x, 0)[0]).collect::<Vec<_>>(), [1, 9, 3, 4]);
}
