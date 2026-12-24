//! Order, waits, and devices that are lost.

use super::Make;
use super::rig::*;
use crate::sync::Thread;
use crate::{Fence, Finished};
use alloc::vec::Vec;
use opos_gputypes::*;
use opos_winabi::gpu::{DEVICE_HUNG, DeviceState, QUEUE_COPY, QUEUE_GRAPHICS};

const LONG: i64 = 300_000_000; // thirty seconds: a test that waits so long fails

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreateEvent(out: *mut usize, access: u32, oa: usize, kind: u32, set: u8) -> i32;
    fn NtWaitForSingleObject(h: usize, alertable: u8, timeout: *const i64) -> i32;
    fn NtClose(h: usize) -> i32;
}

/// More points than one call to a back end takes; signals in order.
pub fn in_order(make: Make) {
    let r = Rig::new(make);
    let list = r.list(QUEUE_COPY, |l| l.push(Command::FillBuffer { to: r.cut(0, 4), value: 0 })).unwrap();
    let queue = r.device.queue(QUEUE_COPY).unwrap();
    let fences: Vec<Fence> = (0..40).map(|_| r.device.fence(0).unwrap()).collect();
    let (gates, ends) = fences.split_at(20);
    let points = |f: &'static dyn Fn(usize) -> u64, of: &[Fence]| of.iter().cloned().enumerate().map(|(i, x)| (x, f(i))).collect::<Vec<_>>();
    let (wait, signal) = (points(&|i| i as u64 + 1, gates), points(&|_| 1, ends));
    fn as_refs(p: &[(Fence, u64)]) -> Vec<(&Fence, u64)> {
        p.iter().map(|(f, v)| (f, *v)).collect()
    }
    queue.submit(&[&list, &list], &as_refs(&wait), &as_refs(&signal)).unwrap();
    // The one behind waits for nothing but its turn.
    let last = r.device.fence(0).unwrap();
    queue.submit(&[&list], &[], &[(&last, 9)]).unwrap();
    for (gate, value) in &wait {
        assert_eq!((last.value(), *r.watch.ran.lock()), (0, 0));
        gate.signal(*value).unwrap();
    }
    assert_eq!(last.wait(9, LONG), Ok(true));
    assert!(ends.iter().all(|e| e.value() == 1));
    assert_eq!(*r.watch.ran.lock(), 3);
    // Only signals, only waits, nothing at all.
    queue.submit(&[], &[], &[(&last, 10)]).unwrap();
    queue.submit(&[], &[(&last, 10)], &[]).unwrap();
    queue.submit(&[], &[], &[]).unwrap();
    queue.idle().unwrap();
    assert_eq!(last.value(), 10);
    r.watch.assert_well();
}

/// Two queues that wait for each other in turn.
pub fn each_other(make: Make) {
    let (device, watch) = watched(make);
    let (a, b) = (device.queue(QUEUE_COPY).unwrap(), device.queue(QUEUE_GRAPHICS).unwrap());
    let (ping, pong) = (device.fence(0).unwrap(), device.fence(0).unwrap());
    for turn in 1..=200 {
        a.submit(&[], &[(&pong, turn - 1)], &[(&ping, turn)]).unwrap();
        b.submit(&[], &[(&ping, turn)], &[(&pong, turn)]).unwrap();
    }
    assert_eq!(pong.wait(200, LONG), Ok(true));
    a.idle().unwrap();
    b.idle().unwrap();
    drop((a, b, ping, pong, device));
    watch.assert_over();
}

/// A device goes while its queue waits for something that never comes:
/// what it had to signal is signalled, and all is given back.
pub fn dropped(make: Make) {
    let (device, watch) = watched(make);
    let queue = device.queue(QUEUE_COPY).unwrap();
    let (never, end) = (device.fence(0).unwrap(), device.fence(0).unwrap());
    let buffer = device.buffer(4096).unwrap();
    let mut list = device.list(QUEUE_COPY, crate::Hold::Everything);
    list.push(Command::FillBuffer { to: buffer.clone(), value: 0 });
    let list: Finished = list.finish().unwrap();
    queue.submit(&[&list], &[(&never, 1)], &[(&end, 1)]).unwrap();
    queue.submit(&[&list], &[], &[(&end, 2)]).unwrap();
    drop((queue, list, buffer, device));
    assert_eq!((end.value(), *watch.ran.lock()), (2, 0));
    drop((never, end));
    watch.assert_over();
}

