//! Self-tests for the Phase 4 kernel objects: events, mutants, semaphores,
//! timers, waits for several objects, named objects, pipes and console
//! input.

use super::TestResult;
use crate::arch::cpu;
use crate::ntstatus::{self as nt, *};
use crate::proc::dispatcher::{self, WAIT_0, Waitable};
use crate::proc::event::Event;
use crate::proc::handle::Object;
use crate::proc::names::{self, Kind};
use crate::proc::sync::{Mutant, Semaphore, Timer};
use crate::sched::{self, Thread};
use crate::{pipe, time, wincon};
use alloc::format;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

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

fn after_ms(ms: u64) -> Option<u64> {
    Some(cpu::rdtsc() + time::us_to_ticks(ms * 1000))
}

fn wait(objects: &[Waitable], all: bool, ms: Option<u64>) -> NtStatus {
    let deadline = ms.and_then(after_ms);
    dispatcher::wait(objects, all, deadline, false, || false).unwrap_or_else(|e| e)
}

/// Waits until `cond` holds (polling), at most `ms`.
fn eventually(ms: u64, cond: impl Fn() -> bool) -> bool {
    let end = cpu::rdtsc() + time::us_to_ticks(ms * 1000);
    while cpu::rdtsc() < end {
        if cond() {
            return true;
        }
        sched::sleep_us(200);
    }
    cond()
}

/// Starts `n` threads that each wait once for `objects`; returns them and
/// a counter of finished waits (each records its status in `results`).
fn waiters(n: usize, objects: Vec<Waitable>, all: bool, results: &Arc<crate::sync::SpinLock<Vec<NtStatus>>>) -> (Vec<Arc<Thread>>, Arc<AtomicUsize>) {
    let done = Arc::new(AtomicUsize::new(0));
    let threads = (0..n)
        .map(|i| {
            let (objects, done, results) = (objects.clone(), done.clone(), results.clone());
            sched::spawn(&format!("waiter{i}"), move || {
                let s = wait(&objects, all, Some(5_000));
                results.lock().push(s);
                done.fetch_add(1, Ordering::AcqRel);
            })
        })
        .collect();
    (threads, done)
}

