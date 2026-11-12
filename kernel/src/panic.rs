//! Kernel panic handler: report, print a backtrace, stop.

use crate::arch::cpu;
use crate::{console, probe, serial, tests};
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicBool, Ordering};

static PANICKING: AtomicBool = AtomicBool::new(false);

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    cpu::disable_interrupts();
    if PANICKING.swap(true, Ordering::SeqCst) {
        // A panic while panicking: stop without touching locks again.
        tests::exit_qemu(false);
    }
    // SAFETY: interrupts are off and the lock holders will never resume.
    unsafe {
        serial::force_unlock();
        console::force_unlock();
    }
    kcolor!(console::RED, "\n*** KERNEL PANIC ***\n");
    kprintln!("{}", info);
    backtrace();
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
