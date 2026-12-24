//! How long things live: exactly as long as they must.

use super::Make;
use super::rig::*;
use crate::sync::{Lock, Thread};
use crate::{Finished, Hold, Queue};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use opos_gputypes::*;
use opos_winabi::gpu::{QUEUE_COPY, QUEUE_GRAPHICS};

fn fill(to: &Buffer) -> Command {
    Command::FillBuffer { to: to.clone(), value: 3 }
}

fn copy_list(device: &crate::Device, hold: Hold, commands: impl IntoIterator<Item = Command>) -> Finished {
    let mut list = device.list(QUEUE_COPY, hold);
    commands.into_iter().for_each(|c| list.push(c));
    list.finish().unwrap()
}

/// A list and its runs hold what they use, and nothing else does.
pub fn held(make: Make) {
    let (device, watch) = watched(make);
    let queue = device.queue(QUEUE_COPY).unwrap();
    let gate = device.fence(0).unwrap();
    let buffer = device.buffer(4096).unwrap();
    let memory = Arc::downgrade(&buffer.memory);
    let list = copy_list(&device, Hold::Everything, [fill(&buffer)]);
    drop(buffer);
    assert!(memory.upgrade().is_some(), "the list holds it");
    queue.submit(&[&list], &[(&gate, 1)], &[]).unwrap();
    queue.submit(&[&list], &[(&gate, 2)], &[]).unwrap();
    drop(list);
    assert!(memory.upgrade().is_some(), "its runs hold it");
    gate.signal(2).unwrap();
    queue.idle().unwrap();
    assert!(memory.upgrade().is_none(), "nothing holds it any more");
    assert_eq!((watch.live(), *watch.ran.lock()), (0, 2));

    // By address alone, and through a pipeline: a whole draw's things.
    let r = Rig::new(make);
    let list = r.drawn(|_| {}).unwrap();
    let watch = r.watch.clone();
    let queue = r.device.queue(QUEUE_GRAPHICS).unwrap();
    queue.submit(&[&list], &[(&r.device.fence(0).unwrap(), 0)], &[]).unwrap();
    let pipeline = Arc::downgrade(&r.draw);
    drop((list, r));
    queue.idle().unwrap();
    assert!(pipeline.upgrade().is_none());
    drop(queue);
    watch.assert_over();
}

/// Lists that hold nothing: memory goes when the program lets go of it.
pub fn not_held(make: Make) {
    let (device, watch) = watched(make);
    let queue = device.queue(QUEUE_COPY).unwrap();
    let buffer = device.buffer(4096).unwrap();
    let memory = Arc::downgrade(&buffer.memory);
    let list = copy_list(&device, Hold::Nothing, [fill(&buffer)]);
    queue.submit(&[&list], &[], &[]).unwrap();
    queue.idle().unwrap();
    drop(buffer);
    assert!(memory.upgrade().is_none() && watch.live() == 0, "a list that holds nothing held memory");
    drop((list, queue, device));
    watch.assert_over();
}

/// What the views of a heap name lives through the runs that may read it.
pub fn views(make: Make) {
    let r = Rig::new(make);
    let queue = r.device.queue(QUEUE_GRAPHICS).unwrap();
    let gate = r.device.fence(0).unwrap();
    let list = r.drawn(|_| {}).unwrap();
    let picture = Arc::downgrade(&r.picture.memory);
    let Rig { device, watch, picture: texture, views, .. } = r;
    // A copy of the view names it too, in a heap the list does not use.
    let other = device.views(2).unwrap();
    other.copy(0, &views, 1, 1);
    assert_eq!(other.inner.named().len(), 1);
    // Not into another device's heap, where its address leads elsewhere.
    let foreign = watched(make).0.views(2).unwrap();
    foreign.copy(0, &views, 1, 1);
    assert_eq!(foreign.inner.named().len(), 0);
    queue.submit(&[&list], &[(&gate, 1)], &[]).unwrap();
    drop(texture);
    views.set(1, &ViewDesc::Null(Dimension::D2)).unwrap();
    assert!(picture.upgrade().is_some(), "a run holds what its views named");
    gate.signal(1).unwrap();
    queue.idle().unwrap();
    assert!(picture.upgrade().is_none(), "views hold nothing");
    // A run after that has nothing of it to hold.
    queue.submit(&[&list], &[], &[]).unwrap();
    queue.idle().unwrap();
    watch.assert_well();
    drop((list, queue, gate, device, views, other));
}

/// What was made from a device works after its last handle went.
pub fn outlives(make: Make) {
    let (device, watch) = watched(make);
    let (buffer, fence) = (device.buffer(100).unwrap(), device.fence(4).unwrap());
    let heap = device.samplers(1).unwrap();
    drop(device);
    // SAFETY: a byte of the buffer, which nobody else uses.
    unsafe {
        buffer.memory.cpu.write(9);
        assert_eq!(buffer.memory.cpu.read(), 9);
    }
    heap.set(0, &SAMPLER).unwrap();
    fence.signal(5).unwrap();
    assert_eq!(fence.value(), 5);
    drop((buffer, fence, heap));
    watch.assert_over();
}