pub fn events_semaphores_and_mutants() -> TestResult {
    // An auto-reset event releases exactly one waiter per SetEvent.
    let e = Arc::new(Event::new(false, false));
    let results = Arc::new(crate::sync::SpinLock::new(Vec::new()));
    let (threads, done) = waiters(3, alloc::vec![Waitable::Event(e.clone())], false, &results);
    sched::sleep_ms(20);
    check!(done.load(Ordering::Acquire) == 0, "a waiter passed an unsignaled event");
    for k in 1..=3 {
        e.set();
        check!(eventually(1_000, || done.load(Ordering::Acquire) == k), "SetEvent {k}: {} waiters passed", done.load(Ordering::Acquire));
        sched::sleep_ms(10);
        check!(done.load(Ordering::Acquire) == k, "SetEvent {k} released more than one waiter");
        check!(!e.is_set(), "the auto-reset event stayed set after releasing a waiter");
    }
    threads.iter().for_each(|t| t.join());
    check!(results.lock().iter().all(|&s| s == WAIT_0), "waits returned {:?}", &*results.lock());

    // A manual-reset event releases them all and stays set.
    let e = Arc::new(Event::new(true, false));
    results.lock().clear();
    let (threads, done) = waiters(4, alloc::vec![Waitable::Event(e.clone())], false, &results);
    sched::sleep_ms(10);
    e.set();
    check!(eventually(1_000, || done.load(Ordering::Acquire) == 4), "a manual-reset event released {} of 4", done.load(Ordering::Acquire));
    threads.iter().for_each(|t| t.join());
    check!(e.is_set(), "the manual-reset event was reset by the waits");
    // PulseEvent with nobody waiting leaves it reset.
    e.reset();
    check!(!e.pulse() && !e.is_set(), "PulseEvent left the event set");

    // A semaphore released by 2 lets 2 of 3 waiters through.
    let s = Arc::new(Semaphore::new(0, 5));
    results.lock().clear();
    let (threads, done) = waiters(3, alloc::vec![Waitable::Semaphore(s.clone())], false, &results);
    sched::sleep_ms(10);
    check!(s.release(2) == Ok(0), "ReleaseSemaphore(2) returned the wrong previous count");
    check!(eventually(1_000, || done.load(Ordering::Acquire) == 2), "{} waiters passed a release of 2", done.load(Ordering::Acquire));
    sched::sleep_ms(10);
    check!(done.load(Ordering::Acquire) == 2 && s.count() == 0, "count {} after two waits", s.count());
    check!(s.release(1) == Ok(0));
    threads.iter().for_each(|t| t.join());
    check!(s.release(5) == Ok(0) && s.release(1) == Err(SEMAPHORE_LIMIT_EXCEEDED), "the maximum count was not enforced");

    // A mutant is recursive for its owner and refuses other releasers.
    let me = sched::current();
    let m = Mutant::create(None);
    let w = Waitable::Mutant(m.clone());
    check!(wait(core::slice::from_ref(&w), false, Some(0)) == WAIT_0);
    check!(wait(core::slice::from_ref(&w), false, Some(0)) == WAIT_0, "the owner could not take its mutant again");
    check!(m.state_for(&me) == (true, 2, false), "state {:?}", m.state_for(&me));
    check!(dispatcher::owned_count(&me) == 1, "owned list has {}", dispatcher::owned_count(&me));
    let other = {
        let m = m.clone();
        let r = Arc::new(AtomicU64::new(0));
        let r2 = r.clone();
        sched::spawn("not-owner", move || {
            let me = sched::current();
            r2.store(u64::from(m.release(&me).unwrap_or_else(|e| e) as u32), Ordering::SeqCst);
            r2.fetch_or(1 << 40, Ordering::SeqCst);
            let w = Waitable::Mutant(m.clone());
            let s = wait(core::slice::from_ref(&w), false, Some(0));
            r2.fetch_or(u64::from(s as u32) << 48, Ordering::SeqCst);
        })
        .join();
        r.load(Ordering::SeqCst)
    };
    check!(other as u32 == MUTANT_NOT_OWNED as u32, "a release by another thread returned {:#x}", other as u32);
    check!((other >> 48) as u32 == TIMEOUT as u32, "another thread took an owned mutant");
    check!(m.release(&me) == Ok(-1) && m.release(&me) == Ok(0), "recursive release counts were wrong");
    check!(m.release(&me) == Err(MUTANT_NOT_OWNED), "a free mutant was released");
    check!(dispatcher::owned_count(&me) == 0, "the released mutant is still in the owned list");
    Ok(())
}

