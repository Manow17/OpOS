//! The GPU device (Phase 8 piece 2).

use super::{TestResult, Tests};
use crate::gpu::fence::Fence;
use crate::ntstatus as nt;
use crate::sched::Semaphore;
use alloc::boxed::Box;
use alloc::format;
use alloc::sync::Arc;
use alloc::vec::Vec;

macro_rules! check {
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

pub const TESTS: Tests = &[("gpu_fence_calls_each_waiter_once", gpu_fence_calls_each_waiter_once)];

/// Values only grow, and `when` calls once, in order, for each value
/// reached: also for one that was reached before.
fn gpu_fence_calls_each_waiter_once() -> TestResult {
    let fence = Fence::new(5);
    let called = Arc::new(crate::sync::SpinLock::new(Vec::new()));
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
    check!(*called.lock() == [5, 7, 6], "called: {:?}", *called.lock());
    check!(fence.signal(u64::MAX).is_ok(), "the highest value");
    done.acquire();
    check!(*called.lock() == [5, 7, 6, 9], "called: {:?}", *called.lock());
    Ok(())
}