/// Random schedules on three queues: at every run all it uses is there,
/// and once all is over only what the program has is left.
pub fn random(make: Make) {
    for hold in [Hold::Everything, Hold::Nothing] {
        for seed in 1..=6 {
            schedule(make, hold, seed);
        }
    }
}

/// A list with the memory it uses, for the test's own books.
struct Kept {
    list: Finished,
    buffers: Vec<Weak<Memory>>,
    /// Under `Hold::Nothing` the test does what a program must.
    own: Vec<Buffer>,
}

fn schedule(make: Make, hold: Hold, seed: u64) {
    let (device, watch) = watched(make);
    let mut n = Random(seed << 32 | 0x51);
    let gate = device.fence(0).unwrap();
    let done = device.fence(0).unwrap();
    let mut queues: Vec<Queue> = (0..3).map(|_| device.queue(QUEUE_COPY).unwrap()).collect();
    let mut buffers: Vec<Buffer> = Vec::new();
    let mut lists: Vec<Kept> = Vec::new();
    // Runs under `Hold::Nothing`: what they use is kept to the end.
    let mut running: Vec<Buffer> = Vec::new();
    let mut opened = 0;
    let mut marks = 0;
    for _ in 0..600 {
        match n.below(16) {
            0..4 => buffers.push(device.buffer(1 + n.below(3) as u64 * 4096).unwrap()),
            4..7 if !buffers.is_empty() => _ = buffers.swap_remove(n.below(buffers.len())),
            7..10 if !buffers.is_empty() => {
                let used: Vec<Buffer> = (0..1 + n.below(4)).map(|_| n.one(&buffers).clone()).collect();
                let words = |b: &Buffer| Buffer { size: 4 * (b.size / 4).max(1), ..b.clone() };
                let list = copy_list(&device, hold, used.iter().filter(|b| b.size >= 4).map(|b| fill(&words(b))));
                let buffers = used.iter().filter(|b| b.size >= 4).map(|b| Arc::downgrade(&b.memory)).collect();
                lists.push(Kept { list, buffers, own: if hold == Hold::Nothing { used } else { Vec::new() } });
            }
            10..13 if !lists.is_empty() => {
                let some: Vec<&Kept> = (0..1 + n.below(3)).map(|_| n.one(&lists)).collect();
                running.extend(some.iter().flat_map(|k| k.own.iter().cloned()));
                // Behind what another queue will have done, or the program.
                let wait = if n.below(2) == 0 { (&gate, opened + n.below(2) as u64) } else { (&done, 0) };
                let runs: Vec<&Finished> = some.iter().map(|k| &k.list).collect();
                n.one(&queues).submit(&runs, &[wait], &[]).unwrap();
            }
            13 if !lists.is_empty() => _ = lists.swap_remove(n.below(lists.len())),
            14 => {
                opened += 1;
                gate.signal(opened).unwrap();
            }
            15 => {
                // A queue goes with its work still to do; what it had to
                // signal comes all the same.
                marks += 1;
                let i = n.below(3);
                queues[i].submit(&[], &[], &[(&done, marks)]).unwrap();
                queues[i] = device.queue(QUEUE_COPY).unwrap();
                opened += 1;
                gate.signal(opened).unwrap();
                assert_eq!(done.wait(marks, 100_000_000), Ok(true));
            }
            _ => {}
        }
        watch.assert_well();
    }
    gate.signal(opened + 1).unwrap();
    for q in &queues {
        q.idle().unwrap();
    }
    // Looks after every queue, those that went too: they are over soon.
    let mut left = 1000;
    let expected = |buffers: &[Buffer], lists: &[Kept], running: &[Buffer]| {
        let mut all: Vec<usize> = buffers.iter().chain(running).chain(lists.iter().flat_map(|k| &k.own)).map(|b| Arc::as_ptr(&b.memory) as usize).collect();
        if hold == Hold::Everything {
            all.extend(lists.iter().flat_map(|k| &k.buffers).map(|w| w.as_ptr() as usize));
        }
        all.sort_unstable();
        all.dedup();
        all.len()
    };
    while watch.live() != expected(&buffers, &lists, &running) && left > 0 {
        left -= 1;
        assert_eq!(gate.wait(u64::MAX, 10_000), Ok(false));
        drop(device.queue(QUEUE_COPY).unwrap());
    }
    assert_eq!(watch.live(), expected(&buffers, &lists, &running), "seed {seed}");
    assert!(lists.iter().flat_map(|k| &k.buffers).all(|w| w.upgrade().is_some()));
    drop((lists, buffers, running, queues, gate, done, device));
    watch.assert_over();
}