pub fn wait_all_is_atomic() -> TestResult {
    // A wait-all never takes part of its objects: while another thread
    // holds s1, a thread waiting for {s1, s2} must leave s2 alone.
    let s1 = Arc::new(Semaphore::new(1, 1));
    let s2 = Arc::new(Semaphore::new(1, 1));
    check!(wait(&[Waitable::Semaphore(s1.clone())], false, Some(0)) == WAIT_0);
    let results = Arc::new(crate::sync::SpinLock::new(Vec::new()));
    let (threads, done) = waiters(1, alloc::vec![Waitable::Semaphore(s1.clone()), Waitable::Semaphore(s2.clone())], true, &results);
    sched::sleep_ms(20);
    check!(done.load(Ordering::Acquire) == 0 && s2.count() == 1, "the wait-all took s2 while s1 was held (s2 = {})", s2.count());
    // Someone else can still take s2 meanwhile.
    check!(wait(&[Waitable::Semaphore(s2.clone())], false, Some(0)) == WAIT_0, "s2 was not free");
    check!(s1.release(1) == Ok(0));
    sched::sleep_ms(20);
    check!(done.load(Ordering::Acquire) == 0 && s1.count() == 1, "the wait-all passed with only s1 free");
    check!(s2.release(1) == Ok(0));
    check!(eventually(1_000, || done.load(Ordering::Acquire) == 1), "the wait-all did not pass with both free");
    threads[0].join();
    check!(s1.count() == 0 && s2.count() == 0, "the wait-all did not take both ({} {})", s1.count(), s2.count());
    check!(results.lock()[0] == WAIT_0);

    // A wait-any takes the first signaled object, and only that one.
    let e1 = Arc::new(Event::new(false, false));
    let e2 = Arc::new(Event::new(false, true));
    let e3 = Arc::new(Event::new(false, true));
    let any = [Waitable::Event(e1.clone()), Waitable::Event(e2.clone()), Waitable::Event(e3.clone())];
    check!(wait(&any, false, Some(0)) == WAIT_0 + 1, "wait-any did not report index 1");
    check!(!e2.is_set() && e3.is_set(), "wait-any consumed the wrong events");

    // Mutual exclusion under contention: threads taking both mutants with
    // wait-all and threads taking one each keep plain counters exact.
    let m1 = Mutant::create(None);
    let m2 = Mutant::create(None);
    let both = Arc::new(AtomicU64::new(0));
    let one = Arc::new(AtomicU64::new(0));
    const ROUNDS: u64 = 150;
    let mut threads = Vec::new();
    for i in 0..6 {
        let (m1, m2, both, one) = (m1.clone(), m2.clone(), both.clone(), one.clone());
        threads.push(sched::spawn(&format!("contender{i}"), move || {
            let me = sched::current();
            for _ in 0..ROUNDS {
                if i < 3 {
                    let objs = [Waitable::Mutant(m1.clone()), Waitable::Mutant(m2.clone())];
                    if wait(&objs, true, None) != WAIT_0 {
                        return;
                    }
                    // Non-atomic read-modify-write under both mutants.
                    let v = both.load(Ordering::Relaxed);
                    core::hint::spin_loop();
                    both.store(v + 1, Ordering::Relaxed);
                    let v = one.load(Ordering::Relaxed);
                    one.store(v + 1, Ordering::Relaxed);
                    let _ = m2.release(&me);
                    let _ = m1.release(&me);
                } else {
                    let m = if i == 3 { &m1 } else { &m2 };
                    if wait(&[Waitable::Mutant(m.clone())], false, None) != WAIT_0 {
                        return;
                    }
                    if i == 3 {
                        let v = both.load(Ordering::Relaxed);
                        both.store(v + 1, Ordering::Relaxed);
                    } else {
                        let v = one.load(Ordering::Relaxed);
                        one.store(v + 1, Ordering::Relaxed);
                    }
                    let _ = m.release(&me);
                }
                if i % 2 == 0 {
                    sched::yield_now();
                }
            }
        }));
    }
    threads.iter().for_each(|t| t.join());
    // Threads 0-2 add to both counters, 3 to `both`, 4 and 5 to `one`.
    check!(both.load(Ordering::SeqCst) == 4 * ROUNDS && one.load(Ordering::SeqCst) == 5 * ROUNDS, "counters {} and {} (want {} and {})", both.load(Ordering::SeqCst), one.load(Ordering::SeqCst), 4 * ROUNDS, 5 * ROUNDS);
    Ok(())
}

pub fn mutant_abandonment() -> TestResult {
    let m = Mutant::create(None);
    let taken = Arc::new(Event::new(true, false));
    let t = {
        let (m, taken) = (m.clone(), taken.clone());
        sched::spawn("abandoner", move || {
            let _ = wait(&[Waitable::Mutant(m)], false, None);
            taken.set();
            // Ends without releasing it.
        })
    };
    check!(wait(&[Waitable::Event(taken)], false, Some(2_000)) == WAIT_0, "the thread did not take the mutant");
    t.join();
    let me = sched::current();
    check!(!m.state_for(&me).0 && m.state_for(&me).2, "the ended thread's mutant is not free and abandoned: {:?}", m.state_for(&me));
    // Wait-any reports the index of the abandoned mutant.
    let e = Arc::new(Event::new(false, false));
    let objs = [Waitable::Event(e), Waitable::Mutant(m.clone())];
    let s = wait(&objs, false, Some(1_000));
    check!(s == ABANDONED_WAIT_0 + 1, "the first wait returned {:#x}, not STATUS_ABANDONED_WAIT_1", s as u32);
    check!(m.state_for(&me) == (true, 1, false), "after the abandoned wait: {:?}", m.state_for(&me));
    check!(wait(&[Waitable::Mutant(m.clone())], false, Some(0)) == WAIT_0, "the abandonment was reported twice");
    check!(m.release(&me) == Ok(-1) && m.release(&me) == Ok(0));
    // A thread that ends while owning a mutant created owned by it, too.
    let m2 = {
        let slot = Arc::new(crate::sync::SpinLock::new(None));
        let s2 = slot.clone();
        sched::spawn("owner", move || {
            let me = sched::current();
            *s2.lock() = Some(Mutant::create(Some(&me)));
        })
        .join();
        slot.lock().take().ok_or("no mutant")?
    };
    check!(wait(&[Waitable::Mutant(m2.clone())], false, Some(1_000)) == ABANDONED_WAIT_0, "a created-owned mutant was not abandoned");
    check!(m2.release(&me) == Ok(0));
    Ok(())
}

