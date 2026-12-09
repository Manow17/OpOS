//! Kernel panic handler: stop the other CPUs, report, print a backtrace.

use crate::arch::cpu;
use crate::{console, log, percpu, probe, serial, smp, tests};
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicUsize, Ordering};

const NOBODY: usize = usize::MAX;
/// Index of the CPU that is reporting a panic, or `NOBODY`.
static PANIC_CPU: AtomicUsize = AtomicUsize::new(NOBODY);

pub fn is_panicking() -> bool {
    PANIC_CPU.load(Ordering::Acquire) != NOBODY
}

/// The CPU that is reporting a panic, if any.
pub fn panicking_cpu() -> Option<usize> {
    let c = PANIC_CPU.load(Ordering::Acquire);
    (c != NOBODY).then_some(c)
}

fn cpu_index() -> usize {
    if percpu::ready() { percpu::this().index } else { 0 }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    cpu::disable_interrupts();
    let me = cpu_index();
    match PANIC_CPU.compare_exchange(NOBODY, me, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => {}
        Err(owner) if owner == me => {
            // Panicked again while reporting: give up.
            if tests::is_running() {
                tests::exit_qemu(false);
            }
            cpu::halt_forever();
        }
        Err(_) => {
            // Another CPU is reporting its panic; let it finish.
            smp::note_stopped();
            cpu::halt_forever();
        }
    }
    // Halt everyone else (bounded wait), then take over the output locks:
    // their holders will never run again.
    smp::stop_other_cpus(100_000);
    // SAFETY: interrupts are off and the other CPUs are halted (or never
    // answered within 100 ms, in which case output may interleave).
    unsafe {
        log::force_unlock();
        serial::force_unlock();
        console::force_unlock();
    }
    kcolor!(console::RED, "\n*** KERNEL PANIC on CPU {} ***\n", me);
    kprintln!("{}", info);
    backtrace();
    // On virtio-gpu the screen shows the report only once flushed.
    crate::gui::display::panic_flush();
    if tests::is_running() {
        kprintln!("OPOS-TEST-RESULT pass=0 fail=1 (panic)");
    }
    tests::exit_qemu(false);
}

/// Walks the frame-pointer chain (the kernel is built with frame pointers).
fn backtrace() {
    let mut rbp: u64;
    // SAFETY: reads the frame pointer register.
    unsafe { core::arch::asm!("mov {}, rbp", out(reg) rbp, options(nomem, nostack, preserves_flags)) };
    kprintln!("backtrace:");
    for depth in 0..24 {
        if rbp == 0 || rbp % 8 != 0 || rbp < crate::mm::HHDM {
            break;
        }
        let (Ok(next), Ok(ret)) = (probe::read_u64(rbp), probe::read_u64(rbp + 8)) else { break };
        if ret == 0 {
            break;
        }
        kprintln!("  #{depth:<2} {ret:#018x}");
        rbp = next;
    }
}