/// The same where the queue cannot be stopped: what its work uses stays, for
/// the work may still come.
pub fn left_behind(make: Make) {
    let (device, watch) = watched(make);
    *watch.stays.lock() = true;
    let queue = device.queue(QUEUE_COPY).unwrap();
    let (never, end) = (device.fence(0).unwrap(), device.fence(0).unwrap());
    let mut list = device.list(QUEUE_COPY, crate::Hold::Everything);
    list.push(Command::FillBuffer { to: device.buffer(4096).unwrap(), value: 0 });
    let list: Finished = list.finish().unwrap();
    queue.submit(&[&list], &[(&never, 1)], &[(&end, 1)]).unwrap();
    drop((queue, list, device));
    assert_eq!((end.value(), *watch.ran.lock()), (0, 0));
    never.signal(1).unwrap();
    assert_eq!(end.wait(1, LONG), Ok(true));
    // The list looked whether its memory was there.
    assert_eq!((watch.live(), *watch.ran.lock()), (1, 1));
    watch.assert_well();
}

/// A back end that takes none of a submission, or only the first of several
/// calls: what runs is held and waited for, and nothing else.
pub fn refused(make: Make) {
    let (device, watch) = watched(make);
    let queue = device.queue(QUEUE_COPY).unwrap();
    let gate = device.fence(0).unwrap();
    let ends: Vec<Fence> = (0..20).map(|_| device.fence(0).unwrap()).collect();
    let signals: Vec<_> = ends.iter().map(|e| (e, 1)).collect();
    let list = || {
        let mut list = device.list(QUEUE_COPY, crate::Hold::Everything);
        list.push(Command::FillBuffer { to: device.buffer(4096).unwrap(), value: 0 });
        list.finish().unwrap()
    };
    *watch.takes.lock() = Some(0);
    assert_eq!(queue.submit(&[&list()], &[(&gate, 1)], &signals), Err(REFUSED));
    queue.idle().unwrap();
    assert_eq!((watch.live(), *watch.ran.lock()), (0, 0), "nothing ran, nothing is held");

    *watch.takes.lock() = Some(1);
    assert_eq!(queue.submit(&[&list()], &[(&gate, 1)], &signals), Err(REFUSED));
    *watch.takes.lock() = None;
    assert_eq!(watch.live(), 1, "the list runs");
    let opens = Thread::start({
        let gate = gate.clone();
        move || {
            assert_eq!(gate.wait(1, 500_000), Ok(false));
            gate.signal(1).unwrap();
        }
    });
    queue.idle().unwrap();
    assert_eq!((watch.live(), *watch.ran.lock()), (0, 1), "idle before the list was over");
    drop(opens);

    // A queue that was refused goes like any other.
    *watch.takes.lock() = Some(0);
    assert_eq!(queue.submit(&[&list()], &[], &[]), Err(REFUSED));
    drop(queue);
    drop(device.queue(QUEUE_COPY).unwrap());
    assert_eq!(watch.live(), 0);
    drop(ends);
    drop((gate, device));
    watch.assert_over();
}