pub fn timers_expire_and_repeat() -> TestResult {
    let base = crate::proc::sync::armed_count();
    // A one-shot notification timer.
    let t = Arc::new(Timer::new(true));
    let w = Waitable::Timer(t.clone());
    let start = cpu::rdtsc();
    t.set(start + time::us_to_ticks(30_000), 0, None).map_err(|e| format!("set: {}", nt::name(e)))?;
    check!(wait(core::slice::from_ref(&w), false, Some(2_000)) == WAIT_0, "the timer did not fire");
    let us = time::ticks_to_ns(cpu::rdtsc() - start) / 1000;
    check!(us >= 29_000, "the timer fired after {us} us, before its 30 ms");
    check!(t.is_signaled(), "a notification timer was reset by a wait");
    check!(wait(core::slice::from_ref(&w), false, Some(0)) == WAIT_0, "a fired notification timer stopped satisfying waits");
    // Setting it again makes it non-signaled; cancelling keeps it so.
    check!(t.set(cpu::rdtsc() + time::us_to_ticks(50_000), 0, None) == Ok(true), "SetTimer did not report the previous state");
    check!(!t.is_signaled());
    check!(!t.cancel(), "CancelTimer reported a signaled timer");
    check!(wait(core::slice::from_ref(&w), false, Some(120)) == TIMEOUT, "a cancelled timer fired");
    // A periodic synchronization timer fires again and again.
    let p = Arc::new(Timer::new(false));
    let pw = Waitable::Timer(p.clone());
    let period = time::us_to_ticks(10_000);
    p.set(cpu::rdtsc() + period, period, None).map_err(|e| format!("set: {}", nt::name(e)))?;
    let start = cpu::rdtsc();
    for k in 0..5 {
        check!(wait(core::slice::from_ref(&pw), false, Some(1_000)) == WAIT_0, "period {k} did not fire");
        check!(!p.is_signaled(), "a synchronization timer stayed signaled after a wait");
    }
    let us = time::ticks_to_ns(cpu::rdtsc() - start) / 1000;
    check!(us >= 39_000, "5 periods of 10 ms took only {us} us");
    p.cancel();
    check!(wait(core::slice::from_ref(&pw), false, Some(40)) == TIMEOUT, "the cancelled periodic timer fired");
    // An absolute time in the past fires at once.
    let q = Arc::new(Timer::new(true));
    q.set(0, 0, None).map_err(|e| format!("set: {}", nt::name(e)))?;
    check!(wait(&[Waitable::Timer(q.clone())], false, Some(1_000)) == WAIT_0, "a timer due in the past did not fire");
    // A dropped timer leaves the list once due.
    let d = Arc::new(Timer::new(true));
    d.set(cpu::rdtsc() + time::us_to_ticks(5_000), 0, None).map_err(|e| format!("set: {}", nt::name(e)))?;
    drop(d);
    check!(eventually(1_000, || crate::proc::sync::armed_count() == base), "{} timers left set", crate::proc::sync::armed_count() - base);
    Ok(())
}

pub fn waits_time_out_cleanly() -> TestResult {
    let e = Arc::new(Event::new(false, false));
    let w = Waitable::Event(e.clone());
    let cpu0 = sched::cpu_index();
    let before = sched::timer_entries(cpu0);
    // A zero timeout returns at once.
    let t0 = cpu::rdtsc();
    check!(wait(core::slice::from_ref(&w), false, Some(0)) == TIMEOUT);
    check!(time::ticks_to_ns(cpu::rdtsc() - t0) < 5_000_000, "a zero-timeout wait took long");
    // A short timeout times out and leaves nothing registered behind: a
    // later SetEvent must stay set, not satisfy a stale wait.
    check!(wait(core::slice::from_ref(&w), false, Some(15)) == TIMEOUT);
    e.set();
    check!(e.is_set(), "a timed-out wait consumed a later SetEvent");
    check!(sched::timer_entries(cpu0) <= before, "timed waits left timer entries");
    // Many objects at once, none signaled, all of them: still times out.
    let many: Vec<Waitable> = (0..dispatcher::MAX_WAIT_OBJECTS).map(|_| Waitable::Event(Arc::new(Event::new(true, false)))).collect();
    check!(wait(&many, true, Some(5)) == TIMEOUT && wait(&many, false, Some(5)) == TIMEOUT);
    Ok(())
}