/// Lists recorded on sixteen threads at once, over the same things, and
/// submitted to the same queue.
pub fn threads(make: Make) {
    let rig = Arc::new(Rig::new(make));
    let queue = rig.device.queue(QUEUE_GRAPHICS).unwrap();
    let wrong: Arc<Lock<Vec<Error>>> = Arc::default();
    let threads: Vec<Thread> = (0..16)
        .map(|i| {
            let (rig, queue, wrong) = (rig.clone(), queue.clone(), wrong.clone());
            let work = move || {
                for turn in 0..25 {
                    let result = recorded(&rig, &queue, i, turn);
                    wrong.lock().extend(result.err());
                }
            };
            Thread::start(work).unwrap()
        })
        .collect();
    drop(threads);
    queue.idle().unwrap();
    let wrong = core::mem::take(&mut *wrong.lock());
    assert!(wrong.is_empty(), "{wrong:?}");
    assert_eq!(*rig.watch.ran.lock(), 16 * 25);
    rig.watch.assert_well();
    let watch = rig.watch.clone();
    drop((rig, queue));
    watch.assert_over();
}

fn recorded(rig: &Rig, queue: &Queue, thread: u32, turn: u32) -> Result<(), Error> {
    let own = rig.device.buffer(4096)?;
    let heap = rig.device.views(4)?;
    heap.copy(0, &rig.views, 0, 4);
    let list = rig.drawn(|l| {
        l.push(Command::Heaps { views: heap.address(), samplers: rig.samplers.address() });
        for i in 0..100 {
            l.root(false, 4, &[thread, turn, i]);
            l.push(DRAW);
        }
        l.push(fill(&own));
    })?;
    // A mistake of one thread is its own.
    if rig.one(DRAW).is_ok() {
        return Err(Error::Invalid("a draw without a pipeline passed"));
    }
    rig.views.set(4 + thread % 4, &ViewDesc::Null(Dimension::D2))?;
    queue.submit(&[&list], &[], &[])
}

/// Memory and fences of one device used by another.
pub fn shared(make: Make) {
    let ((one, first), (two, second)) = (watched(make), watched(make));
    let buffer = one.buffer(8192).unwrap();
    let section = buffer.memory.handle;
    let seen = two.import(section, 8192, true).unwrap();
    // SAFETY: both mappings are of the same 8192 bytes, used here alone.
    unsafe {
        buffer.memory.cpu.add(5000).write(77);
        assert_eq!(seen.cpu.add(5000).read(), 77);
    }
    drop(buffer);
    // SAFETY: the second mapping is there while `seen` is.
    assert_eq!(unsafe { seen.cpu.add(5000).read() }, 77);
    let queue = two.queue(QUEUE_COPY).unwrap();
    let list = copy_list(&two, Hold::Everything, [fill(&Buffer { memory: seen, offset: 0, size: 8192 })]);
    let there = two.fence(0).unwrap();
    queue.submit(&[&list], &[], &[(&there, 1)]).unwrap();
    assert_eq!(there.wait(1, 100_000_000), Ok(true));
    assert!(two.import(section, 1 << 40, true).is_err());
    // The device's own memory once more: two memories, each by itself.
    let own = two.buffer(4096).unwrap();
    let again = two.import(own.memory.handle, 100, false).unwrap();
    assert!(again.address != own.memory.address && again.size == 4096);
    let filled = || copy_list(&two, Hold::Nothing, [fill(&own)]);
    filled();
    drop(again);
    filled();
    assert!(two.import(section, 0, true).is_err());
    drop((one, two, queue, list, there, own));
    first.assert_over();
    second.assert_over();
}

/// Memory that finished work still holds is given back when there is no
/// other.
pub fn given_back(make: Make) {
    type Makes = fn(&crate::Device) -> Result<(), Error>;
    let (device, watch) = watched(make);
    let queue = device.queue(QUEUE_COPY).unwrap();
    let makes: [Makes; 5] = [
        |d| d.memory(1).map(drop),
        |d| d.views(1).map(drop),
        |d| d.samplers(1).map(drop),
        |d| d.list(QUEUE_COPY, Hold::Everything).finish().map(drop),
        |d| d.compute(&ComputeDesc { shader: super::shaders::compute([8, 8, 1]) }).map(drop),
    ];
    for make in makes {
        let list = copy_list(&device, Hold::Everything, [fill(&device.buffer(4096).unwrap())]);
        let (gate, over) = (device.fence(0).unwrap(), device.fence(0).unwrap());
        queue.submit(&[&list], &[(&gate, 1)], &[]).unwrap();
        // Behind it, so that the queue's own signal has come too.
        queue.submit(&[], &[], &[(&over, 1)]).unwrap();
        drop(list);
        gate.signal(1).unwrap();
        assert_eq!(over.wait(1, 100_000_000), Ok(true));
        *watch.room.lock() = Some(1);
        assert_eq!((watch.live(), make(&device)), (1, Ok(())));
        *watch.room.lock() = None;
    }
    *watch.room.lock() = Some(0);
    assert_eq!(makes.map(|make| make(&device)), [Err(Error::NoMemory); 5]);
    drop((queue, device));
    watch.assert_over();
}
