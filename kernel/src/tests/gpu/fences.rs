//! Fences, and waiting for them.

use super::check;
use super::rig::{Kept, Nothing, Program, aside, failed, leaves_nothing, soon};
use crate::gpu::abi;
use crate::gpu::fence::{Fence, fence_of};
use crate::gpu::share::Kind;
use crate::ntstatus as nt;
use crate::proc::event::Event;
use crate::proc::handle::Object;
use crate::sched::{self, Semaphore};
use crate::sync::SpinLock;
use crate::tests::TestResult;
use crate::time;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::plain::Plain;

/// Values only grow, and `when` calls once, in order, for each value
/// reached: also for one that was reached before.
pub fn calls_each_waiter_once() -> TestResult {
    let fence = Fence::new(5);
    let called = Arc::new(SpinLock::new(Vec::new()));
    let done = Arc::new(Semaphore::new(0));
    for at in [5, 7, 6, 9] {
        let (called, done) = (called.clone(), done.clone());
        fence.when(at, Box::new(move || {
            called.lock().push(at);
            done.release();
        }));
    }
    check!(fence.signal(4) == Err(nt::INVALID_PARAMETER) && fence.value() == 5, "a fence was lowered");
    check!(fence.signal(5).is_ok() && fence.signal(7).is_ok() && fence.signal(8).is_ok(), "a fence could not be raised");
    (0..3).for_each(|_| done.acquire());
    check!(*called.lock() == [5, 6, 7], "called: {:?}", *called.lock());
    check!(fence.signal(u64::MAX).is_ok(), "the highest value");
    done.acquire();
    check!(*called.lock() == [5, 6, 7, 9], "called: {:?}", *called.lock());
    check!(fence.waiting() == 0);
    Ok(())
}

fn points(all: u32, timeout: i64, of: &[(u64, u64)]) -> abi::WaitPoints {
    let mut how = abi::WaitPoints { count: of.len() as u32, all, timeout, ..Plain::zeroed() };
    for (to, from) in how.points.iter_mut().zip(of) {
        *to = abi::FencePoint { fence: from.0, value: from.1 };
    }
    how
}

/// WAIT for any and for all, with every kind of timeout; events; CANCEL;
/// two processes with one fence.
pub fn waits() -> TestResult {
    leaves_nothing(|| {
        let (a, b) = (Program::new()?, Program::new()?);
        let (ha, hb) = (a.open()?, b.open()?);
        let new = |value| a.call::<_, abi::NewHandle>(ha, abi::FENCE, &abi::NewFence { value }).map(|n| n.handle).map_err(failed("FENCE"));
        let (x, y) = (new(3)?, new(0)?);
        let (x_of_b, y_of_b) = (a.share(x, &b)?, a.share(y, &b)?);
        let wait = |how: abi::WaitPoints| a.call::<_, abi::Waited>(ha, abi::WAIT, &how).map(|w| w.index);
        check!(wait(points(1, 0, &[(x, 3), (x, 1)])) == Ok(0), "all, reached");
        check!(wait(points(0, -1, &[(y, 1), (x, 4), (x, 3)])) == Ok(2), "any, the third reached");
        check!(wait(points(0, 0, &[(y, 1), (0, 9)])) == Ok(1), "a point of no fence is one that is reached");
        let t = time::now_100ns();
        check!(wait(points(1, 300_000, &[(x, 3), (y, 1)])) == Err(nt::TIMEOUT), "all, one not reached");
        check!(time::now_100ns() - t >= 300_000, "a wait of 30 ms took {} us", (time::now_100ns() - t) / 10);
        check!(wait(points(0, 0, &[(y, 1)])) == Err(nt::TIMEOUT), "a look");

        // Another process signals; a thread and an event are told, once.
        let event = Arc::new(Event::new(false, false));
        let e = a.give(Object::Event(event.clone()))?;
        for value in [2, 2, 5] {
            a.call::<_, Nothing>(ha, abi::EVENT, &abi::FenceEvent { fence: y, value, event: e }).map_err(failed("EVENT"))?;
        }
        let fence = fence_of(&a.process, y).map_err(failed("the fence"))?;
        check!(!event.is_set() && fence.waiting() == 3, "an event was set too early");
        let a2 = a.clone();
        let waiting = aside(move || {
            let r = a2.call::<_, abi::Waited>(ha, abi::WAIT, &points(1, -1, &[(x, 4), (y, 2)]));
            check!(r.is_ok_and(|w| w.index == 0), "the thread's wait");
            Ok(())
        });
        soon("the thread to wait", || fence.waiting() == 4)?;
        let signal = |fence, value| b.call::<_, Nothing>(hb, abi::SIGNAL, &abi::FencePoint { fence, value }).map(|_| ());
        check!(signal(y_of_b, 2) == Ok(()) && signal(x_of_b, 4) == Ok(()), "SIGNAL from another process");
        waiting.join()?;
        check!(event.is_set() && fence.waiting() == 1, "the event for 2");
        check!(signal(y_of_b, 1) == Err(nt::INVALID_PARAMETER), "a fence was lowered");
        event.reset();
        // One that is reached already is told at once.
        a.call::<_, Nothing>(ha, abi::EVENT, &abi::FenceEvent { fence: y, value: 1, event: e }).map_err(failed("EVENT"))?;
        check!(event.is_set());

        // CANCEL ends the waits on that handle, now and later.
        let a2 = a.clone();
        let waiting = aside(move || {
            let r = a2.call::<_, abi::Waited>(ha, abi::WAIT, &points(1, -1, &[(y, 100)]));
            check!(r.is_err_and(|e| e == nt::CANCELLED), "a wait that was cancelled");
            Ok(())
        });
        soon("the thread to wait", || fence.waiting() == 2)?;
        sched::sleep_ms(5);
        a.call::<Nothing, Nothing>(ha, abi::CANCEL, &Nothing).map_err(failed("CANCEL"))?;
        waiting.join()?;
        check!(wait(points(1, -1, &[(x, 1)])) == Err(nt::CANCELLED), "a wait after CANCEL");
        check!(fence.waiting() == 1, "a wait that ended is still listed");
        // The fence outlives who made it.
        a.end()?;
        check!(signal(y_of_b, 100) == Ok(()));
        Ok(())
    })
}

/// A program lists events without end, on as many fences as it likes: it
/// is refused at its limit, and another program is not.
pub fn events_without_end() -> TestResult {
    let kept = Kept::now();
    {
        let (a, b) = (Program::new()?, Program::new()?);
        let (ha, hb) = (a.open()?, b.open()?);
        let one = |p: &Program, h, fence, event| p.call::<_, Nothing>(h, abi::EVENT, &abi::FenceEvent { fence, value: 1, event }).map(|_| ());
        let fence = |p: &Program, h| p.call::<_, abi::NewHandle>(h, abi::FENCE, &abi::NewFence { value: 0 }).map(|n| n.handle).map_err(failed("FENCE"));
        let event = |p: &Program| p.give(Object::Event(Arc::new(Event::new(false, false))));
        let e = event(&a)?;
        let mut listed = 0;
        // Each fence takes what one may; a fence that takes none is the end.
        loop {
            let (f, before) = (fence(&a, ha)?, listed);
            while one(&a, ha, f, e).is_ok() {
                listed += 1;
            }
            if listed == before || listed > Kind::Event.limit() {
                break;
            }
        }
        check!(listed == Kind::Event.limit(), "{listed} events of one program wait");
        check!(one(&b, hb, fence(&b, hb)?, event(&b)?) == Ok(()), "another program's event was refused");
    }
    kept.alone()
}