pub fn named_objects_share_a_namespace() -> TestResult {
    check!(names::parse("\\BaseNamedObjects\\abc") == Ok("abc"));
    check!(names::parse("\\BaseNamedObjects\\Global\\abc") == Ok("Global\\abc") && names::parse("\\BaseNamedObjects\\Local\\abc") == Ok("abc"));
    check!(names::parse("\\BaseNamedObjects\\Global\\a\\b") == Err(OBJECT_PATH_NOT_FOUND));
    check!(names::parse("\\BaseNamedObjects\\a\\b") == Err(OBJECT_PATH_NOT_FOUND));
    check!(names::parse("\\Elsewhere\\x") == Err(OBJECT_PATH_NOT_FOUND));
    let before = names::count();
    let make = || Object::Event(Arc::new(Event::new(true, false)));
    let (a, existed) = names::create("opos-test-name", false, true, Kind::Event, make).map_err(|e| format!("create: {}", nt::name(e)))?;
    check!(!existed);
    let (b, existed) = names::create("opos-test-name", false, true, Kind::Event, make).map_err(|e| format!("create again: {}", nt::name(e)))?;
    let (Object::Event(ea), Object::Event(eb)) = (&a, &b) else { return Err("not events".into()) };
    check!(existed && Arc::ptr_eq(ea, eb), "OBJ_OPENIF did not open the existing event");
    check!(names::create("opos-test-name", false, false, Kind::Event, make).err() == Some(OBJECT_NAME_COLLISION));
    check!(names::create("opos-test-name", false, true, Kind::Mutant, || Object::Mutant(Mutant::create(None))).err() == Some(OBJECT_TYPE_MISMATCH));
    check!(names::open("opos-test-name", false, Kind::Semaphore).err() == Some(OBJECT_TYPE_MISMATCH));
    check!(names::open("OPOS-TEST-NAME", false, Kind::Event).err() == Some(OBJECT_NAME_NOT_FOUND), "names matched without OBJ_CASE_INSENSITIVE");
    check!(names::open("OPOS-TEST-NAME", true, Kind::Event).is_ok(), "OBJ_CASE_INSENSITIVE did not match");
    check!(names::count() == before + 1);
    drop((a, b));
    check!(names::count() == before, "the name outlived its object");
    check!(names::open("opos-test-name", false, Kind::Event).err() == Some(OBJECT_NAME_NOT_FOUND));
    Ok(())
}

