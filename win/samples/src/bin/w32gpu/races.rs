//! A device that is closed while other threads use it, and a program that
//! stops where it is to be killed.

use crate::nt::*;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use opos_winabi::gpu as abi;

const DATA: u64 = 0x1000_0000;

/// The device in use, and its fence.
static DEVICE: AtomicU64 = AtomicU64::new(0);
static FENCE: AtomicU64 = AtomicU64::new(0);
static OVER: AtomicBool = AtomicBool::new(false);
/// Calls that worked: submits, waits, binds.
static WORKED: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];

fn engine() -> u32 {
    let d = Device::new();
    let id = d.adapters().iter().find(|a| a.kind == abi::KIND_TEST).map_or(0, |a| a.id);
    check(id != 0, format_args!("no test engine"));
    close(d.0);
    id
}

extern "system" fn caller(which: usize) -> u32 {
    let mut n = 0u64;
    let m = Device::on(engine()).memory(4);
    while !OVER.load(Ordering::Acquire) {
        n += 1;
        let (d, f) = (Device(DEVICE.load(Ordering::Acquire)), FENCE.load(Ordering::Acquire));
        let s = match which {
            0 => d.tell(abi::SUBMIT, &submit(1 + (n % 3) as u32, (0, 0), &[(f, n % 3)], &[(f, n)])),
            1 => d.wait(f, n % 64, (n % 7) as i64 * 100),
            _ => {
                let (memory, flags) = if n % 2 == 0 { (m, abi::BIND_WRITE) } else { (0, 0) };
                d.tell(abi::BIND, &abi::Bind { address: DATA + n % 16 * PAGE, size: 4 * PAGE, memory, offset: 0, flags, reserved: 0 })
            }
        };
        if s == SUCCESS {
            WORKED[which].fetch_add(1, Ordering::Relaxed);
        }
    }
    0
}

/// CLOSE against SUBMIT, WAIT and BIND.
pub fn run() {
    let id = engine();
    let new = || {
        let d = Device::on(id);
        (0..3).for_each(|k| _ = d.queue(k));
        (d, d.fence())
    };
    let (mut d, mut f) = new();
    DEVICE.store(d.0, Ordering::Release);
    FENCE.store(f, Ordering::Release);
    let threads = [thread(caller, 0), thread(caller, 1), thread(caller, 2)];
    for round in 0..1500 {
        let next = new();
        DEVICE.store(next.0.0, Ordering::Release);
        FENCE.store(next.1, Ordering::Release);
        // The device first, or its fence.
        let order = if round % 2 == 0 { [d.0, f] } else { [f, d.0] };
        order.into_iter().for_each(close);
        (d, f) = next;
        if round % 16 == 0 {
            sleep(1);
        }
    }
    OVER.store(true, Ordering::Release);
    for t in threads {
        check(wait_for(t, 30_000), format_args!("a thread did not end"));
        close(t);
    }
    for (i, n) in WORKED.iter().enumerate() {
        check(n.load(Ordering::Relaxed) > 100, format_args!("only {} calls of thread {i} worked", n.load(Ordering::Relaxed)));
    }
    close(d.0);
    close(f);
}

/// Gets a job to where `what` says, tells the self-test, and waits for ever.
pub fn stop(what: &str) {
    let d = Device::on(engine());
    let (m, f, gate) = (d.memory(2), d.fence(), d.fence());
    gives(d.tell(abi::BIND, &abi::Bind { address: DATA, size: 2 * PAGE, memory: m, offset: 0, flags: abi::BIND_WRITE, reserved: 0 }), SUCCESS, format_args!("BIND"));
    let Ok(v) = View::new(m) else {
        check(false, format_args!("no view"));
        return;
    };
    let last = [if what == "hangs" { HANG } else { WAIT }, DATA + PAGE, 2, 0];
    let bytes = write(v.words(), 0, &[[WRITE, DATA + PAGE, 1, 0], last]);
    let q = d.queue(abi::QUEUE_GRAPHICS);
    let waits: &[_] = if what == "held" { &[(gate, 1)] } else { &[] };
    if what != "waits" {
        gives(d.tell(abi::SUBMIT, &submit(q, (DATA, bytes), waits, &[(f, 1)])), SUCCESS, format_args!("SUBMIT"));
    }
    if what == "runs" || what == "hangs" {
        while v.words()[512].load(Ordering::Acquire) == 0 {
            sleep(1);
        }
    }
    step();
    let s = d.wait(f, 1, -1);
    check(false, format_args!("the wait of a program that was to be killed ended: {s:#010x}"));
}
