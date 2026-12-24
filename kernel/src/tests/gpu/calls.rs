//! w32gpu.exe (win/samples): the device's calls from user mode, right and
//! wrong ones.

use super::check;
use super::rig::{KILLED, Random, aside, leaves_nothing};
use crate::arch::cpu;
use crate::ntstatus as nt;
use crate::proc::event::Event;
use crate::proc::handle::Object;
use crate::proc::{self, Process, names};
use crate::sched;
use crate::tests::TestResult;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

const PROGRAM: &str = "w32gpu.exe";
/// Longest any of its runs may take on a busy host.
const LIMIT_MS: u64 = 60_000;

fn start(args: &str) -> Result<Arc<Process>, String> {
    proc::spawn_args(PROGRAM, args).map_err(|e| format!("{PROGRAM} {args}: {}", nt::name(e)))
}

/// Waits for a run to end without a failed check.
fn passed(p: &Arc<Process>, args: &str) -> TestResult {
    let Some(status) = proc::wait_exit(p, LIMIT_MS) else {
        proc::terminate(p, KILLED);
        return Err(format!("{PROGRAM} {args} did not end within {LIMIT_MS} ms"));
    };
    check!(status == 0, "{PROGRAM} {args}: {status} check(s) failed ({:#x})", status as u32);
    Ok(())
}

pub fn codes() -> TestResult {
    leaves_nothing(|| passed(&start("codes")?, "codes"))
}

pub fn races() -> TestResult {
    leaves_nothing(|| passed(&start("races")?, "races"))
}

/// A real program is killed: its job held, running and hanging, and its
/// thread waiting.
pub fn killed() -> TestResult {
    let step = Arc::new(Event::new(false, false));
    let _name = names::create("OpOS-GpuStep", false, false, names::Kind::Event, || Object::Event(step.clone())).map_err(|e| format!("an event: {}", nt::name(e)))?;
    for what in ["held", "runs", "hangs", "waits"] {
        leaves_nothing(|| {
            let args = format!("stop {what}");
            let p = start(&args)?;
            super::rig::soon("the program to get there", || step.is_set() || p.has_exited())?;
            step.reset();
            sched::sleep_ms(3);
            check!(!p.has_exited(), "{PROGRAM} {args} ended by itself");
            proc::terminate(&p, KILLED);
            let t = cpu::rdtsc();
            check!(proc::wait_exit(&p, 10_000) == Some(KILLED), "{PROGRAM} {args} was not killed");
            let ms = crate::time::ticks_to_us(cpu::rdtsc() - t) / 1000;
            check!(ms < 1500, "it took {ms} ms to end {PROGRAM} {args}");
            Ok(())
        })
        .map_err(|e| format!("{what}: {e}"))?;
    }
    Ok(())
}

/// Copies fences and devices of `from` into the table of `to`, whatever its
/// program does with them.
fn hand_over(from: &Process, to: &Process, random: &mut Random) {
    let object = from.handles.lock().get(4 * (1 + random.below(200)) as u64);
    let Some(object @ (Object::Gpu(_) | Object::Fence(_))) = object else { return };
    let refused = to.handles.lock().insert(object);
    drop(refused);
}

/// 100,000 calls from pairs of programs with two threads each. (Pairs one
/// after the other: a program that has stopped the engine three times may
/// do little.)
pub fn random() -> TestResult {
    const PAIRS: usize = 5;
    const CALLS: usize = 5_000;
    let seed = cpu::rdtsc() >> 4 & 0xFFFF_FFFF;
    kprintln!("  random calls: seed {seed}");
    let round = move |calls: usize, pairs: usize| -> TestResult {
        for pair in 0..pairs {
            let args: Vec<_> = (0..2).map(|i| format!("random {} {calls}", seed + (pair * 2 + i) as u64)).collect();
            let two = [start(&args[0])?, start(&args[1])?];
            let watched = two.clone();
            let handing = aside(move || {
                let mut random = Random(seed | 1);
                for given in 0..400 {
                    if watched.iter().any(|p| p.has_exited()) {
                        break;
                    }
                    hand_over(&watched[given % 2], &watched[1 - given % 2], &mut random);
                    sched::sleep_ms(2);
                }
                Ok(())
            });
            let r = two.iter().zip(&args).map(|(p, a)| passed(p, a)).collect::<Vec<_>>();
            handing.join()?;
            r.into_iter().collect::<TestResult>()?;
        }
        Ok(())
    };
    // The first, short, loads what stays.
    let first = core::cell::Cell::new(true);
    leaves_nothing(|| if first.replace(false) { round(200, 1) } else { round(CALLS, PAIRS) }).map_err(|e| format!("seed {seed}: {e}"))
}