pub fn pipes_block_and_end() -> TestResult {
    let (r, w) = pipe::create(16).map_err(|e| format!("create: {}", nt::name(e)))?;
    check!(r.pipe.capacity() == 16);
    // A writer of 100 bytes waits for the reader: the pipe holds 16.
    let data: Vec<u8> = (0..100u8).collect();
    let writer = {
        let (w, data) = (w.clone(), data.clone());
        sched::spawn("pipe-writer", move || {
            let _ = w.pipe.write(&data, || false);
        })
    };
    let mut got = Vec::new();
    while got.len() < 100 {
        let chunk = r.pipe.read(7, || false).map_err(|e| format!("read: {}", nt::name(e)))?;
        check!(!chunk.is_empty() && chunk.len() <= 7, "a read returned {} bytes", chunk.len());
        check!(r.pipe.available() <= 16, "the pipe holds more than its size");
        got.extend(chunk);
    }
    writer.join();
    check!(got == data, "the data came out changed");
    // Peek sees data without taking it.
    w.pipe.write(b"abc", || false).map_err(|(e, _)| format!("write: {}", nt::name(e)))?;
    let (n, peeked, open) = r.pipe.peek(2).map_err(|e| format!("peek: {}", nt::name(e)))?;
    check!(n == 3 && peeked == b"ab" && open, "peek gave {n} {peeked:?} {open}");
    // A read whose copy-out fails leaves the bytes in the pipe, in order.
    let failed = r.pipe.read_into(2, || false, |_| Err(ACCESS_VIOLATION));
    check!(failed == Err(ACCESS_VIOLATION), "a failed copy-out gave {failed:?}");
    let (n, peeked, _) = r.pipe.peek(3).map_err(|e| format!("peek: {}", nt::name(e)))?;
    check!(n == 3 && peeked == b"abc", "after a failed copy-out the pipe holds {n} {peeked:?}");
    // A reader waiting when the last write handle goes sees the data, then
    // the end.
    drop(w);
    check!(r.pipe.read(10, || false).as_deref() == Ok(&b"abc"[..]), "buffered data was lost when the write end closed");
    check!(r.pipe.read(10, || false) == Err(PIPE_BROKEN), "no end of data after the write end closed");
    let (r2, w2) = pipe::create(0).map_err(|e| format!("create: {}", nt::name(e)))?;
    check!(r2.pipe.capacity() == pipe::DEFAULT_SIZE);
    let blocked = {
        let r2 = r2.clone();
        let out = Arc::new(AtomicU64::new(0));
        let o2 = out.clone();
        let t = sched::spawn("pipe-reader", move || {
            let s = match r2.pipe.read(10, || false) {
                Err(e) => e as u32,
                Ok(_) => 1,
            };
            o2.store(u64::from(s), Ordering::SeqCst);
        });
        sched::sleep_ms(20);
        drop(w2);
        t.join();
        out.load(Ordering::SeqCst) as u32
    };
    check!(blocked == PIPE_BROKEN as u32, "a blocked reader got {blocked:#x} when the write end closed");
    // Writes fail once the read end is gone, also when blocked.
    let (r3, w3) = pipe::create(8).map_err(|e| format!("create: {}", nt::name(e)))?;
    let writer = {
        let w3 = w3.clone();
        let out = Arc::new(AtomicU64::new(0));
        let o2 = out.clone();
        let t = sched::spawn("pipe-writer2", move || {
            let r = w3.pipe.write(&[7u8; 20], || false);
            o2.store(r.err().map_or(0, |(e, n)| (u64::from(e as u32) << 8) | n as u64), Ordering::SeqCst);
        });
        sched::sleep_ms(20);
        drop(r3);
        t.join();
        out.load(Ordering::SeqCst)
    };
    check!(writer >> 8 == u64::from(PIPE_CLOSING as u32) && writer & 0xFF == 8, "a blocked writer got {writer:#x}");
    check!(w3.pipe.write(b"x", || false).err().map(|(e, _)| e) == Some(PIPE_CLOSING));
    Ok(())
}

pub fn process_and_thread_objects_signal() -> TestResult {
    let p = crate::proc::spawn("hello.exe", 0).map_err(|e| format!("spawn: {}", nt::name(e)))?;
    check!(wait(&[Waitable::Process(p.clone())], false, Some(10_000)) == WAIT_0, "the process object was not signaled at exit");
    check!(p.has_exited());
    let t = sched::spawn("short", || sched::sleep_ms(10));
    let w = Waitable::Thread(t.clone());
    check!(wait(core::slice::from_ref(&w), false, Some(2_000)) == WAIT_0, "the thread object was not signaled at exit");
    check!(wait(core::slice::from_ref(&w), false, Some(0)) == WAIT_0, "an ended thread stopped being signaled");
    Ok(())
}

