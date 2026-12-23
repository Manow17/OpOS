//! Scheduler micro-benchmarks (used by the self-tests and the shell).

use super::{Semaphore, State, sleep_us, spawn_with, yield_now};
use crate::arch::cpu;
use crate::time;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug)]
pub struct Latency {
    pub samples: usize,
    pub min_ns: u64,
    pub avg_ns: u64,
    pub max_ns: u64,
}

struct Shared {
    go: Semaphore,
    done: Semaphore,
    t0: AtomicU64,
    samples: super::Mutex<Vec<u64>>,
}

/// Measures how long a thread blocked on a semaphore on `wakee_cpu` takes
/// to run after a thread on `waker_cpu` releases it. Each round waits until
/// the wakee is really blocked, so the full wake-up path is measured.
pub fn wake_latency(waker_cpu: usize, wakee_cpu: usize, rounds: usize) -> Latency {
    wake_latency_at(Some(waker_cpu), Some(wakee_cpu), 12, rounds)
}

/// [`wake_latency`] for threads of `priority`, on any CPU where none is
/// given.
pub fn wake_latency_at(waker_cpu: Option<usize>, wakee_cpu: Option<usize>, priority: u8, rounds: usize) -> Latency {
    let shared = Arc::new(Shared {
        go: Semaphore::new(0),
        done: Semaphore::new(0),
        t0: AtomicU64::new(0),
        samples: super::Mutex::new(Vec::with_capacity(rounds)),
    });
    let s = shared.clone();
    let wakee = spawn_with("lat-wakee", priority, wakee_cpu, move || {
        for _ in 0..rounds {
            s.go.acquire();
            let t1 = cpu::rdtsc();
            let t0 = s.t0.load(Ordering::Acquire);
            s.samples.lock().push(t1.saturating_sub(t0));
            s.done.release();
        }
    });
    let s = shared.clone();
    let wakee2 = wakee.clone();
    let waker = spawn_with("lat-waker", priority, waker_cpu, move || {
        for _ in 0..rounds {
            while wakee2.state() != State::Blocked {
                // It may need this CPU to get there.
                yield_now();
            }
            sleep_us(50); // let the wakee's CPU settle into halt
            s.t0.store(cpu::rdtsc(), Ordering::Release);
            s.go.release();
            s.done.acquire();
        }
    });
    waker.join();
    wakee.join();
    let samples = shared.samples.lock();
    let to_ns = |t: u64| time::ticks_to_ns(t);
    let n = samples.len().max(1) as u64;
    Latency {
        samples: samples.len(),
        min_ns: samples.iter().copied().min().map_or(0, to_ns),
        avg_ns: to_ns(samples.iter().sum::<u64>() / n),
        max_ns: samples.iter().copied().max().map_or(0, to_ns),
    }
}
