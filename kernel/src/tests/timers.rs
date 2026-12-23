//! Self-tests of waitable timers (Phase 7, piece 3): their rhythm and the
//! order they fire in. `objects::timers_expire_and_repeat` has the rest.

use super::objects::{eventually, wait};
use super::{TestResult, Tests};
use crate::arch::cpu;
use crate::ntstatus::{self as nt, *};
use crate::proc::dispatcher::{self, WAIT_0, Waitable};
use crate::proc::sync::Timer;
use crate::{sched, time};
use alloc::format;
use alloc::sync::Arc;
use alloc::vec::Vec;

pub const TESTS: Tests = &[("timers_keep_their_rhythm", timers_keep_their_rhythm), ("timers_fire_in_due_order", timers_fire_in_due_order)];

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(format!("check failed: {}", stringify!($cond)));
        }
    };
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

fn timers_keep_their_rhythm() -> TestResult {
    let t = Arc::new(Timer::new(false, false));
    let w = Waitable::Timer(t.clone());
    let period = time::us_to_ticks(20_000);
    // Due three and a half periods ago, as if the timers thread were that
    // late: it fires at once, and next on the fourth beat after `first`,
    // half a period from now, not a whole one.
    let first = cpu::rdtsc() - period * 7 / 2;
    t.set(first, period, None).map_err(|e| format!("set: {}", nt::name(e)))?;
    for beat in 4..12 {
        if beat == 8 {
            // Beats nobody waits for leave one signal, not one each.
            sched::sleep_ms(70);
            let next = t.next_due().ok_or("the periodic timer stopped")?;
            let (one, two) = (wait(core::slice::from_ref(&w), false, Some(0)), wait(core::slice::from_ref(&w), false, Some(0)));
            // (Only if no other beat fell between these lines.)
            if cpu::rdtsc() < next {
                check!(one == WAIT_0 && two == TIMEOUT, "after missed beats two waits returned {one:#x} and {two:#x}");
            }
        }
        check!(wait(core::slice::from_ref(&w), false, Some(2_000)) == WAIT_0, "no beat before number {beat}");
        let next = t.next_due().ok_or("the periodic timer stopped")?;
        let now = cpu::rdtsc();
        check!((next - first) % period == 0, "before beat {beat} the timer is {} of {period} ticks off its rhythm", (next - first) % period);
        // Each signal took a beat of its own, and none came early.
        check!(next >= first + beat * period, "signals came faster than beats, before number {beat}");
        check!(next <= now + period, "a beat came {} ticks early", next - now - period);
    }
    t.cancel();
    check!(t.next_due().is_none(), "a cancelled timer is still set");
    // Beats beyond the end of time never come.
    let e = Arc::new(Timer::new(false, false));
    let ew = Waitable::Timer(e.clone());
    e.set(first, u64::MAX - 1, None).map_err(|e| format!("set: {}", nt::name(e)))?;
    check!(wait(core::slice::from_ref(&ew), false, Some(2_000)) == WAIT_0, "a timer with a huge period did not fire");
    check!(e.next_due() == Some(u64::MAX), "with a huge period the timer is due next at {:?}", e.next_due());
    check!(wait(core::slice::from_ref(&ew), false, Some(20)) == TIMEOUT, "a timer with a huge period fired twice");
    e.cancel();
    Ok(())
}

/// Sets one timer for each of `steps`, in this order, due `lead_us` from
/// now and that many steps later, and lets the timers thread see them only
/// once all are due. Returns the numbers of the timers in the order they
/// fired, or None if the host was so slow that the first came due too soon.
fn firing_order(steps: &[u64], lead_us: u64) -> Result<Option<Vec<usize>>, alloc::string::String> {
    let timers: Vec<Arc<Timer>> = steps.iter().map(|_| Arc::new(Timer::new(false, false))).collect();
    let objects: Vec<Waitable> = timers.iter().cloned().map(Waitable::Timer).collect();
    // As many threads wait for any of the timers, queued one after the
    // other: the first timer to fire goes to the first of them, and so on.
    let order = Arc::new(crate::sync::SpinLock::new(alloc::vec![TIMEOUT; steps.len()]));
    let mut threads = Vec::new();
    for i in 0..steps.len() {
        let (objects, order) = (objects.clone(), order.clone());
        let t = sched::spawn("timer waiter", move || {
            let s = wait(&objects, false, Some(10_000));
            order.lock()[i] = s;
        });
        check!(eventually(2_000, || t.state() == sched::State::Blocked), "waiter {i} does not wait");
        threads.push(t);
    }
    let base = cpu::rdtsc() + time::us_to_ticks(lead_us);
    let due = |step: u64| base + time::us_to_ticks(10 * step);
    for (t, step) in timers.iter().zip(steps) {
        t.set(due(*step), 0, None).map_err(|e| format!("set: {}", nt::name(e)))?;
    }
    let in_time = {
        // Nothing fires while this is held.
        let _held = dispatcher::lock();
        let in_time = cpu::rdtsc() < base;
        let last = due(steps.iter().copied().max().unwrap_or(0));
        while cpu::rdtsc() <= last {
            core::hint::spin_loop();
        }
        in_time
    };
    for t in threads {
        t.join();
    }
    let order = order.lock().iter().map(|s| (*s - WAIT_0) as usize).collect();
    Ok(in_time.then_some(order))
}

fn timers_fire_in_due_order() -> TestResult {
    // Timers 0 and 4 are due at the same time: the one set first is first.
    let steps = [3, 0, 4, 1, 3, 2];
    for attempt in 0..6 {
        if let Some(order) = firing_order(&steps, 2_000 << attempt)? {
            check!(order == [1, 3, 5, 0, 4, 2], "timers due at steps {steps:?} fired in the order {order:?}");
            return Ok(());
        }
    }
    Err("the timers came due before all were set, six times".into())
}