fn chars(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

pub fn console_input_modes() -> TestResult {
    let c = wincon::new_console();
    let killed = || false;
    let ioctl = |code: u32, data: &[u8], out: &mut [u8]| c.ioctl(true, code, data, out);
    let set_mode = |m: u32| ioctl(opos_winabi::console::SET_MODE, &m.to_le_bytes(), &mut []);
    let pending = || {
        let mut out = [0u8; 4];
        let _ = ioctl(opos_winabi::console::GET_NUMBER_OF_INPUT_EVENTS, &[], &mut out);
        u32::from_le_bytes(out)
    };
    // Line mode: editing, CR LF at the end, typed characters echoed.
    for b in b"ab\x08c\n" {
        c.input_byte(*b);
    }
    check!(pending() == 10, "{} records after 5 keys (want a press and a release each)", pending());
    check!(c.read_chars(100, killed).ok() == Some(chars("ac\r\n")), "line mode read the wrong line");
    // As on Windows, the release of Enter stays queued.
    check!(pending() == 1, "the read left {} records", pending());
    // A short buffer leaves the rest of the line for the next read.
    for b in b"hello\n" {
        c.input_byte(*b);
    }
    check!(c.read_bytes(2, killed).ok().as_deref() == Some(&b"he"[..]));
    check!(c.read_bytes(3, killed).ok().as_deref() == Some(&b"llo"[..]));
    check!(c.read_bytes(9, killed).ok().as_deref() == Some(&b"\r\n"[..]));
    // Without line mode a read returns what is there.
    check!(set_mode(0x5) == Err(INVALID_PARAMETER), "echo without line mode was accepted");
    set_mode(0x1).map_err(|e| format!("mode: {}", nt::name(e)))?;
    c.input_byte(b'x');
    c.input_byte(b'y');
    check!(c.read_chars(1, killed).ok() == Some(chars("x")) && c.read_chars(5, killed).ok() == Some(chars("y")));
    // Records: peek leaves them, read takes them, flush drops them.
    c.input_byte(b'q');
    let peek = c.read_records(10, false, killed).map_err(|e| format!("peek: {}", nt::name(e)))?;
    check!(peek.len() == 2 && pending() == 2, "peek returned {} records and left {}", peek.len(), pending());
    check!(u16::from_le_bytes([peek[0][14], peek[0][15]]) == u16::from(b'q') && peek[0][4] == 1 && peek[1][4] == 0, "wrong key records");
    check!(u16::from_le_bytes([peek[0][10], peek[0][11]]) == u16::from(b'Q'), "wrong virtual key");
    check!(c.read_records(1, true, killed).map(|v| v.len()) == Ok(1) && pending() == 1);
    ioctl(opos_winabi::console::FLUSH_INPUT, &[], &mut []).map_err(|e| format!("flush: {}", nt::name(e)))?;
    check!(pending() == 0 && c.read_records(10, false, killed).map(|v| v.len()) == Ok(0), "flush left records");
    // The input handle is signaled while records are queued.
    let w = Waitable::ConsoleInput(c.clone());
    check!(wait(core::slice::from_ref(&w), false, Some(0)) == TIMEOUT, "an empty input queue was signaled");
    let typist = {
        let c = c.clone();
        sched::spawn("typist", move || {
            sched::sleep_ms(10);
            c.input_byte(b'z');
        })
    };
    check!(wait(core::slice::from_ref(&w), false, Some(2_000)) == WAIT_0, "typing did not signal the input handle");
    typist.join();
    check!(c.read_chars(5, killed).ok() == Some(chars("z")));
    check!(wait(core::slice::from_ref(&w), false, Some(0)) == TIMEOUT, "reading everything left the input handle signaled");
    // Ctrl+C with processed input ends a pending line read; without
    // processed input it is a character.
    set_mode(0x7).map_err(|e| format!("mode: {}", nt::name(e)))?;
    let reader = {
        let c2 = c.clone();
        let out = Arc::new(AtomicU64::new(0));
        let o2 = out.clone();
        let t = sched::spawn("line-reader", move || {
            let s = match c2.read_chars(50, || false) {
                Err(e) => e as u32,
                Ok(v) => v.len() as u32,
            };
            o2.store(u64::from(s), Ordering::SeqCst);
        });
        sched::sleep_ms(10);
        c.input_byte(b'a');
        sched::sleep_ms(10);
        c.input_byte(0x03);
        t.join();
        out.load(Ordering::SeqCst) as u32
    };
    check!(reader == CANCELLED as u32, "a line read interrupted by Ctrl+C returned {reader:#x}");
    check!(pending() == 0, "Ctrl+C was queued with processed input");
    set_mode(0x6).map_err(|e| format!("mode: {}", nt::name(e)))?;
    c.input_byte(0x03);
    c.input_byte(b'\n');
    check!(c.read_chars(10, killed).ok() == Some(alloc::vec![3, 13, 10]), "Ctrl+C was not read as a character");
    Ok(())
}