/// A lost device fails every call that makes something, and nobody hangs.
pub fn lost(make: Make) {
    let r = Rig::new(make);
    let queue = r.device.queue(QUEUE_GRAPHICS).unwrap();
    let list = r.drawn(|_| {}).unwrap();
    let mut chain = r.device.chain(1, 64, 64, Format::Bgra8Unorm, 2).unwrap();
    let picture = chain.next().unwrap();
    let never = r.device.fence(0).unwrap();
    assert!(r.device.lost().is_none());
    // One thread waits already, and an event.
    let early = event();
    never.event(3, early).unwrap();
    assert!(!set(early));
    let waiter = Thread::start({
        let never = never.clone();
        move || assert_eq!(never.wait(1, -1), Ok(true))
    });
    let state = DeviceState { state: DEVICE_HUNG, queue: 3, address: 0 };
    *r.watch.lost.lock() = Some(state);
    drop(waiter.unwrap());
    let said = r.device.lost().unwrap();
    assert_eq!((said.state, said.queue), (DEVICE_HUNG, 3));
    // It stays lost.
    *r.watch.lost.lock() = None;
    assert!(r.device.lost().is_some());
    assert!(set(early));

    let gone = Some(Error::Lost);
    let desc = r.color.desc;
    assert_eq!(r.device.memory(1).err(), gone);
    assert_eq!(r.device.buffer(1).err(), gone);
    assert_eq!(r.device.texture(&desc).err(), gone);
    assert_eq!(r.device.layout(&desc).err(), gone);
    assert_eq!(r.device.place(&desc, &r.bytes.memory, 0).err(), gone);
    assert_eq!(r.device.import(r.bytes.memory.handle, 4096, false).err(), gone);
    assert_eq!(r.device.views(1).err(), gone);
    assert_eq!(r.device.samplers(1).err(), gone);
    assert_eq!(r.graphics(|_| {}).err(), gone);
    assert_eq!(r.device.compute(&ComputeDesc { shader: super::shaders::compute([1; 3]) }).err(), gone);
    assert_eq!(r.device.queue(QUEUE_COPY).err(), gone);
    assert_eq!(r.device.fence(0).err(), gone);
    assert_eq!(r.device.chain(1, 8, 8, Format::Bgra8Unorm, 2).err(), gone);
    assert_eq!(r.drawn(|_| {}).err(), gone);
    assert_eq!(queue.submit(&[&list], &[], &[]).err(), gone);
    assert_eq!(queue.idle().err(), gone);
    assert_eq!(chain.next().err(), gone);
    assert_eq!(chain.present(picture, (&never, 0), 1).err(), gone);
    // Fences count as reached, and can still be raised for others.
    assert_eq!((never.value(), never.wait(5, 0)), (u64::MAX, Ok(true)));
    never.signal(7).unwrap();
    let event = event();
    never.event(100, event).unwrap();
    assert!(set(event));
    // SAFETY: the test's own events.
    unsafe { NtClose(event) };
    unsafe { NtClose(early) };
    let watch = r.watch.clone();
    drop((r, queue, list, chain, never));
    watch.assert_over();
}

/// The kernel signals the fences of a lost device too, so a wait that ends
/// well does not say that the work was done.
pub fn lost_at_work(make: Make) {
    let (device, watch) = watched(make);
    let queue = device.queue(QUEUE_COPY).unwrap();
    let over = device.fence(0).unwrap();
    queue.submit(&[], &[], &[(&over, 1)]).unwrap();
    assert_eq!((over.wait(1, LONG), queue.idle()), (Ok(true), Ok(())));
    queue.submit(&[], &[], &[(&over, 2)]).unwrap();
    *watch.lost.lock() = Some(DeviceState { state: DEVICE_HUNG, queue: 1, address: 0 });
    assert_eq!((over.wait(2, LONG), queue.idle()), (Ok(true), Err(Error::Lost)));
    drop((queue, over, device));
    watch.assert_over();
}

fn event() -> usize {
    let mut event = 0;
    // SAFETY: a plain call: all access, a synchronization event, not set.
    let status = unsafe { NtCreateEvent(&mut event, 0x1F_0003, 0, 1, 0) };
    assert!(status >= 0);
    event
}

/// Whether the event is set within a tenth of a second; it is reset then.
fn set(event: usize) -> bool {
    // SAFETY: the test's own event, and a time alive during the call.
    unsafe { NtWaitForSingleObject(event, 0, &-1_000_000) == 0 }
}

pub fn fences(make: Make) {
    let (device, watch) = watched(make);
    let fence = device.fence(5).unwrap();
    assert_eq!((fence.value(), fence.wait(5, 0), fence.wait(6, 0), fence.wait(6, 20_000)), (5, Ok(true), Ok(false), Ok(false)));
    assert!(fence.signal(4).is_err(), "a fence does not go back");
    fence.signal(5).unwrap();
    let event = event();
    fence.event(6, event).unwrap();
    assert!(!set(event));
    fence.signal(8).unwrap();
    assert!(set(event) && !set(event));
    fence.event(8, event).unwrap();
    assert!(set(event));
    // SAFETY: the test's own event.
    unsafe { NtClose(event) };
    // Several threads wait for the same one.
    let threads: Vec<Thread> = (0..4)
        .map(|i| {
            let fence = fence.clone();
            Thread::start(move || assert_eq!(fence.wait(20 + i, LONG), Ok(true))).unwrap()
        })
        .collect();
    fence.signal(21).unwrap();
    fence.signal(23).unwrap();
    drop(threads);
    // A handle that is given becomes the layer's.
    let system = make();
    let own = watch.opened(system.fence(3).unwrap());
    assert_eq!(device.import_fence(own).value(), 3);
    drop((fence, device));
    watch.assert_over();
}
